//! What the lists do inside a page: hide the places of ads, and run uBlock's small scripts before the page's own.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::{Value, json};
use url::Url;

use super::{ENGINE, forget, is_off};
use crate::devtools;
use crate::glue::{on_ui, on_ui_after};

/// The style that hides the places where a page's ads were.
pub fn style(url: &str) -> Option<String> {
    if is_off(url) {
        return None;
    }
    let engine = ENGINE.read().unwrap();
    let hidden = engine.as_ref()?.url_cosmetic_resources(url).hide_selectors;
    (!hidden.is_empty()).then(|| rules(hidden.iter()))
}

/// Hides what the lists name by class or id alone. Those rules are tens of thousands, so the page is first asked which
/// names it has: once loaded, and again for what came late.
pub fn hide_named(browser: i32) {
    const NAMES: &str = "(() => { const c = new Set(), i = new Set(); for (const e of document.querySelectorAll('[class],[id]')) { e.classList.forEach(n => c.add(n)); if (e.id) i.add(e.id); } return { url: location.href, classes: [...c].slice(0, 5000), ids: [...i].slice(0, 5000) }; })()";
    let ask = move || {
        devtools::send(browser, "Runtime.evaluate", json!({ "expression": NAMES, "returnByValue": true }), move |answer| {
            let said = answer.unwrap_or_default()["result"]["value"].take();
            let names = |of: &str| said[of].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>();
            let Some(style) = style_for_names(said["url"].as_str().unwrap_or_default(), &names("classes"), &names("ids")) else { return };
            on_ui(move || devtools::send(browser, "Runtime.evaluate", json!({ "expression": add_style(&style) }), |_| {}));
        });
    };
    ask();
    on_ui_after(2000, ask);
}

fn style_for_names(url: &str, classes: &[&str], ids: &[&str]) -> Option<String> {
    if is_off(url) {
        return None;
    }
    let engine = ENGINE.read().unwrap();
    let engine = engine.as_ref()?;
    let site = engine.url_cosmetic_resources(url);
    if site.generichide {
        return None;
    }
    let hidden = engine.hidden_class_id_selectors(classes, ids, &site.exceptions);
    (!hidden.is_empty()).then(|| rules(hidden.iter()))
}

/// One rule each: a selector that Chromium does not know spoils only its own.
fn rules<'a>(hidden: impl Iterator<Item = &'a String>) -> String {
    hidden.map(|s| format!("{s}{{display:none!important}}\n")).collect()
}

/// The script that adds a style to a page.
pub fn add_style(style: &str) -> String {
    format!("{{const s=document.createElement('style');s.textContent={};(document.head||document.documentElement).append(s)}}", Value::from(style))
}

/// What the lists run in a page before its own scripts: YouTube's ads come from the same place as its videos, and only
/// a script can take them out of what the page is told to play.
pub fn script(url: &str) -> Option<String> {
    if is_off(url) {
        return None;
    }
    let script = ENGINE.read().unwrap().as_ref()?.url_cosmetic_resources(url).injected_script;
    let host = Url::parse(url).ok()?.host_str().map(Value::from)?;
    (!script.is_empty()).then(|| format!("if (location.hostname === {host}) (() => {{ const scriptletGlobals = {{}};\n{script}\n}})();"))
}

thread_local! {
    /// The scripts each browser runs at its next page, by the names that Chromium gave them.
    static BEFORE: RefCell<HashMap<i32, Vec<String>>> = RefCell::default();
}

/// A browser is about to open `url`: hands Chromium the page's script now, since later would be too late.
pub fn before_page(browser: i32, url: &str) {
    forget(browser);
    for old in BEFORE.with_borrow_mut(|b| b.remove(&browser)).unwrap_or_default() {
        devtools::send(browser, "Page.removeScriptToEvaluateOnNewDocument", json!({ "identifier": old }), |_| {});
    }
    if let Some(script) = script(url) {
        devtools::send(browser, "Page.enable", json!({}), |_| {});
        devtools::send(browser, "Page.addScriptToEvaluateOnNewDocument", json!({ "source": script }), move |answer| {
            if let Some(name) = answer.ok().and_then(|a| a["identifier"].as_str().map(str::to_string)) {
                on_ui(move || BEFORE.with_borrow_mut(|b| b.entry(browser).or_default().push(name)));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use adblock::Engine;
    use adblock::lists::{FilterSet, ParseOptions};
    use adblock::resources::{PermissionMask, Resource};

    use super::super::{SCRIPTLETS, raise};
    use super::*;

    #[test]
    fn names_alone_are_hidden() {
        let mut set = FilterSet::new(false);
        set.add_filter_list("##.ads-banner\n###top-ad\nplain.example#@#.ads-banner\n@@||quiet.example^$generichide".to_string(), ParseOptions::default());
        raise(Engine::new_with_filter_set(set));
        let style = |url: &str| style_for_names(url, &["ads-banner", "text"], &["top-ad"]).unwrap_or_default();
        for url in ["https://a.example/", "http://127.0.0.1:8080/ads"] {
            assert!(style(url).contains(".ads-banner{display:none") && style(url).contains("#top-ad{"), "{url}: {}", style(url));
        }
        assert!(!style("https://plain.example/").contains(".ads-banner"));
        assert_eq!(style("https://quiet.example/"), "");
    }

    #[test]
    fn only_trusted_lists_may_use_trusted_scripts() {
        let rule = "tube.example##+js(trusted-rpfr, '\"ads\"', '\"none\"', player?)\ntube.example##+js(set, page.ads, undefined)";
        let script = |trusted: u8| {
            let mut set = FilterSet::new(false);
            set.add_filter_list(rule.to_string(), ParseOptions { permissions: PermissionMask::from_bits(trusted), ..ParseOptions::default() });
            let mut engine = Engine::new_with_filter_set(set);
            engine.use_resources(serde_json::from_str::<Vec<Resource>>(SCRIPTLETS).unwrap());
            engine.url_cosmetic_resources("https://tube.example/").injected_script
        };
        assert!(script(0).contains("setConstant(\"page.ads\"") && !script(0).contains("replaceFetchResponse"), "{}", script(0));
        assert!(script(1).contains("player?"), "{}", script(1));
    }
}
