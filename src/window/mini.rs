//! What plays goes on when the person leaves it, by another tab or by closing the window, which is then only hidden
//! until what plays ends. A card shows it, in the corner of the screen (`player.rs`).

use cef::*;
use serde_json::{Value, json};

use super::tabs::Tab;
use super::{front, paint, player, session, tab, tabs, tell_bar, with};
use crate::devtools;
use crate::glue::{on_ui, on_ui_after};

/// How often a hidden window looks whether something still plays, and after how many silent looks it ends: a pause of
/// five minutes, for a phone call.
const LOOK: i64 = 5000;
const SILENT: u32 = 60;

/// What a page, or a frame of it from another site, holds: whether it plays aloud, in its shadow trees too (a player
/// without an element in the page says so itself), the size of its video, text that would be lost, its place.
const ASK: &str = "(() => {
    const all = r => [...r.querySelectorAll('*')].flatMap(e => [...e.matches('video,audio') ? [e] : [], ...e.shadowRoot ? all(e.shadowRoot) : []]);
    const players = all(document).filter(m => !m.muted && m.volume > 0), size = v => v.clientWidth * v.clientHeight || 1;
    const film = players.filter(m => m.videoWidth && m.currentTime > 0).sort((a, b) => a.paused - b.paused || size(b) - size(a))[0];
    const typed = [...document.querySelectorAll('textarea,input:not([type]),input[type=text],input[type=email],input[type=tel],input[type=number],input[type=url]')]
        .some(f => f.value !== f.defaultValue && f.value.length > 2 && f.checkVisibility?.());
    const plays = players.some(m => !m.paused && !m.ended) || navigator.mediaSession?.playbackState === 'playing';
    SHOW
    const art = !!navigator.mediaSession?.metadata?.artwork?.length;
    return { x: scrollX, y: scrollY, typed, plays, art, film: film ? size(film) : 0 };
})()";

/// `ASK` up to where the video is known, and then this.
pub fn with_film(then: &str) -> String {
    ASK.replace("SHOW", &format!("if (!film) return; {then}"))
}

/// Asks the page of a tab, with its frames, what it holds. `then` gets it in one: `plays`, `typed`, whether it gave a
/// picture for what plays (`art`), and the place `x`, `y`.
pub fn ask(id: u32, then: impl FnOnce(Value) + Send + 'static) {
    let browser = tab(id, |t| t.browser).unwrap_or(0);
    devtools::everywhere(browser, &ASK.replace("SHOW", ""), move |answers| {
        on_ui(move || {
            let any = |what: &str| answers.iter().any(|(_, said)| said[what] == true);
            let film = answers.iter().filter(|(_, said)| said["film"].as_u64() > Some(0)).max_by_key(|(_, said)| said["film"].as_u64());
            tab(id, |t| t.film = film.map(|(frame, _)| frame.clone()));
            let page = answers.first().map(|(_, said)| said.clone()).unwrap_or_default();
            then(json!({ "plays": any("plays"), "typed": any("typed"), "art": any("art"), "x": page["x"], "y": page["y"] }));
        });
    });
}

/// The tab that is heard: one left while it played, or the one in front.
pub fn heard() -> Option<u32> {
    with(|s| s.tabs.iter().find(|t| t.plays).map(|t| t.id)).or_else(front)
}

/// What the card of the desktop asks for.
pub fn told(what: &str) {
    let Some(id) = heard() else { return };
    match what {
        "home" => home(id),
        "stop" => stop(id),
        _ => {}
    }
}

/// To the page that plays, wherever the person is.
fn home(id: u32) {
    if let Some(at) = with(|s| s.tabs.iter().position(|t| t.id == id)).filter(|_| front() != Some(id)) { tabs::show(at) }
    super::show(None);
}

/// The person has heard enough. What played is paused by now.
fn stop(id: u32) {
    tab(id, |t| (t.plays, t.kept) = (false, false));
    let (hidden, more) = with(|s| (s.hidden, s.tabs.iter().any(|t| t.plays)));
    match hidden {
        true if !more => quit(),
        true => tabs::sleep(id),
        false if front() != Some(id) => tabs::leave(id),
        false => {}
    }
    player::tell();
}

/// Keeps what a tab that is left has said, and whether it stays awake: for what it plays, or for `typed` text too.
pub fn keep(t: &mut Tab, said: &Value, typed: bool) {
    t.plays = said["plays"] == true;
    t.kept = t.plays || (typed && said["typed"] == true);
    if !t.kept {
        t.place = said["x"].as_f64().zip(said["y"].as_f64());
    }
}

/// Whether the window may close now. If not, its pages are asked first, and then it closes or hides.
pub fn may_close() -> bool {
    let awake = with(|s| {
        if s.closing || s.no_mini { return None }
        let awake: Vec<u32> = s.tabs.iter().filter(|t| t.browser != 0 && !t.reader).map(|t| t.id).collect();
        (!awake.is_empty()).then_some(awake)
    });
    let Some(awake) = awake else { return true };
    // A second press of the button changes nothing.
    if with(|s| s.hidden || !s.asked.is_empty()) { return false }
    with(|s| s.asked = awake.clone());
    for id in awake {
        ask(id, move |said| {
            if with(|s| !s.asked.contains(&id)) { return }
            tab(id, |t| keep(t, &said, false));
            with(|s| s.asked.retain(|a| *a != id));
            if with(|s| s.asked.is_empty()) { settle() }
        });
    }
    // A page that hangs does not hold the window.
    on_ui_after(2000, || {
        let late = with(|s| std::mem::take(&mut s.asked));
        late.iter().for_each(|id| { tab(*id, |t| (t.plays, t.kept) = (false, false)); });
        if !late.is_empty() { settle() }
    });
    false
}

fn settle() {
    if !with(|s| s.tabs.iter().any(|t| t.plays)) { return quit() }
    let (window, silent) = with(|s| {
        s.hidden = true;
        s.hides += 1;
        (s.window.clone(), s.tabs.iter().filter(|t| !t.plays).map(|t| t.id).collect::<Vec<_>>())
    });
    if let Some(window) = window { window.hide() }
    session::save();
    silent.into_iter().for_each(tabs::sleep);
    player::tell();
    look(with(|s| s.hides), 0);
}

/// Ends a hidden window in which nothing has played for a while.
fn look(hides: u32, silent: u32) {
    on_ui_after(LOOK, move || {
        if !with(|s| s.hidden && s.hides == hides) { return }
        if silent >= SILENT { return quit() }
        let Some(id) = with(|s| s.tabs.iter().find(|t| t.plays).map(|t| t.id)) else { return quit() };
        ask(id, move |said| look(hides, if said["plays"] == true { 0 } else { silent + 1 }));
    });
}

/// Brings a hidden window back.
pub fn unhide(window: &Window) -> bool {
    let hidden = with(|s| std::mem::take(&mut s.hidden));
    if hidden { window.show() }
    hidden
}

/// Closes the window, whatever plays.
pub fn quit() {
    if let Some(window) = with(|s| s.window.clone()) {
        with(|s| s.closing = true);
        window.close();
    }
}

pub fn switch() {
    let off = with(|s| { s.no_mini = !s.no_mini; s.no_mini });
    tell_bar("say", json!(if off { "Closing the window stops what plays" } else { "What plays goes on when you leave it" }));
    paint();
}

pub fn is_on() -> bool {
    with(|s| !s.no_mini)
}
