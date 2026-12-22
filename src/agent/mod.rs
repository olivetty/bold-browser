//! Pages for agents. The light way first: a page is fetched and read as the server sent it, with no browser. Only a
//! page that needs its scripts gets a browser, one that nobody sees, with cookies apart from the person's.

mod act;

pub use act::{Action, act, screenshot};

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use cef::*;

use crate::browser::{Role, client};
use crate::fetch::{self, Who};
use crate::glue::{ask, on_ui, string};
use crate::page::{Page, SNAPSHOT};
use crate::{address, app, devtools, window};

/// The size of an agent's page, as a laptop's window.
pub const WIDTH: i32 = 1280;
pub const HEIGHT: i32 = 800;

// --- What the browsers report, on the UI thread

#[derive(Default)]
struct State {
    began: bool,
    loading: bool,
    status: i32,
    error: Option<String>,
    said: Vec<String>,
    popups: Vec<String>,
}

static STATES: Mutex<Option<HashMap<i32, State>>> = Mutex::new(None);

fn state<T>(browser: i32, work: impl FnOnce(&mut State) -> T) -> T {
    work(STATES.lock().unwrap().get_or_insert_default().entry(browser).or_default())
}

pub fn loading(browser: i32, on: bool) {
    state(browser, |s| {
        s.loading = on;
        s.began |= on;
    });
}

pub fn status(browser: i32, status: i32) {
    state(browser, |s| s.status = status);
}

pub fn failed(browser: i32, why: &str) {
    state(browser, |s| s.error = Some(why.trim_start_matches("net::").into()));
}

/// The page asked something in a dialog; it was answered with no.
pub fn said(browser: i32, text: String) {
    state(browser, |s| s.said.push(text));
}

/// The page opened a window, which an agent gets as a new tab.
pub fn popup(browser: i32, url: String) {
    state(browser, |s| s.popups.push(url));
}

/// A hidden browser is gone, and lector with it if that was what it waited for.
pub fn closed(browser: i32) {
    if let Some(states) = STATES.lock().unwrap().as_mut() {
        states.remove(&browser);
    }
    BROWSERS.with_borrow_mut(|b| b.remove(&browser));
    quit_if_idle();
}

// --- Who is connected

static CLIENTS: AtomicUsize = AtomicUsize::new(0);

/// An agent's connection. While there is one, lector stays even with no window.
pub struct Connected;

impl Connected {
    pub fn new() -> Connected {
        CLIENTS.fetch_add(1, Ordering::SeqCst);
        Connected
    }
}

impl Drop for Connected {
    fn drop(&mut self) {
        CLIENTS.fetch_sub(1, Ordering::SeqCst);
        on_ui(quit_if_idle);
    }
}

pub fn connected() -> usize {
    CLIENTS.load(Ordering::SeqCst)
}

pub fn quit_if_idle() {
    // The hidden browsers close first, each on its own; the last one asks again.
    if CLIENTS.load(Ordering::SeqCst) == 0 && !window::is_open() && BROWSERS.with_borrow(HashMap::is_empty) {
        quit_message_loop();
    }
}

// --- Browsers that nobody sees

thread_local!(static BROWSERS: RefCell<HashMap<i32, Browser>> = RefCell::default());

/// A browser with no window. It ends when this is dropped.
pub struct Live {
    pub browser: i32,
}

impl Live {
    fn open(url: &str, allow_private: bool) -> Result<Live, String> {
        let url = url.to_string();
        let browser = ask(move || {
            let info = WindowInfo { windowless_rendering_enabled: 1, runtime_style: RuntimeStyle::ALLOY, ..Default::default() };
            // Nobody looks, so it is drawn once a second.
            let settings = BrowserSettings { windowless_frame_rate: 1, ..Default::default() };
            let mut context = app::context(Who::Agent);
            let role = Role::Hidden { allow_private };
            let browser = browser_host_create_browser_sync(Some(&info), Some(&mut client(role)), Some(&string(&url)), Some(&settings), None, context.as_mut())?;
            let id = browser.identifier();
            BROWSERS.with_borrow_mut(|b| b.insert(id, browser));
            Some(id)
        })?;
        Ok(Live { browser: browser.ok_or("the browser could not start")? })
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let id = self.browser;
        on_ui(move || {
            let browser = BROWSERS.with_borrow(|b| b.get(&id).cloned());
            if let Some(host) = browser.and_then(|b| b.host()) {
                host.close_browser(1);
            }
        });
    }
}

