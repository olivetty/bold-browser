//! The card in the corner and the icon in the top bar, for what plays: a small program of ours, `lector-card`, which this
//! starts with the window and speaks with, a line of JSON each way. It learns the title, the time and the rest from
//! Chromium's own media controls (MPRIS, or `now.rs` on a Mac); here, only what those do not know: whether the person is away from what plays,
//! and the pictures of its video.

use std::cell::RefCell;
use std::env;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{mini, session, tab, with};
use crate::devtools;
use crate::glue::{on_ui, on_ui_after};

/// From one picture of the video to the next, and between two looks at one that does not move.
const STEP: i64 = 33;
const STILL: i64 = 500;
/// How long the card is there before the page brings a smaller video: not for a glance at another window.
/// And how often it is told again, as the next video starts as large as ever.
const FIT: i64 = 8000;

#[derive(Default)]
struct Line {
    card: Option<SyncSender<Value>>,
    told: Value,
    started: Option<Instant>,
    /// How wide the card wants its pictures, 0 for none; and how many times it has changed its mind.
    width: u32,
    asks: u32,
    /// The tab whose video was made smaller.
    fitted: Option<u32>,
}

thread_local!(static LINE: RefCell<Line> = RefCell::default());

/// Starts the card. It waits, unseen, until something plays.
pub fn start() {
    // On a Mac it is an application of its own, or the system would take it for lector.
    let place = if cfg!(target_os = "macos") { "../Frameworks/lector Card.app/Contents/MacOS/lector Card" } else { "lector-card" };
    let Ok(program) = env::current_exe().map(|p| p.with_file_name(place)) else { return };
    let name = format!("org.mpris.MediaPlayer2.chromium.instance{}", std::process::id());
    let mut child = match Command::new(program).arg(name).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(e) => return eprintln!("lector: no card for what plays: {e}"),
    };
    let (input, output) = (child.stdin.take(), child.stdout.take());
    // One that hangs gets no more pictures, and holds nothing up.
    let (send, lines) = sync_channel::<Value>(4);
    thread::spawn(move || {
        let write = |input: &mut ChildStdin, line: Value| writeln!(input, "{line}").is_ok();
        if let Some(mut input) = input { lines.iter().take_while(|line| write(&mut input, line.clone())).for_each(drop) }
    });
    thread::spawn(move || {
        for line in output.into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
            if let Ok(said) = serde_json::from_str::<Value>(&line) { on_ui(move || told(&said)) }
        }
        let _ = child.wait();
        on_ui(ended);
    });
    LINE.with_borrow_mut(|l| *l = Line { card: Some(send), started: Some(Instant::now()), asks: l.asks + 1, ..Line::default() });
    tell();
}

/// It should not end before lector does. It is started again, but not over and over.
fn ended() {
    let long = LINE.with_borrow_mut(|l| {
        (l.card, l.width) = (None, 0);
        l.started.is_some_and(|s| s.elapsed() > Duration::from_secs(20))
    });
    if long && super::is_open() { start() }
}

/// Ends it, with the window.
pub fn stop() {
    #[cfg(target_os = "macos")]
    super::now::follow(false);
    LINE.with_borrow_mut(|l| *l = Line { asks: l.asks + 1, ..Line::default() });
}

/// Tells whether the person is away from what plays, if that has changed.
pub fn tell() {
    let now = with(|s| {
        let front = s.tabs.get(s.front).map(|t| t.id);
        let left = s.tabs.iter().any(|t| t.plays && Some(t.id) != front);
        json!({ "on": !s.no_mini, "away": s.hidden || left || s.active.is_none(), "small": s.small })
    });
    // Before the card hears that it is wanted, so that it does not come for what no longer plays.
    #[cfg(target_os = "macos")]
    {
        let wanted = |told: &Value| told["away"] == true && told["on"] == true;
        if LINE.with_borrow(|l| l.card.is_some() && wanted(&l.told) != wanted(&now)) { super::now::follow(wanted(&now)) }
    }
    LINE.with_borrow_mut(|l| {
        if l.told == now { return }
        if l.card.as_ref().is_some_and(|c| c.try_send(now.clone()).is_ok()) { l.told = now }
    });
}

