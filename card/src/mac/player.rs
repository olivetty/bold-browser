//! What plays, on a Mac. Chromium tells it to the system from inside lector, where alone it can be read and told what to do:
//! so it comes from lector and goes back to it, a line each time (`now.rs` there).

use std::sync::mpsc::{Sender, channel};
use std::thread;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::media::{Do, Now, SECOND};
use crate::{Event, say};

pub fn cover(art: &str) -> Option<Vec<u8>> {
    STANDARD.decode(art).ok()
}

/// What a line of lector's tells of what plays, if it does.
pub fn heard(said: &Value) -> Option<Event> {
    if let Some(at) = said["at"].as_i64() { return Some(Event::At(at)) }
    let now = said.get("now")?;
    if now.is_null() { return Some(Event::Now(None)) }
    let text = |key: &str| now[key].as_str().unwrap_or_default().to_string();
    let title = text("title");
    Some(Event::Now(Some(Now {
        playing: now["playing"] == true,
        track: format!("{title} {}", text("artist")),
        title: if title.is_empty() { "lector".into() } else { title },
        artist: text("artist"),
        art: text("art"),
        length: now["length"].as_i64().filter(|l| (1..86_400 * SECOND).contains(l)),
        previous: now["previous"] == true,
        next: now["next"] == true,
    })))
}

pub fn follow(_name: String, _tell: Sender<Event>) -> Sender<Do> {
    let (order, orders) = channel();
    thread::spawn(move || {
        for order in orders {
            let (what, at) = match order {
                Do::PlayPause => ("toggle", 0),
                Do::Pause => ("pause", 0),
                Do::Previous => ("previous", 0),
                Do::Next => ("next", 0),
                Do::Seek(by) => ("by", by),
                Do::To(_, at) => ("to", at),
                Do::Where => ("where", 0),
            };
            say(json!({ "do": "media", "what": what, "at": at }));
        }
    });
    order
}
