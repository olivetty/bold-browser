//! What plays, as Chromium tells every desktop: its media controls on D-Bus (MPRIS). Asking it may take long when the
//! browser is busy, so it is asked here, on threads of their own.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

use crate::Event;

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
pub const SECOND: i64 = 1_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    /// The file of its picture.
    pub art: String,
    pub track: String,
    /// In microseconds, as all times here; none for a live stream.
    pub length: Option<i64>,
    pub previous: bool,
    pub next: bool,
}

pub enum Do {
    PlayPause,
    Pause,
    Previous,
    Next,
    Seek(i64),
    To(String, i64),
    Where,
}

/// Follows the player with this name, for as long as the program runs.
pub fn follow(name: String, tell: Sender<Event>) -> Sender<Do> {
    let (order, orders) = channel();
    let (to, said) = (name.clone(), tell.clone());
    thread::spawn(move || serve(&to, &orders, &said));
    // What it has changed, and that it came or went: in both cases all of it is read anew.
    for (path, interface, member, sender) in [(PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", name.as_str()), ("/org/freedesktop/DBus", "org.freedesktop.DBus", "NameOwnerChanged", "org.freedesktop.DBus")] {
        let (name, tell, sender) = (name.clone(), tell.clone(), sender.to_string());
        thread::spawn(move || {
            let look = || -> zbus::Result<()> {
                let bus = Connection::session()?;
                let mut rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).path(path)?.interface(interface)?.member(member)?.sender(sender.as_str())?;
                if member == "NameOwnerChanged" { rule = rule.arg(0, name.as_str())? }
                let changes = MessageIterator::for_match_rule(rule.build(), &bus, None)?;
                let _ = tell.send(Event::Now(read(&bus, &name)));
                for _ in changes {
                    if tell.send(Event::Now(read(&bus, &name))).is_err() { break }
                }
                Ok(())
            };
            if let Err(e) = look() { eprintln!("lector-card: no media controls: {e}") }
        });
    }
    order
}

fn serve(name: &str, orders: &Receiver<Do>, tell: &Sender<Event>) {
    let Ok(bus) = Connection::session() else { return };
    let Ok(player) = Proxy::new(&bus, name.to_string(), PATH, PLAYER) else { return };
    for order in orders {
        let done = match order {
            Do::PlayPause => player.call_method("PlayPause", &()),
            Do::Pause => player.call_method("Pause", &()),
            Do::Previous => player.call_method("Previous", &()),
            Do::Next => player.call_method("Next", &()),
            Do::Seek(by) => player.call_method("Seek", &(by)),
            Do::To(track, to) => match ObjectPath::try_from(track) {
                Ok(track) => player.call_method("SetPosition", &(track, to)),
                Err(_) => continue,
            },
            Do::Where => {
                // Chromium does not announce the time as it passes.
                if let Some(at) = properties(&bus, name).and_then(|p| i64::try_from(p.get("Position")?.try_clone().ok()?).ok()) {
                    let _ = tell.send(Event::At(at));
                }
                continue;
            }
        };
        // It may just have ended.
        let _ = done;
    }
}

fn properties(bus: &Connection, name: &str) -> Option<HashMap<String, OwnedValue>> {
    let all = bus.call_method(Some(name), PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(PLAYER)).ok()?;
    all.body().deserialize().ok()
}

fn read(bus: &Connection, name: &str) -> Option<Now> {
    let all = properties(bus, name)?;
    let text = |v: Option<&OwnedValue>| v.and_then(|v| match &**v { Value::Str(s) => Some(s.to_string()), Value::ObjectPath(p) => Some(p.to_string()), _ => None }).unwrap_or_default();
    let yes = |key: &str| all.get(key).is_some_and(|v| matches!(**v, Value::Bool(true)));
    let state = text(all.get("PlaybackStatus"));
    if state != "Playing" && state != "Paused" { return None }
    let about: HashMap<String, OwnedValue> = all.get("Metadata").and_then(|m| m.try_clone().ok()).and_then(|m| m.try_into().ok()).unwrap_or_default();
    let artists: Vec<String> = about.get("xesam:artist").and_then(|a| a.try_clone().ok()).and_then(|a| a.try_into().ok()).unwrap_or_default();
    let length = about.get("mpris:length").and_then(|l| i64::try_from(l.try_clone().ok()?).ok());
    let title = text(about.get("xesam:title"));
    Some(Now {
        playing: state == "Playing",
        title: if title.is_empty() { "lector".into() } else { title },
        artist: artists.into_iter().filter(|a| !a.is_empty()).collect::<Vec<_>>().join(", "),
        art: text(about.get("mpris:artUrl")).strip_prefix("file://").unwrap_or_default().into(),
        track: text(about.get("mpris:trackid")),
        length: length.filter(|l| (1..86_400 * SECOND).contains(l)),
        previous: yes("CanGoPrevious"),
        next: yes("CanGoNext"),
    })
}
