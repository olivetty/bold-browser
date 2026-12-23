//! What a person asks for, with a key or in one of our pages.

use cef::*;
use serde_json::{Value, json};

use super::{HISTORY, front, mini, paint, past, stats, suggest, tab, tabs, tell_bar, with};
use crate::glue::string;
use crate::{address, shields, update};

/// A command from the toolbar or the Agent view: `{"do": "go", "text": "example.com"}`.
pub fn command(said: &Value) {
    let id = said["id"].as_u64().unwrap_or(0) as u32;
    let text = said["text"].as_str().unwrap_or_default();
    match said["do"].as_str().unwrap_or_default() {
        "go" => {
            let url = address::typed(text);
            if said["new"] == true { tabs::open(&url, true) } else { tabs::go(&url) }
        }
        "suggest" => {
            with(|s| s.typed = text.into());
            suggest::offer(said);
        }
        "enter" => suggest::enter(said),
        "choose" => suggest::choose(said),
        "list" => {
            with(|s| s.list = said["to"].as_i64().unwrap_or(0).clamp(0, 2000) as i32);
            super::place();
        }
        "history" => past::open(),
        "past" => show_past(said),
        "forget" => past::forget(said),
        "keep-history" => {
            let kept = with(|s| { s.no_history = !s.no_history; !s.no_history });
            tell_bar("say", json!(if kept { "The pages you visit are kept, on this computer only" } else { "Pages you visit are not kept from now on" }));
            show_past(&json!({}));
            paint();
        }
        "online" => {
            let on = with(|s| { s.online = !s.online; s.online });
            tell_bar("say", json!(if on { "Google is asked for suggestions as you type" } else { "Nothing you type leaves before you press Enter" }));
            paint();
        }
        "new" => tabs::open("", true),
        "behind" => tabs::open(&address::typed(text), false),
        "show" => {
            if let Some(at) = with(|s| s.tabs.iter().position(|t| t.id == id)) { tabs::show(at) }
        }
        "close" => tabs::close(id),
        "close-front" => {
            if let Some(id) = front() { tabs::close(id) }
        }
        "drag" => tabs::drag(id, said["to"].as_u64().unwrap_or(0) as usize),
        "reopen" => tabs::reopen(),
        "next" | "before" => {
            let to = with(|s| {
                let n = s.tabs.len().max(1);
                if said["do"] == "next" { (s.front + 1) % n } else { (s.front + n - 1) % n }
            });
            tabs::show(to);
        }
        "nth" => {
            let n = said["to"].as_u64().unwrap_or(0) as usize;
            if n < with(|s| s.tabs.len()) { tabs::show(n) }
        }
        "last" => tabs::show(usize::MAX),
        "back" => tabs::back(),
        "forward" => {
            if let Some(b) = browser() { b.go_forward() }
        }
        "reload" => reload(false),
        "reload-all" => reload(true),
        "stop" => {
            if let Some(b) = browser() { b.stop_load() }
            tell_bar("closeFind", json!(null));
        }
        "address" => type_address(),
        "page" => {
            if let Some(view) = front().and_then(|id| tab(id, |t| t.view.clone()).flatten()) { View::from(&view).request_focus() }
        }
        "reader" => tabs::switch_view(),
        "share" => tabs::share(),
        "shields" => {
            let url = front().and_then(|id| tab(id, |t| t.url.clone())).unwrap_or_default();
            shields::toggle(&url);
            paint();
            reload(false);
        }
        "find-open" => {
            focus_bar();
            tell_bar("openFind", json!(null));
        }
        "find" => {
            if let Some(host) = browser().and_then(|b| b.host()) {
                if text.is_empty() {
                    host.stop_finding(1);
                } else {
                    host.find(Some(&string(text)), (said["back"] != true) as i32, 0, (said["again"] == true) as i32);
                }
            }
        }
        "larger" => zoom(ZoomCommand::IN),
        "smaller" => zoom(ZoomCommand::OUT),
        "size" => zoom(ZoomCommand::RESET),
        "print" => {
            if let Some(host) = browser().and_then(|b| b.host()) { host.print() }
        }
        "tools" => {
            if let Some(host) = browser().and_then(|b| b.host()) { host.show_dev_tools(Some(&WindowInfo::default()), None, Some(&BrowserSettings::default()), None) }
        }
        "stats" => {
            stats::toggle();
            paint();
        }
        "fullscreen" => super::fullscreen(!with(|s| s.fullscreen)),
        "minimize" => {
            if let Some(window) = with(|s| s.window.clone()) { window.minimize() }
        }
        "maximize" => {
            if let Some(window) = with(|s| s.window.clone()) {
                if window.is_maximized() != 0 { window.restore() } else { window.maximize() }
            }
        }
        "mini" => mini::switch(),
        "close-window" => {
            if let Some(window) = with(|s| s.window.clone()) { window.close() }
        }
        "update" => update::restart(),
        "quit" => mini::quit(),
        other => eprintln!("lector: no command \"{other}\""),
    }
}

