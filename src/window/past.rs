//! Between the tabs and the history: what is written in it, and the page that shows it.

use cef::*;
use serde_json::{Value, json};

use super::{HISTORY, tab, tabs, tell, with};
use crate::glue::on_ui_after;
use crate::history::{self, Page, book};
use crate::paths;

/// A page counts once the person has been there this long: what only passes on to another does not.
const STAYED: i64 = 1500;
/// Some pages say their name late.
const NAMED: i64 = 5000;
/// As many as the page shows at once.
const SHOWN: usize = 150;

fn kept() -> bool {
    !with(|s| s.no_history)
}

/// The tab has come to `url`.
pub fn soon(id: u32, url: String, typed: bool) {
    on_ui_after(STAYED, move || {
        let Some(Some((view, title))) = tab(id, |t| (t.url == url && kept_role(t)).then(|| (t.view.clone(), t.title.clone()))) else { return };
        let entry = view.and_then(|v| v.browser()).and_then(|b| b.host()).and_then(|h| h.visible_navigation_entry());
        // An address that did not open is not one to offer.
        if !kept() || entry.is_some_and(|e| e.http_status_code() >= 400) { return }
        // Until it has a name, Chromium gives the address for it.
        let name = |title: String| if history::bare(&url).starts_with(history::bare(&title)) { String::new() } else { title };
        book().visit(&url, &name(title), typed);
        icon_soon(id);
        on_ui_after(NAMED, move || {
            if let Some(Some(title)) = tab(id, |t| (t.url == url).then(|| t.title.clone())) && kept() { book().rename(&url, &title) }
        });
    });
}

/// A page of the web, that answered.
fn kept_role(tab: &tabs::Tab) -> bool {
    !tab.reader && tab.url != HISTORY && !tab.failed
}

/// Keeps the icon of the page in the tab, if its site is in the history.
pub fn icon_soon(id: u32) {
    let Some((view, url, icon)) = tab(id, |t| (t.view.clone(), t.url.clone(), t.icon.clone())) else { return };
    let Some(browser) = view.and_then(|v| v.browser()) else { return };
    let host = book().page(&url).filter(|p| !p.search).map(|p| p.text.host().to_string());
    if let Some(host) = host { history::keep_icon(&browser, &host, &icon) }
}

/// Opens the history, or shows it if it is open.
pub fn open() {
    match with(|s| s.tabs.iter().position(|t| t.url == HISTORY)) {
        Some(at) => tabs::show(at),
        None if super::front().and_then(|id| tab(id, |t| t.url.is_empty())) == Some(true) => tabs::go(HISTORY),
        None => tabs::open(HISTORY, true),
    }
}

/// Seconds east of Greenwich, at a time.
fn east(time: u32) -> i64 {
    // SAFETY: zeroes are a value of it, and both live through the call.
    unsafe {
        let mut local: libc::tm = std::mem::zeroed();
        libc::localtime_r(&(time as libc::time_t), &mut local);
        local.tm_gmtoff
    }
}

fn day(time: u32) -> i64 {
    (time as i64 + east(time)).div_euclid(86400)
}

/// Tells the history's page what to show: `{"text": words, "before": time}`.
pub fn show(id: u32, asked: &Value) {
    let text = asked["text"].as_str().unwrap_or_default();
    let before = asked["before"].as_u64().map_or(u32::MAX, |t| t as u32);
    let shown = {
        let book = book();
        let visits = book.visits(text, before, SHOWN, day);
        // One page's icon is every page's of that site.
        let mut icons = serde_json::Map::new();
        let rows: Vec<Value> = visits.iter().map(|(time, page)| {
            let site = page.text.host();
            if !icons.contains_key(site) { icons.insert(site.into(), history::icon(site).into()); }
            json!({ "time": time, "url": page.url, "title": name(page), "site": site, "search": page.search })
        }).collect();
        json!({ "text": text, "more": rows.len() == SHOWN, "next": asked["before"].is_u64(), "rows": rows, "icons": icons, "kept": kept() })
    };
    if let Some(Some(view)) = tab(id, |t| t.view.clone()) { tell(&view, &format!("draw({shown})")) }
}

/// What a page is called in a list.
pub fn name(page: &Page) -> String {
    match crate::address::searched(&page.url) {
        Some(words) => words,
        None if page.title.is_empty() => history::bare(&page.url).trim_end_matches('/').into(),
        None => page.title.to_string(),
    }
}

/// Forgets a page, a site, what was found, or all since a time.
pub fn forget(asked: &Value) {
    let (what, since) = (asked["what"].as_str().unwrap_or_default(), asked["since"].as_u64().unwrap_or(u64::MAX) as u32);
    let text = asked["text"].as_str().unwrap_or_default();
    let mut book = book();
    match what {
        "page" => {
            let key = history::key(text);
            book.forget(|page, _| history::key(&page.url) == key);
        }
        "site" => book.forget(|page, _| !page.search && page.text.host() == text),
        "found" if !text.trim().is_empty() => {
            let words = history::Words::new(text);
            book.forget(|page, _| page.text.fit(&words, true) > 0.0);
        }
        "since" => {
            book.forget(|_, time| time >= since);
            if since == 0 { forget_chromiums() }
        }
        _ => {}
    }
}

/// What Chromium itself wrote about pages before lector told it not to.
fn forget_chromiums() {
    for name in ["History", "Top Sites", "Shortcuts", "Favicons"] {
        for end in ["", "-journal"] {
            let _ = std::fs::remove_file(paths::profile().join("Default").join(format!("{name}{end}")));
        }
    }
}