/// Waits for a page to load and then to stop changing: half a second of quiet, or a few seconds at most.
pub fn settle(browser: i32) {
    const QUIET: &str = "new Promise(done => {
        let timer = setTimeout(done, 500);
        const watch = new MutationObserver(() => { clearTimeout(timer); timer = setTimeout(done, 500); });
        watch.observe(document, { childList: true, subtree: true, characterData: true });
        setTimeout(done, 3000);
    }).then(() => document.readyState)";
    let start = Instant::now();
    let rest = |s: u64| Duration::from_secs(s).saturating_sub(start.elapsed());
    for _ in 0..4 {
        // Some pages never finish loading; after a while what is there is read.
        while state(browser, |s| s.loading && s.error.is_none()) && !rest(12).is_zero() {
            sleep(Duration::from_millis(30));
        }
        // It fails when the page goes elsewhere meanwhile: wait for that one.
        if devtools::eval(browser, QUIET, 5).is_ok() && !state(browser, |s| s.loading && !rest(12).is_zero()) {
            return;
        }
        sleep(Duration::from_millis(100));
    }
}

/// What a live page shows now.
pub fn snapshot(browser: i32, whole: bool) -> Result<(Page, String), String> {
    let mut shown = devtools::eval(browser, SNAPSHOT, 15).or_else(|_| {
        sleep(Duration::from_millis(300));
        devtools::eval(browser, SNAPSHOT, 15)
    })?;
    let word = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let html = match shown["html"].take() {
        serde_json::Value::String(html) => html,
        _ => String::new(),
    };
    let mut page = Page::from_html(&html, &word(&shown["url"]), whole);
    page.title = page_title(&word(&shown["title"]));
    page.url = word(&shown["at"]);
    page.hidden += shown["hidden"].as_u64().unwrap_or(0) as usize;
    Ok((page, html))
}

fn page_title(title: &str) -> String {
    title.chars().filter(|&c| !crate::page::invisible(c)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

// --- Opening a page

pub struct Opened {
    pub page: Page,
    /// What it was read from, to read again with its menus.
    pub html: String,
    pub live: Option<Live>,
    pub how: &'static str,
}

/// Whether what the server sent is too little to be the page.
fn needs_scripts(page: &Page, status: i32) -> bool {
    let short = page.text.chars().count();
    let asks = || page.text.to_lowercase().contains("javascript");
    matches!(status, 403 | 429 | 503) || (page.scripted && (short < 600 || (short < 3000 && asks())))
}

/// Opens `url`: as the server sends it when that is enough, or else in a browser. `live` goes straight to the browser.
pub fn open(url: &str, live: bool, allow_private: bool) -> Result<Opened, String> {
    let url = address::allowed(url, allow_private)?;
    app::prepare_agent()?;
    let mut sent = None;
    if !live {
        let got = fetch::get(&url, Who::Agent, allow_private)?;
        if got.is_html() {
            let html = got.text();
            let page = Page::from_html(&html, &got.url, false);
            if !needs_scripts(&page, got.status) {
                let how = if got.status >= 400 { "an error page, as the server sent it" } else { "as the server sent it, without scripts" };
                return Ok(Opened { page, html, live: None, how });
            }
            sent = Some((page, html));
        } else if got.is_text() {
            return Ok(Opened { page: Page::from_text(&got.text(), &got.url), html: String::new(), live: None, how: "plain text" });
        } else {
            return Err(format!("{} is {}, {} KB: not a page that can be read", got.url, got.mime, got.body.len() / 1024));
        }
    }
    let live = Live::open(&url, allow_private)?;
    settle(live.browser);
    let (error, status) = state(live.browser, |s| (s.error.take(), s.status));
    match (error, sent) {
        (Some(why), None) => return Err(format!("{url} did not open: {why}")),
        (Some(_), Some((page, html))) => return Ok(Opened { page, html, live: None, how: "as the server sent it, without scripts" }),
        _ => {}
    }
    let (mut page, mut html) = snapshot(live.browser, false)?;
    // An app that draws itself later: nearly nothing to read, though it has asked for a lot.
    let start = Instant::now();
    while page.text.chars().count() < 250 && start.elapsed() < Duration::from_secs(6) && devtools::eval(live.browser, "performance.getEntriesByType('resource').length > 5", 5) == Ok(true.into()) {
        sleep(Duration::from_millis(500));
        settle(live.browser);
        (page, html) = snapshot(live.browser, false)?;
    }
    let how = if status >= 400 { "an error page, after its scripts ran" } else { "after its scripts ran" };
    Ok(Opened { page, html, live: Some(live), how })
}

/// The page as an agent gets it, for a person to look at.
pub fn look(url: &str) -> Result<(Page, &'static str), String> {
    // The person typed the address, so it may be on this computer.
    open(url, false, true).map(|o| (o.page, o.how))
}
