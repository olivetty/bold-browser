//! Ads and trackers blocked before the request leaves, with Brave's engine and uBlock's lists.
//! The lists are fetched once a day through Chromium and kept compiled; until the first come, nothing is blocked.
//! What a page gets besides, against the ads it serves as its own content, is in `page.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, RwLock};
use std::time::Duration;
use std::{env, fs, thread};

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::resources::{PermissionMask, Resource};
use adblock::Engine;
use cef::ResourceType;
use url::Url;

use crate::{fetch, paths};

mod page;
pub use page::{add_style, before_page, hide_named, script, style};

/// Each list, and whether it may use the scripts that can do more to a page: only uBlock's own may.
const LISTS: [(&str, u8); 5] = [
    ("https://easylist.to/easylist/easylist.txt", 0),
    ("https://easylist.to/easylist/easyprivacy.txt", 0),
    ("https://ublockorigin.github.io/uAssets/filters/filters.min.txt", 1),
    ("https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt", 1),
    ("https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", 1),
];
const SCRIPTLETS: &str = include_str!("../../data/scriptlets.json");
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

static ENGINE: RwLock<Option<Engine>> = RwLock::new(None);
/// The sites where the person turned them off.
static OFF: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());

pub fn site(url: &str) -> String {
    let host = Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    host.strip_prefix("www.").map(str::to_string).unwrap_or(host)
}

pub fn is_off(url: &str) -> bool {
    OFF.read().unwrap().contains(&site(url))
}

pub fn toggle(url: &str) {
    let site = site(url);
    let mut off = OFF.write().unwrap();
    if !site.is_empty() && !off.remove(&site) {
        off.insert(site);
    }
}

pub fn sites_off() -> Vec<String> {
    OFF.read().unwrap().iter().cloned().collect()
}

pub fn set_sites_off(sites: Vec<String>) {
    *OFF.write().unwrap() = sites.into_iter().collect();
}

/// Loads the lists kept from before, and fetches them again when they are a day old. `LECTOR_SHIELDS=off`: neither.
pub fn start() {
    if env::var("LECTOR_SHIELDS").is_ok_and(|v| v == "off") {
        return;
    }
    thread::spawn(|| {
        let path = paths::shields();
        let mut engine = Engine::default();
        if fs::read(&path).is_ok_and(|kept| engine.deserialize(&kept).is_ok()) {
            raise(engine);
        }
        loop {
            let age = fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_none_or(|age| age > DAY) {
                match compile() {
                    Ok(engine) => {
                        paths::write(&path, &engine.serialize());
                        raise(engine);
                    }
                    Err(e) => eprintln!("lector: shields: {e}; those kept from before stay"),
                }
            }
            thread::sleep(DAY / 24);
        }
    });
}

/// Puts an engine to work, with the scripts its rules name.
fn raise(mut engine: Engine) {
    engine.use_resources(serde_json::from_str::<Vec<Resource>>(SCRIPTLETS).expect("data/scriptlets.json"));
    *ENGINE.write().unwrap() = Some(engine);
}

fn compile() -> Result<Engine, String> {
    let mut set = FilterSet::new(false);
    for (list, trusted) in LISTS {
        let page = fetch::get(list, fetch::Who::Person, true)?;
        if page.status != 200 {
            return Err(format!("{list} answered {}", page.status));
        }
        set.add_filter_list(page.text(), ParseOptions { permissions: PermissionMask::from_bits(trusted), ..ParseOptions::default() });
    }
    Ok(Engine::new_with_filter_set(set))
}

/// What was blocked: for the page each browser shows, and in all since lector started.
static BLOCKED: Mutex<(BTreeMap<i32, u32>, u32)> = Mutex::new((BTreeMap::new(), 0));

pub fn count(browser: i32) {
    let mut blocked = BLOCKED.lock().unwrap();
    *blocked.0.entry(browser).or_default() += 1;
    blocked.1 += 1;
}

/// The browser is gone, or goes to another page.
pub fn forget(browser: i32) {
    BLOCKED.lock().unwrap().0.remove(&browser);
}

pub fn blocked(browser: i32) -> (u32, u32) {
    let blocked = BLOCKED.lock().unwrap();
    (blocked.0.get(&browser).copied().unwrap_or(0), blocked.1)
}

pub fn blocks(url: &str, page: &str, kind: ResourceType) -> bool {
    if kind == ResourceType::MAIN_FRAME || is_off(page) {
        return false;
    }
    let engine = ENGINE.read().unwrap();
    let Some(engine) = engine.as_ref() else { return false };
    let Ok(request) = Request::new(url, page, name(kind), "GET") else { return false };
    let answer = engine.check_network_request(&request);
    answer.filter.is_some() && (answer.exception.is_none() || answer.important)
}

fn name(kind: ResourceType) -> &'static str {
    match kind {
        ResourceType::SUB_FRAME => "subdocument",
        ResourceType::STYLESHEET => "stylesheet",
        ResourceType::SCRIPT | ResourceType::WORKER | ResourceType::SHARED_WORKER | ResourceType::SERVICE_WORKER => "script",
        ResourceType::IMAGE | ResourceType::FAVICON => "image",
        ResourceType::FONT_RESOURCE => "font",
        ResourceType::MEDIA => "media",
        ResourceType::OBJECT => "object",
        ResourceType::XHR => "xmlhttprequest",
        ResourceType::PING => "ping",
        _ => "other",
    }
}
