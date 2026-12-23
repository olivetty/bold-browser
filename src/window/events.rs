//! What the window's browsers report.

use std::time::Instant;

use cef::*;
use serde_json::json;

use super::{past, paint, place, tab, tabs, tell_bar, with};
use crate::browser::Role;
use crate::devtools;
use crate::glue::string;

pub fn created(role: Role, browser: &mut Browser) {
    if let Role::Page(id) | Role::Reader(id) | Role::History(id) = role {
        tab(id, |t| t.browser = browser.identifier());
    }
}

/// A page of ours is loaded and can be told what to show.
pub fn ready(role: Role) {
    match role {
        Role::Bar => {
            crate::update::begin();
            // Read before it is needed.
            std::thread::spawn(|| drop(crate::history::book()));
            // Around the list one sees the page.
            if let Some(browser) = with(|s| s.bar.clone()).and_then(|b| b.browser()) {
                devtools::send(browser.identifier(), "Emulation.setDefaultBackgroundColorOverride", json!({ "color": { "r": 0, "g": 0, "b": 0, "a": 0 } }), |_| {});
            }
            paint();
            if super::front().and_then(|id| tab(id, |t| t.url.is_empty())) == Some(true) {
                super::commands::type_address();
            }
        }
        Role::Reader(id) => tabs::read(id),
        Role::History(id) => {
            tab(id, |t| (t.title, t.icon, t.loading) = ("History".into(), super::HISTORY_ICON.into(), false));
            paint();
            past::show(id, &json!({}));
        }
        _ => {}
    }
}

pub fn loading(id: u32, on: bool, back: bool, forward: bool) {
    tab(id, |t| {
        (t.loading, t.back, t.forward) = (on, back, forward);
        if on {
            t.began = Some(Instant::now());
        } else if let Some(began) = t.began.take() {
            // A step inside the page (`pushState`, `#part`) loads nothing: the page's own time stays.
            t.took = t.took.or(Some(began.elapsed()));
        }
    });
    paint();
}

/// A new page has begun to come.
pub fn started(id: u32) {
    tab(id, |t| (t.took, t.failed) = (None, false));
}

/// The page is there: back to where the person was in it.
pub fn loaded(id: u32) {
    let Some(Some((view, (x, y)))) = tab(id, |t| t.view.clone().zip(t.place.take())) else { return };
    if (x, y) != (0.0, 0.0) {
        super::tell(&view, &format!("scrollTo({x},{y})"));
    }
}

pub fn titled(id: u32, title: String) {
    tab(id, |t| t.title = title);
    paint();
}

pub fn moved(id: u32, url: String) {
    tab(id, |t| {
        let site = |u: &str| u.split('/').take(3).collect::<Vec<_>>().join("/");
        if site(&t.url) != site(&url) {
            t.icon.clear();
            // What the person shared was that site, not wherever the tab goes next.
            (t.shared, t.used) = (false, None);
        }
        let (other, due) = (t.url != url, t.due.take());
        t.url = url.clone();
        // A tab that wakes, or a page loaded again, is no new visit.
        if let Some(typed) = due.or(other.then_some(false)) { past::soon(id, url, typed) }
    });
    paint();
}

pub fn icon(id: u32, url: String) {
    tab(id, |t| t.icon = url);
    past::icon_soon(id);
    paint();
}

pub fn status(text: String) {
    tell_bar("say", json!(text));
}

pub fn found(active: i32, count: i32) {
    tell_bar("found", json!([active, count]));
}

pub fn fullscreen(on: bool) {
    let (window, bar) = with(|s| {
        s.fullscreen = on;
        (s.window.clone(), s.bar.clone())
    });
    let (Some(window), Some(bar)) = (window, bar) else { return };
    View::from(&bar).set_visible(!on as i32);
    window.set_fullscreen(on as i32);
    place();
}

pub fn crashed(id: u32) {
    let view = tab(id, |t| {
        (t.loading, t.kept, t.plays) = (false, false, false);
        t.view.take()
    });
    if let Some(Some(view)) = view {
        tabs::retire(view);
    }
    status(format!("The page crashed. Reload it with {}.", if cfg!(target_os = "macos") { "⌘R" } else { "F5" }));
    paint();
}

pub fn show_error(role: Role, frame: &mut Frame, message: &str, url: &str) {
    if let Role::Page(id) = role { tab(id, |t| t.failed = true); }
    let said = json!([message.trim_start_matches("net::"), url]);
    let code = format!(
        "{{const [why,url]={said},b=document.createElement('div');b.style='font:16px system-ui;max-width:36em;margin:18vh auto;padding:0 2em;overflow-wrap:anywhere';\
         b.append(Object.assign(document.createElement('h1'),{{textContent:'This page did not open',style:'font-size:1.5em'}}),Object.assign(document.createElement('p'),{{textContent:url}}),\
         Object.assign(document.createElement('p'),{{textContent:why,style:'opacity:.6'}}));document.body.replaceChildren(b)}}"
    );
    frame.execute_java_script(Some(&string(&code)), None, 0);
}

/// Where the toolbar can be taken to move the window.
pub fn draggable(regions: &[DraggableRegion]) {
    if let Some(window) = with(|s| s.window.clone()) {
        window.set_draggable_regions(Some(regions));
    }
}
