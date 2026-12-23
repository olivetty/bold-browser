//! The list under the address: what is open, where the person has been, what lector can do, and what was typed.
//!
//! Enter does what the first row says. That is what was typed, or what it is the beginning of; an open tab of that site;
//! or what was chosen twice after typing the same. What comes later, from the search engine, is only added at the end.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::{HISTORY, commands, front, past, tab, tabs, tell_bar, with};
use crate::glue::on_ui;
use crate::history::{self, Page, Words, book, fold};
use crate::{address, fetch};

const ROWS: usize = 8;
/// Rows from the search engine, below ours.
const MORE: usize = 4;

/// What a person can ask for by name: the name, other words for it, the command, its keys (on a Mac, `menu.rs` has them).
const ACTIONS: [(&str, &str, &str, &str); 20] = [
    ("New tab", "open", "new", "Ctrl+T"),
    ("Close tab", "", "close-front", "Ctrl+W"),
    ("Reopen closed tab", "undo restore", "reopen", "Ctrl+Shift+T"),
    ("History", "past visited", "history", "Ctrl+H"),
    ("Clear history", "delete forget past", "history", ""),
    ("Keep history", "stop save record private", "keep-history", ""),
    ("Search suggestions", "google online autocomplete", "online", ""),
    ("Find in page", "search text", "find-open", "Ctrl+F"),
    ("Reload", "refresh", "reload", "F5"),
    ("Reload without cache", "refresh hard", "reload-all", "Ctrl+F5"),
    ("Agent view", "markdown reader", "reader", "Ctrl+U"),
    ("Share tab with agents", "mcp let use", "share", ""),
    ("Block ads here", "shields trackers allow", "shields", ""),
    ("Zoom in", "larger", "larger", "Ctrl++"),
    ("Zoom out", "smaller", "smaller", "Ctrl+-"),
    ("Print", "pdf", "print", "Ctrl+P"),
    ("Full screen", "fullscreen", "fullscreen", "F11"),
    ("Measurements", "memory processor stats", "stats", "F12"),
    ("Developer tools", "devtools inspect", "tools", "Ctrl+Shift+I"),
    ("Quit lector", "exit close", "quit", "Ctrl+Q"),
];

/// Sites that can be searched from here: the beginning of the name, Tab, and the words.
const SITES: [(&str, &str, &str); 16] = [
    ("YouTube", "youtube.com", "https://www.youtube.com/results?search_query="),
    ("Wikipedia", "wikipedia.org", "https://en.wikipedia.org/w/index.php?search="),
    ("GitHub", "github.com", "https://github.com/search?q="),
    ("Google Maps", "maps.google.com", "https://www.google.com/maps/search/"),
    ("Images", "images.google.com", "https://www.google.com/search?udm=2&q="),
    ("Reddit", "reddit.com", "https://www.reddit.com/search/?q="),
    ("Amazon", "amazon.com", "https://www.amazon.com/s?k="),
    ("eMAG", "emag.ro", "https://www.emag.ro/search/"),
    ("OLX", "olx.ro", "https://www.olx.ro/oferte/q-"),
    ("DuckDuckGo", "duckduckgo.com", "https://duckduckgo.com/?q="),
    ("Stack Overflow", "stackoverflow.com", "https://stackoverflow.com/search?q="),
    ("MDN", "developer.mozilla.org", "https://developer.mozilla.org/en-US/search?q="),
    ("Docs.rs", "docs.rs", "https://docs.rs/releases/search?query="),
    ("npm", "npmjs.com", "https://www.npmjs.com/search?q="),
    ("PyPI", "pypi.org", "https://pypi.org/search/?q="),
    ("IMDb", "imdb.com", "https://www.imdb.com/find/?q="),
];

/// The site that a word is the beginning of.
fn site_named(typed: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    let word = fold(typed.trim());
    if word.chars().count() < 2 { return None }
    SITES.iter().find(|(name, host, _)| fold(name).starts_with(&word) || host.starts_with(&word))
}

