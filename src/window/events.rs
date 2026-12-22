//! What the window's browsers report.

use std::time::Instant;

use cef::*;
use serde_json::json;

use super::{paint, tab, tabs, tell_bar, with};
use crate::browser::Role;
use crate::glue::string;

pub fn created(role: Role, browser: &mut Browser) {
    if let Role::Page(id) | Role::Reader(id) = role {
        tab(id, |t| t.browser = browser.identifier());
    }
}

/// A page of ours is loaded and can be told what to show.
pub fn ready(role: Role) {
    match role {
        Role::Bar => {
            crate::update::begin();
            paint();
            if super::front().and_then(|id| tab(id, |t| t.url.is_empty())) == Some(true) {
                super::commands::type_address();
            }
        }
        Role::Reader(id) => tabs::read(id),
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
    tab(id, |t| t.took = None);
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
        t.url = url;
    });
    paint();
}

pub fn icon(id: u32, url: String) {
    tab(id, |t| t.icon = url);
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
    window.layout();
}

pub fn crashed(id: u32) {
    let view = tab(id, |t| {
        (t.loading, t.kept, t.plays) = (false, false, false);
        t.view.take()
    });
    if let Some(Some(view)) = view {
        tabs::retire(view);
    }
    status("The page crashed. Reload it with F5.".into());
    paint();
}

pub fn show_error(frame: &mut Frame, message: &str, url: &str) {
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
