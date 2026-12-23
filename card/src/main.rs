//! What lector plays, shown while the person is elsewhere: a card in the corner of the screen, and an icon in the top
//! bar. lector starts it and speaks with it through its input and output, a line of JSON each way:
//!
//! - to the card: `{"away": true, "on": true}`, whether the person is away from what plays and wants a card, and
//!   `"small": true` for only a small square; `{"frame": "…"}`, a picture of the video (JPEG, base64), or `null` when there
//!   is none; `{"art": true, "level": 0.7, "hushed": false}`, whether the page gave a picture, and how loud it is;
//! - from it: `{"do": "home"}` to the page, `"stop"`, `"quit"`, and `{"do": "watch", "width": 200}` for pictures of the
//!   video that wide, none for 0; `"small"` for the square, or the card again; `"look"` for what the page gives; `"tune"`
//!   with a level, to make it as loud.
//!
//! The title, the time and the buttons are Chromium's own media controls (`player.rs`). On a Mac there is no icon: the system
//! has one of its own in the menu bar for what plays.

mod draw;
mod media;
#[cfg_attr(target_os = "macos", path = "mac/player.rs")]
mod player;
#[cfg_attr(target_os = "macos", path = "mac/screen.rs")]
mod screen;
mod text;
#[cfg(not(target_os = "macos"))]
mod tray;

use std::io::{BufRead, Write};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
#[cfg(not(target_os = "macos"))]
use ksni::blocking::Handle;
use serde_json::{Value, json};
use tiny_skia::{IntSize, Pixmap};

use draw::{Look, Painter, Part, Places};
use media::{Do, Now, SECOND};
use screen::Screen;

const GAP: f32 = 16.0;
/// Between two windows there is a moment with neither.
const SETTLE: Duration = Duration::from_millis(250);
const COME: f32 = 0.2;
/// How long the bar stays the volume's.
const TUNES: Duration = Duration::from_millis(1500);
const TICK: Duration = Duration::from_millis(50);

#[derive(Clone, Copy)]
pub enum Act {
    Home,
    Play,
    Next,
    Previous,
    #[cfg(not(target_os = "macos"))]
    Quit,
}

pub enum Mouse {
    /// Over this point of the window, or gone.
    At(Option<(f32, f32)>),
    Down,
    Up,
    /// The wheel, up or down.
    Wheel(bool),
}

pub enum Event {
    /// A line from lector, which has ended if there is none.
    Said(Option<Value>),
    Now(Option<Now>),
    At(i64),
    Mouse(Mouse),
    #[cfg(not(target_os = "macos"))]
    Act(Act),
    /// The screen has changed.
    #[cfg(not(target_os = "macos"))]
    Draw,
}

struct Card {
    tell: Sender<Event>,
    player: Sender<Do>,
    screen: Option<Screen>,
    /// Made when the card is first seen: it reads the computer's fonts.
    painter: Option<Painter>,
    #[cfg(not(target_os = "macos"))]
    icon: Option<Handle<tray::Icon>>,
    now: Option<Now>,
    on: bool,
    away: bool,
    /// When what lector said last is old enough to be believed.
    settles: Option<Instant>,
    /// Since when the card is seen, and since when it goes.
    seen: Option<Instant>,
    goes: Option<Instant>,
    at: i64,
    read_at: Instant,
    cover: Option<(String, Pixmap)>,
    /// Whether the cover is of what plays. If not, lector's icon stands there.
    covered: bool,
    icon_drawn: Option<Pixmap>,
    frame: Option<Pixmap>,
    large: bool,
    /// Only a small square with the picture.
    small: bool,
    watched: u32,
    mouse: Option<(f32, f32)>,
    /// Where the bar was taken to.
    dragged: Option<f32>,
    /// How loud the page is, if it can be told, and whether it was silenced here.
    level: Option<f32>,
    hushed: bool,
    /// When the volume was last touched: for a moment more, the bar is for it. And whether it is held by the mouse.
    tuned: Option<Instant>,
    held: bool,
}

fn say(what: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{what}").and_then(|()| out.flush());
}

/// A picture from a page is a stranger's: read by a decoder without unsafe tricks, and never larger than makes sense.
fn picture(bytes: &[u8]) -> Option<Pixmap> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(4096), Some(4096), Some(80 << 20));
    reader.limits(limits);
    let mut image = reader.decode().ok()?.into_rgba8();
    for p in image.pixels_mut() {
        let alpha = u16::from(p[3]);
        for c in 0..3 { p[c] = (u16::from(p[c]) * alpha / 255) as u8 }
    }
    let size = IntSize::from_wh(image.width(), image.height())?;
    Pixmap::from_vec(image.into_raw(), size)
}