fn encoded(words: &str) -> String {
    percent_encoding::utf8_percent_encode(words, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// An open tab, without what CEF holds.
struct Open {
    id: u32,
    url: String,
    title: String,
    key: Box<str>,
    text: history::Text,
    seen: u64,
}

fn open_tabs() -> Vec<Open> {
    let front = front();
    let mut open: Vec<Open> = with(|s| s.tabs.iter().filter(|t| Some(t.id) != front && !t.url.is_empty()).map(|t| {
        Open { id: t.id, url: t.url.clone(), title: t.name(), key: history::key(&t.url), text: history::Text::new(&t.url, &t.title), seen: t.seen }
    }).collect());
    open.sort_by_key(|t| Reverse(t.seen));
    open
}

impl Open {
    fn row(&self) -> Value {
        json!({ "kind": "tab", "id": self.id, "url": self.url, "title": self.title, "site": self.text.host() })
    }
}

fn page_row(page: &Page) -> Value {
    let kind = if page.search { "search" } else { "page" };
    json!({ "kind": kind, "url": page.url, "title": past::name(page), "site": page.text.host(), "known": true })
}

/// What was typed, as it would be opened: an address or a search.
fn typed_row(text: &str) -> Value {
    let url = address::typed(text);
    match address::searched(&url) {
        Some(words) => json!({ "kind": "search", "url": url, "title": words, "site": "" }),
        None => json!({ "kind": "go", "url": url, "title": history::bare(&url).trim_end_matches('/'), "site": history::Text::new(&url, "").host() }),
    }
}

/// The rows for what is typed, and what the text in the field goes on with.
fn list(text: &str, grown: bool, site: &str) -> (Vec<Value>, String) {
    let open = open_tabs();
    let here = front().and_then(|id| tab(id, |t| history::key(&t.url))).unwrap_or_default();
    let book = book();
    if let Some((name, host, search)) = SITES.iter().find(|s| s.0 == site) {
        let words = text.trim();
        let mut rows = Vec::new();
        if !words.is_empty() { rows.push(json!({ "kind": "search", "url": format!("{search}{}", encoded(words)), "title": words, "at": name, "site": host })) }
        let of = |p: &&Page| p.text.host().ends_with(host);
        let pages = if words.is_empty() { book.most_used(usize::MAX) } else { book.find(words, 200).into_iter().map(|f| f.1).collect() };
        rows.extend(pages.into_iter().filter(of).take(ROWS - 1).map(page_row));
        return (rows, String::new());
    }
    if text.trim().is_empty() {
        let mut rows: Vec<Value> = open.iter().take(4).map(Open::row).collect();
        let shown: HashSet<&str> = open.iter().map(|t| &*t.key).chain([&*here]).collect();
        let used = book.most_used(ROWS + shown.len());
        rows.extend(used.into_iter().filter(|p| !shown.contains(&*history::key(&p.url))).take(ROWS - 1 - rows.len()).map(page_row));
        return (rows, String::new());
    }

    let mut rows: Vec<Value> = Vec::new();
    let mut fill = String::new();
    let as_typed = typed_row(text);
    let word = fold(text.trim());
    let of_site = |t: &&Open| word.chars().count() > 1 && t.text.host().starts_with(history::bare(&word));
    let begun = grown && as_typed["kind"] == "search";
    if let Some(page) = book.learned(text) {
        rows.push(open.iter().find(|t| t.key == history::key(&page.url)).map_or_else(|| page_row(page), Open::row));
    } else if let Some(tab) = open.iter().find(|t| begun && of_site(t)) {
        rows.push(tab.row());
    } else if let Some((rest, url)) = book.complete(text).filter(|_| grown) {
        rows.push(match (open.iter().find(|t| t.key == history::key(&url)), book.page(&url)) {
            (Some(tab), _) => tab.row(),
            (_, Some(page)) => page_row(page),
            _ => json!({ "kind": "go", "url": url, "title": history::bare(&url).trim_end_matches('/'), "site": history::Text::new(&url, "").host() }),
        });
        fill = rest;
    }
    rows.push(as_typed);

    let words = Words::new(text);
    let now = history::now();
    let mut found: Vec<(f64, Value)> = Vec::new();
    for t in &open {
        let fit = t.text.fit(&words, false);
        let used = book.page(&t.url).map_or(0.0, |p| p.used.at(now));
        if fit > 0.0 { found.push((fit * (2.0 + used).log2() + 1.0, t.row())) }
    }
    let shown: HashSet<&str> = open.iter().map(|t| &*t.key).chain([&*here]).collect();
    let (searches, pages): (Vec<_>, Vec<_>) = book.find(text, 40).into_iter().partition(|(_, p)| p.search);
    found.extend(pages.into_iter().filter(|(_, p)| !shown.contains(&*history::key(&p.url))).map(|(score, p)| (score, page_row(p))));
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let actions = actions(&word);
    // Asked for by its name: before the pages.
    let named = actions.iter().filter(|a| word.chars().count() > 2 && fold(a["title"].as_str().unwrap_or_default()).starts_with(&word)).count();
    let searches = searches.into_iter().take(2).map(|(_, p)| page_row(p));
    let spare = ROWS.saturating_sub(rows.len() + actions.len() + searches.len()).max(3);
    rows.extend(actions[..named].iter().cloned());
    rows.extend(found.into_iter().take(spare).map(|f| f.1));
    rows.extend(searches);
    rows.extend(actions[named..].iter().cloned());

    let mut once = HashSet::new();
    rows.retain(|r| once.insert(r["url"].as_str().map_or_else(|| r["do"].to_string(), |u| history::key(u).to_string())));
    rows.truncate(ROWS);
    (rows, fill)
}

/// The commands whose names have words that begin as these do.
fn actions(word: &str) -> Vec<Value> {
    if word.chars().count() < 2 { return Vec::new() }
    let (history, online) = with(|s| (!s.no_history, s.online));
    let named = |name: &str, more: &str| {
        let all = fold(&format!("{name} {more}"));
        word.split_whitespace().all(|w| all.split(' ').any(|a| a.starts_with(w)))
    };
    let mut found: Vec<Value> = ACTIONS.iter().filter(|(name, more, ..)| named(name, more)).map(|(name, _, what, keys)| {
        #[cfg(target_os = "macos")]
        let keys = &if keys.is_empty() { "" } else { crate::menu::keys(what) };
        let state = match *what {
            "keep-history" => if history { "on: click to stop" } else { "off: click to start" },
            "online" => if online { "on: Google sees what you type" } else { "off: click to ask Google as you type" },
            _ => "",
        };
        json!({ "kind": "command", "do": what, "title": name, "keys": keys, "state": state })
    }).collect();
    found.sort_by_key(|a| !fold(a["title"].as_str().unwrap_or_default()).starts_with(word));
    found.truncate(3);
    found
}

/// Shows the list for what is typed: `{"text", "grown": letters were added at the end, "site", "pasted"}`.
pub fn offer(said: &Value) {
    let (text, site) = (said["text"].as_str().unwrap_or_default(), said["site"].as_str().unwrap_or_default());
    let (mut rows, fill) = list(text, said["grown"] == true, site);
    let mut icons = serde_json::Map::new();
    for row in &mut rows {
        let host = row["site"].as_str().unwrap_or_default().to_string();
        if !host.is_empty() && !icons.contains_key(&host) { icons.insert(host.clone(), history::icon(&host).into()); }
        if row["url"] == HISTORY { row["title"] = "History".into() }
    }
    let named = site_named(text).filter(|_| site.is_empty()).map(|s| s.0);
    tell_bar("offer", json!({ "for": text, "at": site, "rows": rows, "fill": fill, "icons": icons, "site": named }));
    if site.is_empty() && said["pasted"] != true && with(|s| s.online) && may_leave(text) { ask_online(text.to_string()) }
}

/// Whether what is typed may be sent to the search engine: not an address, nor what looks like a name, a number or a secret.
fn may_leave(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let odd = |w: &&str| w.contains(['@', '/', ':', '\\', '=']) || w.chars().filter(char::is_ascii_digit).count() > 4 || w.chars().count() > 24;
    (2..=50).contains(&text.trim().chars().count()) && words.len() <= 7 && !words.iter().any(|w| odd(&w)) && address::searched(&address::typed(text)).is_some()
}

/// Asks the search engine what others search for. Without the person's cookies; whatever goes wrong, our own rows are there.
fn ask_online(text: String) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        // More was typed since.
        if !matches!(crate::glue::ask(|| with(|s| s.typed.clone())), Ok(now) if now == text) { return }
        let url = format!("https://www.google.com/complete/search?client=firefox&ie=utf-8&oe=utf-8&q={}", encoded(&text));
        let Some(answer) = fetch::unnamed(&url).and_then(|body| serde_json::from_slice::<Value>(&body).ok()) else { return };
        let own = fold(text.trim());
        let words = answer[1].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|w| fold(w) != own);
        let rows: Vec<Value> = words.take(MORE).map(|w| json!({ "kind": "search", "url": address::search(w), "title": w, "site": "" })).collect();
        on_ui(move || tell_bar("more", json!({ "for": text, "rows": rows })));
    });
}

