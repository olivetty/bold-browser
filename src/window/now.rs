//! What plays, for the card on a Mac. Chromium tells the system from inside this program (`MPNowPlayingInfoCenter`), and
//! takes its orders the same way: both are read and given here, and go to the card and come from it (`player.rs`). On Linux
//! the card does this by itself, over D-Bus.

use std::cell::RefCell;

use block2::RcBlock;
use cef::{CefString, base64_encode};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_foundation::{NSDate, NSDictionary, NSNumber, NSSize, NSString};
use objc2_media_player::*;
use serde_json::{Value, json};

use super::player;
use crate::glue::on_ui_after;

/// Between two looks, while the person is away: nobody says when it changes.
const LOOK: i64 = 500;
/// What an order changes is seen a moment later.
const SOON: i64 = 80;
const SECOND: f64 = 1_000_000.0;
/// Larger than it is ever drawn.
const ART: f64 = 256.0;

#[derive(Default)]
struct Seen {
    looks: u32,
    told: Option<Value>,
    /// The picture of what plays, and what the card gets of it.
    art: Option<(Retained<AnyObject>, String)>,
}

thread_local!(static SEEN: RefCell<Seen> = RefCell::default());

/// Tells the card what plays, for as long as the person is away from it. It is told all of it anew.
pub fn follow(away: bool) {
    let looks = SEEN.with_borrow_mut(|s| {
        s.looks += 1;
        s.told = None;
        s.looks
    });
    if away { look(looks) }
}

fn look(looks: u32) {
    if SEEN.with_borrow(|s| s.looks != looks) { return }
    tell();
    on_ui_after(LOOK, move || look(looks));
}

fn tell() {
    let now = read();
    if SEEN.with_borrow(|s| s.told.as_ref() == Some(&now)) { return }
    if player::send(json!({ "now": now })) { SEEN.with_borrow_mut(|s| s.told = Some(now)) }
}

type Info = NSDictionary<NSString, AnyObject>;

fn info() -> Option<Retained<Info>> {
    // SAFETY: only read, on the thread where Chromium writes it.
    unsafe { MPNowPlayingInfoCenter::defaultCenter().nowPlayingInfo() }
}

fn number(info: &Info, key: &NSString) -> f64 {
    info.objectForKey(key).and_then(|v| v.downcast::<NSNumber>().ok()).map_or(0.0, |n| n.as_f64())
}

fn read() -> Value {
    let Some(info) = info() else { return Value::Null };
    let text = |key: &NSString| info.objectForKey(key).and_then(|v| v.downcast::<NSString>().ok()).map(|s| s.to_string()).unwrap_or_default();
    // SAFETY: names that the system has, and questions about its state.
    let (title, artist, length, state, previous, next) = unsafe {
        let (center, orders) = (MPNowPlayingInfoCenter::defaultCenter(), MPRemoteCommandCenter::sharedCommandCenter());
        (text(MPMediaItemPropertyTitle), text(MPMediaItemPropertyArtist), number(&info, MPMediaItemPropertyPlaybackDuration), center.playbackState(),
            orders.previousTrackCommand().isEnabled(), orders.nextTrackCommand().isEnabled())
    };
    if state != MPNowPlayingPlaybackState::Playing && state != MPNowPlayingPlaybackState::Paused { return Value::Null }
    json!({ "playing": state == MPNowPlayingPlaybackState::Playing, "title": title, "artist": artist, "art": art(&info), "length": (length * SECOND) as i64,
        "previous": previous, "next": next })
}

fn art(info: &Info) -> String {
    // SAFETY: a name that the system has.
    let Some(art) = info.objectForKey(unsafe { MPMediaItemPropertyArtwork }) else { return String::new() };
    if let Some(made) = SEEN.with_borrow(|s| s.art.as_ref().filter(|(of, _)| Retained::as_ptr(of) == Retained::as_ptr(&art)).map(|(_, made)| made.clone())) { return made }
    let made = art.downcast_ref::<MPMediaItemArtwork>().and_then(|art| {
        // SAFETY: it gives a picture near this size; the rest turns that into a file, in memory.
        unsafe {
            let picture = art.imageWithSize(NSSize::new(ART, ART))?;
            let made = NSBitmapImageRep::imageRepWithData(&*picture.TIFFRepresentation()?)?;
            made.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
        }
    }).map(|file| CefString::from(&base64_encode(Some(&file.to_vec()))).to_string()).unwrap_or_default();
    SEEN.with_borrow_mut(|s| s.art = Some((art, made.clone())));
    made
}

/// Where it is now, in seconds: the system is told only at each change.
fn place(info: &Info) -> f64 {
    // SAFETY: names that the system has.
    let (at, rate, since) = unsafe {
        (number(info, MPNowPlayingInfoPropertyElapsedPlaybackTime), number(info, MPNowPlayingInfoPropertyPlaybackRate), info.objectForKey(MPNowPlayingInfoPropertyCurrentPlaybackDate))
    };
    let passed = since.and_then(|d| d.downcast::<NSDate>().ok()).map_or(0.0, |d| -d.timeIntervalSinceNow());
    at + rate * passed
}

/// What the card asks for.
pub fn order(said: &Value) {
    let at = said["at"].as_f64().unwrap_or(0.0) / SECOND;
    let Some(info) = info() else { return };
    // SAFETY: each is one of the system's own.
    unsafe {
        let orders = MPRemoteCommandCenter::sharedCommandCenter();
        match said["what"].as_str().unwrap_or_default() {
            "toggle" => give(&orders.togglePlayPauseCommand()),
            "pause" => give(&orders.pauseCommand()),
            "previous" => give(&orders.previousTrackCommand()),
            "next" => give(&orders.nextTrackCommand()),
            "to" => seek(&orders.changePlaybackPositionCommand(), at),
            "by" => seek(&orders.changePlaybackPositionCommand(), (place(&info) + at).max(0.0)),
            _ => {}
        }
    }
    on_ui_after(SOON, || {
        tell();
        if let Some(info) = self::info() { player::send(json!({ "at": (place(&info) * SECOND) as i64 })); }
    });
}

fn give(order: &MPRemoteCommand) {
    if order.respondsToSelector(sel!(newCommandEvent)) {
        // SAFETY: it is there, and makes an event.
        hand(order, unsafe { msg_send![order, newCommandEvent] });
    }
}

fn seek(order: &MPChangePlaybackPositionCommand, to: f64) {
    if order.respondsToSelector(sel!(newCommandEventWithPositionTime:)) {
        // SAFETY: it is there, and takes the time in seconds.
        hand(order, unsafe { msg_send![order, newCommandEventWithPositionTime: to] });
    }
}

/// As the system does when a key of the keyboard or its own controls ask. It has no name for this in its papers, so it
/// may be gone in a later one: then the card's buttons do nothing, and nothing worse.
fn hand(order: &MPRemoteCommand, event: Option<Retained<AnyObject>>) {
    let Some(event) = event.filter(|_| order.respondsToSelector(sel!(invokeCommandWithEvent:completion:))) else { return };
    let done = RcBlock::new(|_: *mut AnyObject| {});
    // SAFETY: it is there, and takes these two.
    unsafe { msg_send![order, invokeCommandWithEvent: &*event, completion: &*done] }
}