impl Card {
    fn places(&self) -> Places {
        draw::places(self.frame.as_ref().map(|f| f.height() as f32 / f.width() as f32), self.large, self.small)
    }

    fn over(&self) -> Option<Part> {
        self.mouse.and_then(|(x, y)| self.places().at(x, y))
    }

    fn tunes(&self) -> bool {
        self.level.is_some() && (self.held || self.over() == Some(Part::Volume) || self.tuned.is_some_and(|at| at.elapsed() < TUNES))
    }

    /// Makes what plays as loud as this; nothing is silence.
    fn tune(&mut self, level: f32) {
        let hushed = level < 0.01;
        self.tuned = Some(Instant::now());
        if self.level == Some(level) && self.hushed == hushed { return }
        (self.level, self.hushed) = (Some(level), hushed);
        self.say_level();
    }

    fn say_level(&self) {
        say(json!({ "do": "tune", "level": self.level, "hushed": self.hushed }));
    }

    fn position(&self) -> i64 {
        let passed = if self.now.as_ref().is_some_and(|n| n.playing) { self.read_at.elapsed().as_micros() as i64 } else { 0 };
        self.at + passed
    }

    /// Whether the card should be seen now.
    fn settle(&mut self) {
        self.settles = None;
        // What was paused in its page stays there; what is paused in the card stays in the card.
        let wanted = self.on && self.away && self.now.as_ref().is_some_and(|n| n.playing || self.seen.is_some());
        if wanted && (self.seen.is_none() || self.goes.is_some()) {
            if self.screen.is_none() { return }
            self.painter.get_or_insert_with(Painter::new);
            (self.seen, self.goes, self.mouse) = (Some(Instant::now()), None, None);
            if let Some(screen) = &self.screen { screen.raise() }
            let _ = self.player.send(Do::Where);
            say(json!({ "do": "look" }));
            self.watch();
        } else if !wanted && self.seen.is_some() && self.goes.is_none() {
            self.goes = Some(Instant::now());
            self.watch();
        }
    }

    /// Asks lector for as large a video as is shown.
    fn watch(&mut self) {
        let scale = self.screen.as_ref().map_or(1.0, |s| s.scale);
        let width = if self.seen.is_none() || self.goes.is_some() { 0.0 } else if self.large && !self.small { draw::WIDTH } else { self.places().art_width().max(100.0) };
        let width = (width * scale) as u32;
        if width != self.watched {
            self.watched = width;
            say(json!({ "do": "watch", "width": width }));
        }
    }

    fn said(&mut self, said: &Value) {
        if let Some(away) = said["away"].as_bool() {
            (self.away, self.on) = (away, said["on"] != false);
            self.settles = Some(Instant::now() + SETTLE);
            self.small = said["small"] == true;
            self.watch();
        }
        if let Some(art) = said["art"].as_bool() {
            self.covered = art;
            if !self.held { (self.level, self.hushed) = (said["level"].as_f64().map(|l| l as f32), said["hushed"] == true) }
        }
        if let Some(frame) = said.get("frame") {
            self.frame = frame.as_str().and_then(|f| STANDARD.decode(f).ok()).and_then(|f| picture(&f));
        }
    }

    fn changed(&mut self, now: Option<Now>) {
        if now == self.now { return }
        if self.now.as_ref().map(|n| &n.track) != now.as_ref().map(|n| &n.track) { self.at = 0 }
        if self.seen.is_some() && self.now.as_ref().map(|n| &n.title) != now.as_ref().map(|n| &n.title) { say(json!({ "do": "look" })) }
        let art = now.as_ref().map(|n| n.art.clone()).unwrap_or_default();
        if self.cover.as_ref().is_none_or(|(of, _)| *of != art) {
            self.cover = player::cover(&art).and_then(|b| picture(&b)).map(|p| (art, p));
            if self.seen.is_some() { say(json!({ "do": "look" })) }
        }
        #[cfg(not(target_os = "macos"))]
        match (&now, &self.icon) {
            (now, Some(icon)) => { icon.update(|i| i.change(now)); }
            (Some(now), None) => self.icon = tray::Icon::show(now, &self.tell),
            (None, None) => {}
        }
        self.now = now;
        let _ = self.player.send(Do::Where);
        self.settles = self.settles.or(Some(Instant::now() + SETTLE));
    }