/// Tells the page of the history, if it is in front.
fn show_past(asked: &Value) {
    if let Some(id) = front().filter(|id| tab(*id, |t| t.url == HISTORY) == Some(true)) { past::show(id, asked) }
}

fn browser() -> Option<Browser> {
    front().and_then(|id| tab(id, |t| t.view.clone()).flatten()).and_then(|v| v.browser())
}

fn zoom(how: ZoomCommand) {
    if let Some(host) = browser().and_then(|b| b.host()) {
        host.zoom(how);
    }
}

fn reload(all: bool) {
    let Some(id) = front() else { return };
    match (tab(id, |t| t.reader), browser()) {
        (Some(true), Some(_)) => tabs::read(id),
        (_, Some(browser)) if all => browser.reload_ignore_cache(),
        (_, Some(browser)) => browser.reload(),
        _ => tabs::wake_front(),
    }
}

fn focus_bar() {
    if let Some(bar) = with(|s| s.bar.clone()) {
        View::from(&bar).request_focus();
    }
}

pub fn type_address() {
    focus_bar();
    tell_bar("typeAddress", json!(null));
}

const SHIFT: u8 = 1;
const CTRL: u8 = 2;
const ALT: u8 = 4;

/// Chrome's keys, on Linux: the key (as Windows numbers them), what is held with it, the command.
const KEYS: [(i32, u8, &str); 41] = [
    (0x54, CTRL, "new"),
    (0x54, CTRL | SHIFT, "reopen"),
    (0x57, CTRL, "close-front"),
    (0x73, CTRL, "close-front"),
    (0x09, CTRL, "next"),
    (0x22, CTRL, "next"),
    (0x09, CTRL | SHIFT, "before"),
    (0x21, CTRL, "before"),
    (0x31, CTRL, "1"),
    (0x32, CTRL, "2"),
    (0x33, CTRL, "3"),
    (0x34, CTRL, "4"),
    (0x35, CTRL, "5"),
    (0x36, CTRL, "6"),
    (0x37, CTRL, "7"),
    (0x38, CTRL, "8"),
    (0x39, CTRL, "last"),
    (0x25, ALT, "back"),
    (0x27, ALT, "forward"),
    (0x74, 0, "reload"),
    (0x52, CTRL, "reload"),
    (0x74, SHIFT, "reload-all"),
    (0x52, CTRL | SHIFT, "reload-all"),
    (0x4C, CTRL, "address"),
    (0x44, ALT, "address"),
    (0x75, 0, "address"),
    (0x48, CTRL, "history"),
    (0x55, CTRL, "reader"),
    (0x46, CTRL, "find-open"),
    (0xBB, CTRL, "larger"),
    (0xBB, CTRL | SHIFT, "larger"),
    (0x6B, CTRL, "larger"),
    (0xBD, CTRL, "smaller"),
    (0x6D, CTRL, "smaller"),
    (0x30, CTRL, "size"),
    (0x50, CTRL, "print"),
    (0x7B, 0, "stats"),
    (0x49, CTRL | SHIFT, "tools"),
    (0x7A, 0, "fullscreen"),
    (0x51, CTRL, "quit"),
    (0x1B, 0, "stop"),
];

/// On a Mac the rest come from its menu (`menu.rs`): with Ctrl and Alt one moves there in a text.
fn is_ours(held: u8) -> bool {
    cfg!(not(target_os = "macos")) || held & (CTRL | ALT) == 0
}

pub fn set_keys(window: &Window) {
    for (id, (key, held, what)) in KEYS.iter().enumerate().filter(|(_, (_, held, _))| is_ours(*held)) {
        let on = |flag: u8| (held & flag != 0) as i32;
        // The page has the first word on Escape: it closes what the page opened.
        window.set_accelerator(id as i32, *key, on(SHIFT), on(CTRL), on(ALT), (*what != "stop") as i32);
    }
}

pub fn key(id: i32) -> i32 {
    let Some((_, _, what)) = KEYS.get(id as usize) else { return 0 };
    asked(what);
    1
}

/// A command from a key or from the menu: its name, or the number of a tab.
pub fn asked(what: &str) {
    // With no window there is only one thing to ask for: a Mac's menu stays when the window is hidden or gone.
    if !super::is_open() || with(|s| s.hidden) {
        if what == "new" { super::show(None) }
        return;
    }
    match what.parse::<usize>() {
        Ok(n) => command(&json!({ "do": "nth", "to": n - 1 })),
        Err(_) => command(&json!({ "do": what })),
    }
}
