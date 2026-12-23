//! The tabs kept from one run to the next, asleep: only the one in front loads.

use std::fs;

use serde_json::{Value, json};

use super::tabs::Tab;
use super::{WindowSize, stats, with};
use crate::glue::on_ui_after;
use crate::{paths, shields};

/// Saves in a moment, once for the many changes a page makes as it loads.
pub fn save_soon() {
    if !with(|s| std::mem::replace(&mut s.saving, true)) {
        on_ui_after(1000, || {
            if with(|s| std::mem::take(&mut s.saving)) { save() }
        });
    }
}

pub fn save() {
    let kept = with(|s| {
        let tabs: Vec<Value> = s.tabs.iter().filter(|t| !t.url.is_empty()).map(|t| json!({
            "url": t.url, "title": t.title, "icon": t.icon, "reader": t.reader, "before": t.before, "place": t.place,
        })).collect();
        // Blank tabs are not kept.
        let front = s.tabs.iter().take(s.front).filter(|t| !t.url.is_empty()).count();
        json!({ "window": [s.size.width, s.size.height, s.size.maximized], "tabs": tabs, "front": front, "shields_off": shields::sites_off(), "stats": stats::is_open(), "mini": !s.no_mini, "small": s.small, "history": !s.no_history, "online": s.online })
    });
    paths::write(&paths::session(), kept.to_string().as_bytes());
}

fn kept() -> Option<Value> {
    serde_json::from_slice(&fs::read(paths::session()).ok()?).ok()
}

/// The size the window had.
pub fn size() -> WindowSize {
    let kept = kept().and_then(|k| serde_json::from_value(k["window"].clone()).ok());
    kept.map_or_else(WindowSize::default, |(width, height, maximized): (i32, i32, bool)| WindowSize { width: width.max(420), height: height.max(240), maximized })
}

pub fn restore() {
    let Some(kept) = kept() else { return };
    if kept["stats"] == true {
        stats::toggle();
    }
    let words = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>();
    shields::set_sites_off(words(&kept["shields_off"]));
    with(|s| {
        s.no_mini = kept["mini"] == false;
        s.small = kept["small"] == true;
        s.no_history = kept["history"] == false;
        s.online = kept["online"] == true;
        for t in kept["tabs"].as_array().into_iter().flatten() {
            let word = |name: &str| t[name].as_str().unwrap_or_default().to_string();
            s.next += 1;
            s.tabs.push(Tab {
                id: s.next, url: word("url"), title: word("title"), icon: word("icon"), reader: t["reader"] == true, before: words(&t["before"]),
                place: serde_json::from_value(t["place"].clone()).unwrap_or_default(), ..Tab::default()
            });
        }
        s.front = (kept["front"].as_u64().unwrap_or(0) as usize).min(s.tabs.len().saturating_sub(1));
    });
}