    fn act(&mut self, act: Act) {
        let has = |f: fn(&Now) -> bool| self.now.as_ref().is_some_and(f);
        let order = match act {
            Act::Home => return say(json!({ "do": "home" })),
            #[cfg(not(target_os = "macos"))]
            Act::Quit => return say(json!({ "do": "quit" })),
            Act::Play => Do::PlayPause,
            // Where a site has no other song, ten seconds.
            Act::Next => if has(|n| n.next) { Do::Next } else { Do::Seek(10 * SECOND) },
            Act::Previous => if has(|n| n.previous) { Do::Previous } else { Do::Seek(-10 * SECOND) },
        };
        let _ = self.player.send(order);
        let _ = self.player.send(Do::Where);
    }

    fn mouse(&mut self, mouse: Mouse) {
        match mouse {
            Mouse::At(at) => {
                let scale = self.screen.as_ref().map_or(1.0, |s| s.scale);
                // The bar, once taken, follows the mouse out of the card too.
                if at.is_none() && (self.held || self.dragged.is_some()) { return }
                // From the speaker to the bar there is a way to go.
                if self.tunes() && matches!(self.over(), Some(Part::Volume | Part::Bar)) { self.tuned = Some(Instant::now()) }
                self.mouse = at.map(|(x, y)| (x / scale - draw::SHADOW, y / scale - draw::SHADOW));
                if let (Some(_), Some((x, _))) = (self.dragged, self.mouse) { self.dragged = Some(self.places().along(x)) }
                if let (true, Some((x, _))) = (self.held, self.mouse) { self.tune(self.places().along(x)) }
            }
            Mouse::Wheel(up) => if let Some(level) = self.level {
                let level = if self.hushed { 0.0 } else { level };
                self.tune(((level * 20.0).round() + if up { 1.0 } else { -1.0 }).clamp(0.0, 20.0) / 20.0);
            },
            Mouse::Down => {
                if let (Some(Part::Bar), Some((x, _)), true) = (self.over(), self.mouse, self.tunes()) {
                    self.held = true;
                    return self.tune(self.places().along(x));
                }
                if let (Some(Part::Bar), Some((x, _))) = (self.over(), self.mouse) && self.now.as_ref().is_some_and(|n| n.length.is_some()) {
                    self.dragged = Some(self.places().along(x));
                    return;
                }
                match self.over() {
                    Some(Part::Art | Part::Home) => self.act(Act::Home),
                    Some(Part::Play) => self.act(Act::Play),
                    Some(Part::Previous) => self.act(Act::Previous),
                    Some(Part::Next) => self.act(Act::Next),
                    Some(Part::Volume) if self.level.is_some() => {
                        self.hushed = !self.hushed;
                        // Silenced by turning it down to nothing, it comes back at half.
                        if !self.hushed { self.level = self.level.map(|l| if l < 0.01 { 0.5 } else { l }) }
                        self.say_level();
                    }
                    Some(Part::Small) => say(json!({ "do": "small" })),
                    Some(Part::Size) if self.frame.is_some() => {
                        self.large = !self.large;
                        self.watch();
                    }
                    Some(Part::Close) => {
                        let _ = self.player.send(Do::Pause);
                        say(json!({ "do": "stop" }));
                        self.away = false;
                        self.settle();
                    }
                    _ => {}
                }
            }
            Mouse::Up => {
                self.held = false;
                if let (Some(to), Some(now)) = (self.dragged.take(), &self.now) && let Some(all) = now.length {
                    let to = (all as f64 * f64::from(to)) as i64;
                    (self.at, self.read_at) = (to, Instant::now());
                    let _ = self.player.send(Do::To(now.track.clone(), to));
                    let _ = self.player.send(Do::Where);
                }
            }
        }
    }

