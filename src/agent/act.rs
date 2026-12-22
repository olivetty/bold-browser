//! Acting on a live page as a person does: real clicks and keys, sent to the browser itself.

use serde_json::{Value, json};

use super::{settle, state};
use crate::devtools::{call, eval};

pub enum Action {
    Click(u32),
    Type { field: u32, text: String, enter: bool },
    Choose { field: u32, option: String },
    Press(String),
    /// To the end of the page, for the pages that load more there.
    ScrollDown,
    Back,
    Forward,
    Reload,
}

/// What came of it besides the page itself.
#[derive(Default)]
pub struct Outcome {
    /// What the page said in dialogs.
    pub said: Vec<String>,
    /// Addresses it opened in new windows.
    pub popups: Vec<String>,
}

/// The element that a label names, as `e`.
const FIND: &str = "const e = globalThis.lector?.elements.get(REF)?.deref(); if (!e?.isConnected) return { gone: true };";

fn on_element(browser: i32, element: u32, script: &str) -> Result<Value, String> {
    let answer = eval(browser, &format!("(() => {{ {} {script} }})()", FIND.replace("REF", &element.to_string())), 10)?;
    match (answer["gone"] == true, answer["error"].as_str()) {
        (true, _) => Err("that element is no longer on the page: read it again for its labels now".into()),
        (_, Some(error)) => Err(error.into()),
        _ => Ok(answer),
    }
}

pub fn act(browser: i32, action: Action) -> Result<Outcome, String> {
    state(browser, |s| (s.error, s.said, s.popups) = (None, Vec::new(), Vec::new()));
    match action {
        Action::Click(element) => click(browser, element)?,
        Action::Type { field, text, enter } => {
            on_element(
                browser,
                field,
                "if (e.disabled || e.readOnly) return { error: 'that field cannot be typed in' };
                 e.scrollIntoView({ block: 'center', behavior: 'instant' }); e.focus();
                 if (e.select) e.select(); else getSelection().selectAllChildren(e); return {};",
            )?;
            if text.is_empty() {
                press(browser, "Delete")?;
            } else {
                call(browser, "Input.insertText", json!({ "text": text }), 10)?;
            }
            if enter {
                press(browser, "Enter")?;
            }
        }
        Action::Choose { field, option } => {
            let script = format!(
                "if (e.tagName !== 'SELECT') return {{ error: 'that field is not a list: click it instead' }};
                 const want = {}.trim().toLowerCase(), all = [...e.options];
                 const o = all.find(o => o.label.trim().toLowerCase() === want) || all.find(o => o.value.toLowerCase() === want) || all.find(o => o.label.toLowerCase().includes(want));
                 if (!o) return {{ error: 'no such option; there are: ' + all.slice(0, 50).map(o => o.label.trim()).join(' / ') }};
                 e.value = o.value; o.selected = true;
                 e.dispatchEvent(new Event('input', {{ bubbles: true }})); e.dispatchEvent(new Event('change', {{ bubbles: true }})); return {{}};",
                Value::from(option)
            );
            on_element(browser, field, &script)?;
        }
        Action::Press(key) => press(browser, &key)?,
        Action::ScrollDown => {
            eval(browser, "scrollTo({ top: document.documentElement.scrollHeight, behavior: 'instant' })", 10)?;
        }
        Action::Back => travel(browser, -1)?,
        Action::Forward => travel(browser, 1)?,
        Action::Reload => {
            call(browser, "Page.reload", json!({}), 10)?;
        }
    }
    // A click takes a moment to start a load.
    std::thread::sleep(std::time::Duration::from_millis(150));
    settle(browser);
    let (error, outcome) = state(browser, |s| (s.error.take(), Outcome { said: std::mem::take(&mut s.said), popups: std::mem::take(&mut s.popups) }));
    error.map_or(Ok(outcome), |why| Err(format!("the page did not open: {why}")))
}

fn click(browser: i32, element: u32) -> Result<(), String> {
    let place = on_element(
        browser,
        element,
        "if (e.disabled) return { error: 'that is disabled now' };
         let x, y, top;
         const look = () => {
             const box = [...e.getClientRects()].find(r => r.width > 1 && r.height > 1);
             if (!box) return null;
             (x = box.x + box.width / 2, y = box.y + box.height / 2);
             top = e.getRootNode().elementFromPoint?.(x, y);
             return !!top && (e.contains(top) || top.contains(e) || [...(e.labels || [])].some(l => l.contains(top)) || top.getRootNode() !== e.getRootNode());
         };
         // Where it is, if it can be pressed there: a person may be looking at the page.
         let own = !window.frameElement && look();
         if (!own) { e.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); own = look(); }
         if (own === null) { e.click(); return { done: true }; }
         if (top && !own) {
             const what = (top.closest('[role=dialog],dialog,[aria-label],[id]') || top);
             const text = (what.getAttribute('aria-label') || what.innerText || what.id || what.tagName).trim().replace(/\\s+/g, ' ').slice(0, 80);
             return { error: `it is covered by \"${text}\": act on that first` };
         }
         for (let w = e.ownerDocument.defaultView; w.frameElement; w = w.parent) { const f = w.frameElement.getBoundingClientRect(); x += f.x; y += f.y; }
         return { x, y };",
    )?;
    if place["done"] == true {
        return Ok(());
    }
    for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
        let button = if kind == "mouseMoved" { "none" } else { "left" };
        call(browser, "Input.dispatchMouseEvent", json!({ "type": kind, "x": place["x"], "y": place["y"], "button": button, "buttons": buttons, "clickCount": 1 }), 10)?;
    }
    Ok(())
}