fn told(said: &Value) {
    match said["do"].as_str().unwrap_or_default() {
        "watch" => {
            let width = said["width"].as_u64().unwrap_or(0).min(1600) as u32;
            let (asks, had) = LINE.with_borrow_mut(|l| {
                l.asks += 1;
                (l.asks, std::mem::replace(&mut l.width, width))
            });
            // The card is there, and shows the video if there is one.
            if width > 0 {
                watch(asks, had == 0);
                on_ui_after(FIT, move || fit(asks));
            } else if let Some(id) = LINE.with_borrow_mut(|l| l.fitted.take()) {
                mini::fit(id, false);
            }
        }
        // For a page that gives no picture, Chromium tells the desktop its own logo.
        "look" => if let Some(id) = mini::heard() {
            mini::ask(id, |said| { send(json!({ "art": said["art"], "level": said["level"], "hushed": said["hushed"] })); });
        },
        "tune" => if let Some(id) = mini::heard() { mini::tune(id, said["level"].as_f64().unwrap_or(1.0), said["hushed"] == true) },
        "small" => {
            with(|s| s.small = !s.small);
            session::save_soon();
            tell();
        }
        "quit" => mini::quit(),
        #[cfg(target_os = "macos")]
        "media" => super::now::order(said),
        what => mini::told(what),
    }
}

/// Draws the video of a page into a small picture, each time it is called: nothing for one that has not moved, `false`
/// when there is no video to draw any more, or the site does not let its pictures be read.
const DRAW: &str = "return (() => {
    const canvas = document.createElement('canvas'), pen = canvas.getContext('2d');
    let last = -1;
    return (width, again) => {
        if (!film.isConnected || !film.videoWidth) return false;
        if (film.currentTime === last && !again) return null;
        last = film.currentTime;
        width = Math.min(width, film.videoWidth);
        const height = Math.max(1, Math.round(width * film.videoHeight / film.videoWidth));
        if (canvas.width !== width || canvas.height !== height) [canvas.width, canvas.height] = [width, height];
        try { pen.drawImage(film, 0, 0, width, height); return canvas.toDataURL('image/jpeg', 0.8); } catch { return false; }
    };
})()";

fn fit(asks: u32) {
    let Some(id) = mini::heard().filter(|_| is_current(asks)) else { return };
    LINE.with_borrow_mut(|l| l.fitted = Some(id));
    mini::fit(id, true);
    on_ui_after(FIT, move || fit(asks));
}

fn is_current(asks: u32) -> bool {
    LINE.with_borrow(|l| l.asks == asks && l.width > 0)
}

/// Finds the video of the tab that is heard, and sends its pictures for as long as they are wanted.
fn watch(asks: u32, look: bool) {
    let Some(id) = mini::heard() else { return };
    let begin = move || {
        let Some((browser, film)) = tab(id, |t| (t.browser, t.film.clone())) else { return };
        let Some(frame) = film else {
            send(json!({ "frame": null }));
            // It may have only begun.
            return on_ui_after(3000, move || if is_current(asks) { watch(asks, true) });
        };
        let params = json!({ "expression": mini::with_film(DRAW) });
        let to = frame.clone();
        devtools::send_to(browser, to.as_deref(), "Runtime.evaluate", params, move |answer| {
            let draws = answer.unwrap_or_default()["result"]["objectId"].as_str().map(String::from);
            on_ui(move || if let Some(draws) = draws { step(asks, id, browser, frame, draws, true) });
        });
    };
    if !look { return begin() }
    mini::ask(id, move |_| if is_current(asks) { begin() });
}

fn step(asks: u32, id: u32, browser: i32, frame: Option<String>, draws: String, first: bool) {
    if !is_current(asks) || tab(id, |t| t.browser) != Some(browser) {
        return devtools::send_to(browser, frame.as_deref(), "Runtime.releaseObject", json!({ "objectId": draws }), |_| {});
    }
    let width = LINE.with_borrow(|l| l.width);
    let params = json!({ "objectId": draws, "functionDeclaration": "function (width, again) { return this(width, again); }", "arguments": [{ "value": width }, { "value": first }], "returnByValue": true });
    let (to, began) = (frame.clone(), Instant::now());
    devtools::send_to(browser, to.as_deref(), "Runtime.callFunctionOn", params, move |answer| {
        let drawn = answer.map(|mut a| a["result"]["value"].take()).unwrap_or(json!(false));
        on_ui(move || {
            if !is_current(asks) { return step(asks, id, browser, frame, draws, false) }
            let picture = drawn.as_str().and_then(|d| d.strip_prefix("data:image/jpeg;base64,"));
            if let Some(picture) = picture { send(json!({ "frame": picture })); }
            if drawn == false {
                send(json!({ "frame": null }));
                // The page may have changed its video for another.
                return on_ui_after(3000, move || if is_current(asks) { watch(asks, true) });
            }
            // What drawing took is part of the step, or the video would limp.
            let rest = if picture.is_some() { (STEP - began.elapsed().as_millis() as i64).max(1) } else { STILL };
            on_ui_after(rest, move || step(asks, id, browser, frame, draws, false));
        });
    });
}

/// Whether there was a place for it.
pub fn send(what: Value) -> bool {
    LINE.with_borrow(|l| l.card.as_ref().is_some_and(|card| card.try_send(what).is_ok()))
}