/// Enter, before the list for these letters has come: what its first row will be.
pub fn enter(said: &Value) {
    let (text, site) = (said["text"].as_str().unwrap_or_default(), said["site"].as_str().unwrap_or_default());
    if let Some(row) = list(text, said["grown"] == true, site).0.into_iter().next() { choose(&json!({ "text": text, "row": row, "how": said["how"] })) }
}

/// The person chose a row: `{"text": what was typed, "row", "how": "" | "new" | "behind"}`.
pub fn choose(said: &Value) {
    let (text, row, how) = (said["text"].as_str().unwrap_or_default(), &said["row"], said["how"].as_str().unwrap_or_default());
    let (kind, url) = (row["kind"].as_str().unwrap_or_default(), row["url"].as_str().unwrap_or_default());
    if !with(|s| s.no_history) {
        match kind {
            // Not what these letters led to before.
            "search" | "go" => { if book().learned(text).is_some_and(|p| history::key(&p.url) != history::key(url)) { book().unpick(text) } }
            _ => book().pick(text, url),
        }
    }
    match kind {
        "command" => commands::command(&json!({ "do": row["do"] })),
        "tab" if how.is_empty() => {
            let blank = front().filter(|id| tab(*id, |t| t.url.is_empty()) == Some(true));
            let id = row["id"].as_u64().unwrap_or(0) as u32;
            if let Some(at) = with(|s| s.tabs.iter().position(|t| t.id == id)) { tabs::show(at) }
            // It was only opened to choose in.
            if let Some(blank) = blank { tabs::close(blank) }
        }
        _ => {
            if how.is_empty() { tabs::go_typed(url) } else { tabs::open_typed(url, how == "new") }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_leave_for_the_search_engine() {
        for text in ["weather", "vremea în Cluj", "rust 2024"] { assert!(may_leave(text), "{text}") }
        for text in ["w", "example.com/a", "localhost:3000", "me@example.com", "4111 111111", "token=abc", "https://a.ro", &"a ".repeat(40), &"x".repeat(30)] { assert!(!may_leave(text), "{text}") }
    }

    #[test]
    fn commands_and_sites_are_found_by_their_beginnings() {
        let first = |t: &str| actions(t).first().map(|a| a["title"].to_string());
        assert_eq!(first("hist").as_deref(), Some("\"History\""));
        assert_eq!(first("clear hi").as_deref(), Some("\"Clear history\""));
        assert_eq!(first("x"), None);
        assert_eq!(site_named("you").map(|s| s.0), Some("YouTube"));
        assert!(site_named("y").is_none() && site_named("zzz").is_none());
    }
}