    fn draw(&mut self) {
        let Some(seen) = self.seen else { return };
        let there = match self.goes {
            Some(since) => 1.0 - since.elapsed().as_secs_f32() / COME,
            None => (seen.elapsed().as_secs_f32() / COME).min(1.0),
        };
        if there <= 0.0 {
            (self.seen, self.goes, self.frame) = (None, None, None);
            if let Some(screen) = &self.screen { screen.hide() }
            return;
        }
        let (places, over, at) = (self.places(), self.over(), self.position());
        let Some(now) = &self.now else { return };
        let at = self.dragged.zip(now.length).map_or(at, |(to, all)| (all as f64 * f64::from(to)) as i64);
        let at = now.length.map_or(at, |all| at.clamp(0, all));
        let art = self.frame.as_ref().or(self.cover.as_ref().filter(|_| self.covered).map(|(_, p)| p)).or(self.icon_drawn.as_ref());
        let look = Look { now, at, art, video: self.frame.is_some(), level: self.level.map(|l| if self.hushed { 0.0 } else { l }), tunes: self.tunes(), inside: self.mouse.is_some(), over, since: seen.elapsed().as_secs_f32(), there };
        let (Some(painter), Some(screen)) = (&mut self.painter, &mut self.screen) else { return };
        if let Some(picture) = painter.draw(&look, &places, screen.scale) && let Err(e) = screen.draw(&picture, draw::SHADOW, GAP) {
            // XWayland ended, as it may when nothing uses it: the next card finds it again.
            eprintln!("lector-card: {e}");
            (self.seen, self.goes) = (None, None);
            self.screen = Screen::new(self.tell.clone()).ok();
        }
    }

    /// How long nothing needs to be drawn, if nothing happens.
    fn rest(&self) -> Duration {
        let settles = self.settles.map(|at| at.saturating_duration_since(Instant::now()));
        let draws = self.seen.map(|seen| {
            if self.goes.is_some() || seen.elapsed().as_secs_f32() < COME { Duration::from_millis(16) } else if self.now.as_ref().is_some_and(|n| n.playing) { TICK } else { Duration::from_millis(500) }
        });
        settles.into_iter().chain(draws).min().unwrap_or(Duration::from_secs(3600))
    }
}

fn main() {
    screen::run(run);
}

fn run() {
    let Some(name) = std::env::args().nth(1) else { return eprintln!("lector-card is started by lector, with the name of its media controls") };
    let (tell, events) = channel();
    let said = tell.clone();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let Ok(value) = serde_json::from_str(&line) else { continue };
            #[cfg(target_os = "macos")]
            if let Some(event) = player::heard(&value) {
                let _ = said.send(event);
                continue;
            }
            if said.send(Event::Said(Some(value))).is_err() { return }
        }
        let _ = said.send(Event::Said(None));
    });
    let player = player::follow(name, tell.clone());
    let screen = Screen::new(tell.clone()).inspect_err(|e| eprintln!("lector-card: no card: {e}")).ok();
    let mut card = Card {
        tell, player, screen, painter: None, #[cfg(not(target_os = "macos"))] icon: None, now: None, on: false, away: false, settles: None, seen: None, goes: None, at: 0, read_at: Instant::now(),
        cover: None, covered: false, icon_drawn: picture(include_bytes!("../../data/icon/lector-128.png")), frame: None, large: false, small: false, watched: 0, mouse: None, dragged: None,
        level: None, hushed: false, tuned: None, held: false,
    };
    let (mut drawn, mut asked) = (Instant::now(), Instant::now());
    loop {
        let mut next = events.recv_timeout(card.rest());
        // All that has come is taken before it is drawn once.
        loop {
            match next {
                Ok(Event::Said(None)) => return,
                Ok(Event::Said(Some(said))) => card.said(&said),
                Ok(Event::Now(now)) => card.changed(now),
                Ok(Event::At(at)) => (card.at, card.read_at) = (at, Instant::now()),
                Ok(Event::Mouse(mouse)) => card.mouse(mouse),
                #[cfg(not(target_os = "macos"))]
                Ok(Event::Act(act)) => card.act(act),
                #[cfg(not(target_os = "macos"))]
                Ok(Event::Draw) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            next = events.try_recv().map_err(|_| RecvTimeoutError::Timeout);
        }
        if card.settles.is_some_and(|at| at <= Instant::now()) { card.settle() }
        if card.seen.is_some() {
            if asked.elapsed() > Duration::from_secs(1) {
                asked = Instant::now();
                let _ = card.player.send(Do::Where);
            }
            // A shaking mouse does not make it draw more often than is seen.
            if drawn.elapsed() < Duration::from_millis(12) { thread::sleep(Duration::from_millis(12) - drawn.elapsed()) }
            card.draw();
            drawn = Instant::now();
        }
    }
}