/// Presses a key by its name in the web's own terms (`Enter`, `ArrowDown`, `a`), with `Control+` and the like before it.
fn press(browser: i32, combination: &str) -> Result<(), String> {
    let mut held = 0;
    let mut key = combination.trim();
    while let Some((before, rest)) = key.split_once('+').filter(|(b, r)| !b.is_empty() && !r.is_empty()) {
        held |= match before.to_ascii_lowercase().as_str() {
            "alt" => 1,
            "control" | "ctrl" => 2,
            "meta" => 4,
            "shift" => 8,
            _ => return Err(format!("\"{before}\" is not Control, Shift, Alt or Meta")),
        };
        key = rest;
    }
    let named = [
        ("Backspace", 8, ""), ("Tab", 9, ""), ("Enter", 13, "\r"), ("Escape", 27, ""), ("Space", 32, " "), ("PageUp", 33, ""), ("PageDown", 34, ""), ("End", 35, ""), ("Home", 36, ""),
        ("ArrowLeft", 37, ""), ("ArrowUp", 38, ""), ("ArrowRight", 39, ""), ("ArrowDown", 40, ""), ("Delete", 46, ""),
    ];
    let one = key.chars().next().filter(|_| key.chars().count() == 1);
    let (name, code, text) = match (named.iter().find(|k| k.0.eq_ignore_ascii_case(key)), one) {
        (Some(k), _) => (if k.0 == "Space" { " ".into() } else { k.0.to_string() }, k.1, k.2.to_string()),
        (None, Some(c)) => (c.to_string(), if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() as i32 } else { 0 }, c.to_string()),
        _ => return Err(format!("no key is named \"{key}\": use names such as Enter, Escape, Tab, ArrowDown, or one character")),
    };
    let text = if held & 7 == 0 { text } else { String::new() };
    let down = if text.is_empty() { "rawKeyDown" } else { "keyDown" };
    let physical = if one.is_some_and(|c| c.is_ascii_alphabetic()) { format!("Key{}", name.to_ascii_uppercase()) } else if name == " " { "Space".into() } else { name.clone() };
    call(browser, "Input.dispatchKeyEvent", json!({ "type": down, "key": name, "code": physical, "text": text, "windowsVirtualKeyCode": code, "modifiers": held }), 10)?;
    call(browser, "Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": name, "code": physical, "windowsVirtualKeyCode": code, "modifiers": held }), 10)?;
    Ok(())
}

fn travel(browser: i32, by: i64) -> Result<(), String> {
    let history = call(browser, "Page.getNavigationHistory", json!({}), 10)?;
    let to = history["currentIndex"].as_i64().unwrap_or(0) + by;
    let entry = usize::try_from(to).ok().and_then(|i| history["entries"].get(i)).ok_or("there is no page there in this tab's history")?;
    call(browser, "Page.navigateToHistoryEntry", json!({ "entryId": entry["id"] }), 10).map(|_| ())
}

/// The page as it looks now: a JPEG, in base64, at most `WIDEST` across. It is made smaller here, not by asking
/// Chromium for a smaller one: that would redraw the page in front of the person.
pub fn screenshot(browser: i32) -> Result<String, String> {
    const WIDEST: u32 = 1568;
    let picture = call(browser, "Page.captureScreenshot", json!({ "format": "jpeg", "quality": 85 }), 20)?;
    let data = picture["data"].as_str().ok_or("no picture came")?;
    let smaller = format!(
        "(async () => {{
             const whole = await createImageBitmap(new Blob([Uint8Array.from(atob('{data}'), c => c.charCodeAt(0))], {{ type: 'image/jpeg' }}));
             const by = {WIDEST} / Math.max(whole.width, whole.height);
             if (by >= 1) return null;
             const canvas = new OffscreenCanvas(Math.round(whole.width * by), Math.round(whole.height * by)), pen = canvas.getContext('2d');
             pen.imageSmoothingQuality = 'high'; pen.drawImage(whole, 0, 0, canvas.width, canvas.height);
             const bytes = new Uint8Array(await (await canvas.convertToBlob({{ type: 'image/jpeg', quality: .8 }})).arrayBuffer());
             let text = ''; for (let i = 0; i < bytes.length; i += 32768) text += String.fromCharCode(...bytes.subarray(i, i + 32768));
             return btoa(text);
         }})()"
    );
    Ok(eval(browser, &smaller, 20)?.as_str().unwrap_or(data).to_string())
}
