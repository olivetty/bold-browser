//! The card itself: where its parts are, and how they look.

use tiny_skia::*;

use crate::media::{Now, SECOND};
use crate::text::{EDGE, Text};

pub const WIDTH: f32 = 350.0;
pub const SHADOW: f32 = 22.0;
const PAD: f32 = 16.0;
const INSIDE: f32 = WIDTH - 2.0 * PAD;
const ART: f32 = 50.0;
/// A tall video keeps its shape in a frame no taller than this.
const TALLEST: f32 = 300.0;
const ROUND: f32 = 22.0;
/// The small square.
pub const SIDE: f32 = 88.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Art,
    Close,
    Bar,
    /// To the small square, and with a click on it back to the card.
    Small,
    Size,
    Previous,
    Play,
    Next,
    Volume,
    Home,
}

/// x, y, width, height, in the card.
type Place = (f32, f32, f32, f32);

pub struct Places {
    pub width: f32,
    pub height: f32,
    art: Place,
    /// The title and the artist.
    words: Place,
    parts: [(Part, Place); 10],
}

/// `shape` is the height of the video for a width of one, if there is a video.
pub fn places(shape: Option<f32>, large: bool, small: bool) -> Places {
    if small {
        let all = (0.0, 0.0, SIDE, SIDE);
        return Places { width: SIDE, height: SIDE, art: all, words: all, parts: [(Part::Small, all); 10] };
    }
    let above = match shape {
        Some(shape) if large => (INSIDE * shape).min(TALLEST).round(),
        _ => 0.0,
    };
    let top = if above > 0.0 { PAD + above + 8.0 } else { 14.0 };
    let art = match shape {
        _ if above > 0.0 => (PAD, PAD, INSIDE, above),
        Some(shape) => (PAD, top, (ART / shape).min(ART * 2.0).round(), ART),
        None => (PAD, top, ART, ART),
    };
    let row = if above > 0.0 { 40.0 } else { ART };
    let left = if above > 0.0 { PAD } else { art.0 + art.2 + 12.0 };
    let bar = top + row + 6.0;
    let keys = bar + 34.0;
    // The large three in the middle, the small ones at the sides.
    let key = |x: f32, size: f32| (WIDTH / 2.0 + x - size / 2.0, keys + 23.0 - size / 2.0, size, size);
    let parts = [
        (Part::Close, (WIDTH - PAD - 28.0, top, 28.0, 28.0)), (Part::Art, art), (Part::Bar, (PAD, bar, INSIDE, 14.0)),
        (Part::Small, key(-142.0, 34.0)), (Part::Size, key(-102.0, 34.0)), (Part::Previous, key(-54.0, 40.0)), (Part::Play, key(0.0, 46.0)), (Part::Next, key(54.0, 40.0)),
        (Part::Volume, key(102.0, 34.0)), (Part::Home, key(142.0, 34.0)),
    ];
    Places { width: WIDTH, height: keys + 50.0, art, words: (left, top, WIDTH - PAD - 34.0 - left, row), parts }
}

impl Places {
    pub fn at(&self, x: f32, y: f32) -> Option<Part> {
        self.parts.iter().find(|(_, (px, py, w, h))| x >= *px && y >= *py && x < px + w && y < py + h).map(|(part, _)| *part)
    }

    /// How far along the bar this is, from 0 to 1.
    pub fn along(&self, x: f32) -> f32 {
        ((x - PAD) / INSIDE).clamp(0.0, 1.0)
    }

    /// How wide the video is drawn. In the small square its sides are cut off.
    pub fn art_width(&self) -> f32 {
        if self.is_small() { SIDE * 16.0 / 9.0 } else { self.art.2 }
    }

    fn is_small(&self) -> bool {
        self.width == SIDE
    }
}

/// All that the card shows.
pub struct Look<'a> {
    pub now: &'a Now,
    pub at: i64,
    pub art: Option<&'a Pixmap>,
    pub video: bool,
    /// How loud it is, from 0 to 1, if that can be changed; and whether the bar shows this now, in place of the time.
    pub level: Option<f32>,
    pub tunes: bool,
    /// Where the mouse is, if it is over the card, and the part under it.
    pub inside: bool,
    pub over: Option<Part>,
    /// Seconds since the card came, for what moves.
    pub since: f32,
    /// From 0, not there, to 1.
    pub there: f32,
}

fn white(light: f32) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    paint.set_color(Color::from_rgba(1.0, 1.0, 1.0, light).unwrap_or(Color::WHITE));
    paint
}

fn round(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    // How far a curve's handles go to make a quarter of a circle.
    let k = r * 0.5523;
    let (r_, b) = (x + w, y + h);
    let mut path = PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(r_ - r, y);
    path.cubic_to(r_ - r + k, y, r_, y + r - k, r_, y + r);
    path.line_to(r_, b - r);
    path.cubic_to(r_, b - r + k, r_ - r + k, b, r_ - r, b);
    path.line_to(x + r, b);
    path.cubic_to(x + r - k, b, x, b - r + k, x, b - r);
    path.line_to(x, y + r);
    path.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    path.close();
    path.finish()
}

fn lines(points: &[&[(f32, f32)]], close: bool) -> Option<Path> {
    let mut path = PathBuilder::new();
    for line in points {
        for (i, (x, y)) in line.iter().enumerate() {
            if i == 0 { path.move_to(*x, *y) } else { path.line_to(*x, *y) }
        }
        if close { path.close() }
    }
    path.finish()
}

fn time(microseconds: i64) -> String {
    let all = (microseconds as f64 / SECOND as f64).round().max(0.0) as i64;
    let (h, m, s) = (all / 3600, all / 60 % 60, all % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub struct Painter {
    pub text: Text,
    /// The card with nothing on it, and its shadow: they change only with its size.
    empty: Option<Pixmap>,
}

impl Painter {
    pub fn new() -> Painter {
        Painter { text: Text::new(), empty: None }
    }

    pub fn draw(&mut self, look: &Look, places: &Places, scale: f32) -> Option<Pixmap> {
        let size = |v: f32| ((v + 2.0 * SHADOW) * scale).round() as u32;
        let (w, h) = (size(places.width), size(places.height));
        if self.empty.as_ref().is_none_or(|e| (e.width(), e.height()) != (w, h)) {
            self.empty = Some(empty(w, h, places, scale)?);
        }
        let mut on = self.empty.clone()?;
        let ours = Transform::from_translate(SHADOW, SHADOW).post_scale(scale, scale);
        self.picture(&mut on, look, places, ours);
        if places.is_small() {
            square(&mut on, look, ours);
        } else {
            self.words(&mut on, look, places, scale);
            self.time(&mut on, look, places, ours, scale);
            corner(&mut on, look, places, ours);
            for (part, place) in &places.parts { key(&mut on, look, *part, *place, ours) }
        }
        if look.there < 1.0 {
            // It rises as it comes.
            let mut paler = Pixmap::new(w, h)?;
            let paint = PixmapPaint { opacity: look.there.clamp(0.0, 1.0), ..Default::default() };
            paler.draw_pixmap(0, 0, on.as_ref(), &paint, Transform::from_translate(0.0, (1.0 - look.there) * 14.0 * scale), None);
            return Some(paler);
        }
        Some(on)
    }

    fn picture(&self, on: &mut Pixmap, look: &Look, places: &Places, ours: Transform) {
        let (x, y, w, h) = places.art;
        let Some(frame) = round(x, y, w, h, if places.is_small() { ROUND } else { 9.0 }) else { return };
        let mut behind = white(0.1);
        if look.video { behind.set_color(Color::BLACK) }
        on.fill_path(&frame, &behind, FillRule::Winding, ours, None);
        let Some(art) = look.art else { return };
        // A cover fills its square; a video is seen whole, but in the small square.
        let (across, down) = (w / art.width() as f32, h / art.height() as f32);
        let by = if look.video && !places.is_small() { across.min(down) } else { across.max(down) };
        let (aw, ah) = (art.width() as f32 * by, art.height() as f32 * by);
        let place = Transform::from_scale(by, by).post_translate(x + (w - aw) / 2.0, y + (h - ah) / 2.0);
        let paint = Paint { shader: Pattern::new(art.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, place), anti_alias: true, ..Default::default() };
        // The part of the frame that the picture covers.
        let (px, py) = (x.max(x + (w - aw) / 2.0), y.max(y + (h - ah) / 2.0));
        let whole = aw.min(w) > w - 2.0 && ah.min(h) > h - 2.0;
        let shape = if whole { Some(frame) } else { Rect::from_xywh(px, py, aw.min(w), ah.min(h)).map(PathBuilder::from_rect) };
        if let Some(shape) = shape { on.fill_path(&shape, &paint, FillRule::Winding, ours, None) }
    }

    /// A line too long for its place goes round slowly.
    fn words(&mut self, on: &mut Pixmap, look: &Look, places: &Places, scale: f32) {
        let (x, y, w, h) = places.words;
        let artist = look.now.artist.as_str();
        let top = y + (h - if artist.is_empty() { 20.0 } else { 39.0 }) / 2.0;
        for (text, size, bold, light, down) in [(look.now.title.as_str(), 15.0, true, 255, 0.0), (artist, 13.0, false, 160, 21.0)] {
            if text.is_empty() { continue }
            let line = self.text.line(text, size * scale, bold, light);
            let (long, gap) = (line.width() as f32, 40.0 * scale);
            let (left, at, wide) = ((SHADOW + x) * scale, ((SHADOW + top + down) * scale - EDGE).round(), w * scale);
            let gone = if long <= wide { 0.0 } else {
                let (still, speed) = (3.0, 28.0 * scale);
                ((look.since % (still + (long + gap) / speed)) - still).max(0.0) * speed
            };
            for start in [left - gone, left - gone + long + gap] {
                let (from, to) = (start.max(left), (start + long).min(left + wide));
                if to <= from { continue }
                let shader = Pattern::new(line.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, Transform::from_translate(start.round(), at));
                if let Some(place) = Rect::from_xywh(from, at, to - from, line.height() as f32) {
                    on.fill_rect(place, &Paint { shader, ..Default::default() }, Transform::identity(), None);
                }
                if long <= wide { break }
            }
        }
    }

    fn time(&mut self, on: &mut Pixmap, look: &Look, places: &Places, ours: Transform, scale: f32) {
        let (x, y, w, h) = places.parts[2].1;
        let thick = if look.over == Some(Part::Bar) { 7.0 } else { 5.0 };
        let middle = y + (h - thick) / 2.0;
        let level = look.level.filter(|_| look.tunes);
        let done = level.or(look.now.length.map(|all| (look.at as f32 / all as f32).clamp(0.0, 1.0))).unwrap_or(1.0);
        if let Some(all) = round(x, middle, w, thick, 4.0) { on.fill_path(&all, &white(0.2), FillRule::Winding, ours, None) }
        if let Some(part) = round(x, middle, (w * done).max(thick), thick, 4.0) { on.fill_path(&part, &white(0.85), FillRule::Winding, ours, None) }
        let left = look.now.length.map(|all| format!("−{}", time(all - look.at)));
        let passed = if left.is_some() { time(look.at) } else { "Live".into() };
        let (passed, left) = match level {
            Some(level) => (if level > 0.0 { "Volume" } else { "Muted" }.into(), Some(format!("{:.0}%", level * 100.0))),
            None => (passed, left),
        };
        for (text, right) in [(Some(passed), false), (left, true)] {
            let Some(text) = text else { continue };
            let line = self.text.line(&text, 12.0 * scale, false, 155);
            let start = (SHADOW + x) * scale + if right { w * scale - line.width() as f32 + EDGE } else { -EDGE };
            on.draw_pixmap(start.round() as i32, ((SHADOW + y + h + 1.0) * scale) as i32, line.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
    }
}

/// The card's own shape, on its shadow.
fn empty(w: u32, h: u32, places: &Places, scale: f32) -> Option<Pixmap> {
    let ours = Transform::from_translate(SHADOW, SHADOW).post_scale(scale, scale);
    let (width, height) = (places.width, places.height);
    let mut made = Pixmap::new(w, h)?;
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    // Rings, each a little larger and paler, are soft enough for a shadow and need no blur. A Mac makes its own.
    let rings = if cfg!(target_os = "macos") { 0 } else { 18 };
    for ring in 0..rings {
        let out = SHADOW - 4.0 - ring as f32;
        paint.set_color(Color::from_rgba(0.0, 0.0, 0.0, 0.004 + 0.0022 * ring as f32)?);
        made.fill_path(&round(-out, 4.0 - out, width + 2.0 * out, height + 2.0 * out, ROUND + out)?, &paint, FillRule::Winding, ours, None);
    }
    let card = round(0.0, 0.0, width, height, ROUND)?;
    // Over its shadow, with no line around it: that looked like a white edge on a dark desktop.
    paint.set_color(Color::from_rgba8(68, 68, 72, 255));
    made.fill_path(&card, &paint, FillRule::Winding, ours, None);
    Some(made)
}

/// Over the picture in the small square: how loud it is while that changes, and under the mouse the way back to the card.
fn square(on: &mut Pixmap, look: &Look, ours: Transform) {
    let level = look.level.filter(|_| look.tunes);
    if !look.inside && level.is_none() { return }
    let mut dark = Paint { anti_alias: true, ..Default::default() };
    dark.set_color(Color::from_rgba8(0, 0, 0, 110));
    if let Some(all) = round(0.0, 0.0, SIDE, SIDE, ROUND) { on.fill_path(&all, &dark, FillRule::Winding, ours, None) }
    key(on, look, Part::Home, (SIDE / 2.0 - 17.0, SIDE / 2.0 - 17.0, 34.0, 34.0), ours);
    let Some(level) = level else { return };
    let (x, y, w) = (14.0, SIDE - 17.0, SIDE - 28.0);
    for (part, light) in [(1.0, 0.3), (level, 0.95)] {
        if let Some(bar) = round(x, y, (w * part).max(4.0), 4.0, 2.0) { on.fill_path(&bar, &white(light), FillRule::Winding, ours, None) }
    }
}

/// Three bars that move with the music, and under the mouse the cross.
fn corner(on: &mut Pixmap, look: &Look, places: &Places, ours: Transform) {
    let (x, y, w, h) = places.parts[0].1;
    if look.inside {
        if let Some(back) = round(x, y, w, h, w) { on.fill_path(&back, &white(if look.over == Some(Part::Close) { 0.26 } else { 0.14 }), FillRule::Winding, ours, None) }
        let (cx, cy, r) = (x + w / 2.0, y + h / 2.0, 4.0);
        if let Some(cross) = lines(&[&[(cx - r, cy - r), (cx + r, cy + r)], &[(cx + r, cy - r), (cx - r, cy + r)]], false) {
            on.stroke_path(&cross, &white(0.95), &Stroke { width: 1.7, line_cap: LineCap::Round, ..Default::default() }, ours, None);
        }
        return;
    }
    for (i, (tall, pace)) in [(10.0, 7.5), (18.0, 5.7), (13.0, 4.6)].into_iter().enumerate() {
        let part = if look.now.playing { 0.675 + 0.325 * (look.since * pace + i as f32).cos() } else { 0.35 };
        let tall: f32 = tall * part;
        if let Some(bar) = round(x + 9.0 + 6.0 * i as f32, y + (h - tall) / 2.0, 3.0, tall, 1.5) { on.fill_path(&bar, &white(0.8), FillRule::Winding, ours, None) }
    }
}

fn key(on: &mut Pixmap, look: &Look, part: Part, (x, y, w, h): Place, ours: Transform) {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    if matches!(part, Part::Art | Part::Close | Part::Bar) { return }
    // Without a video there is nothing to make larger.
    let off = part == Part::Size && !look.video || part == Part::Volume && look.level.is_none();
    if look.over == Some(part) && !off && let Some(back) = round(x, y, w, h, w) {
        on.fill_path(&back, &white(0.14), FillRule::Winding, ours, None);
    }
    let paint = white(if off { 0.28 } else if matches!(part, Part::Small | Part::Size | Part::Volume | Part::Home) { 0.78 } else { 1.0 });
    let thin = Stroke { width: 1.6, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    let arrow = |x: f32, r: f32, way: f32| [(x - way * r * 0.9, cy - r), (x + way * r * 0.9, cy), (x - way * r * 0.9, cy + r)];
    let shape = match part {
        Part::Play if look.now.playing => {
            for x in [cx - 9.0, cx + 2.5] {
                if let Some(bar) = round(x, cy - 11.0, 6.5, 22.0, 1.5) { on.fill_path(&bar, &paint, FillRule::Winding, ours, None) }
            }
            None
        }
        Part::Play => lines(&[&arrow(cx + 1.5, 12.0, 1.0)], true),
        Part::Previous | Part::Next => {
            let way = if part == Part::Next { 1.0 } else { -1.0 };
            // To the next song, with a bar at its end; or on, in this one.
            if if part == Part::Next { look.now.next } else { look.now.previous } {
                if let Some(bar) = round(cx + way * 8.5 - 1.25, cy - 7.5, 2.5, 15.0, 1.0) { on.fill_path(&bar, &paint, FillRule::Winding, ours, None) }
                lines(&[&arrow(cx - way * 0.5, 8.0, way)], true)
            } else {
                lines(&[&arrow(cx - way * 5.5, 7.0, way), &arrow(cx + way * 6.5, 7.0, way)], true)
            }
        }
        Part::Small => {
            // Into the corner.
            if let Some(frame) = round(cx - 8.0, cy - 6.5, 16.0, 13.0, 2.0) { on.stroke_path(&frame, &paint, &thin, ours, None) }
            if let Some(corner) = round(cx, cy, 5.5, 4.0, 0.8) { on.fill_path(&corner, &paint, FillRule::Winding, ours, None) }
            None
        }
        Part::Volume => {
            let level = look.level.unwrap_or(1.0);
            let speaker = [(cx - 8.0, cy - 2.5), (cx - 5.0, cy - 2.5), (cx - 1.0, cy - 6.0), (cx - 1.0, cy + 6.0), (cx - 5.0, cy + 2.5), (cx - 8.0, cy + 2.5)];
            if let Some(speaker) = lines(&[&speaker], true) { on.fill_path(&speaker, &paint, FillRule::Winding, ours, None) }
            if level <= 0.0 {
                let cross = lines(&[&[(cx + 2.5, cy - 2.5), (cx + 7.5, cy + 2.5)], &[(cx + 7.5, cy - 2.5), (cx + 2.5, cy + 2.5)]], false);
                if let Some(cross) = cross { on.stroke_path(&cross, &paint, &thin, ours, None) }
            }
            // Its waves, more of them when it is louder.
            for (x, r, from) in [(1.8, 2.8, 0.0), (4.4, 5.6, 0.5)] {
                if level <= from { continue }
                let mut wave = PathBuilder::new();
                wave.move_to(cx + x, cy - r);
                wave.quad_to(cx + x + r * 0.9, cy, cx + x, cy + r);
                if let Some(wave) = wave.finish() { on.stroke_path(&wave, &paint, &thin, ours, None) }
            }
            None
        }
        Part::Size => {
            if let Some(frame) = round(cx - 8.0, cy - 6.5, 16.0, 11.0, 2.0) { on.stroke_path(&frame, &paint, &thin, ours, None) }
            if let Some(foot) = lines(&[&[(cx - 3.5, cy + 7.5), (cx + 3.5, cy + 7.5)]], false) { on.stroke_path(&foot, &paint, &thin, ours, None) }
            None
        }
        _ => {
            let arrows: [&[(f32, f32)]; 4] = [&[(cx + 1.5, cy - 1.5), (cx + 6.5, cy - 6.5)], &[(cx + 2.0, cy - 6.5), (cx + 6.5, cy - 6.5), (cx + 6.5, cy - 2.0)],
                &[(cx - 1.5, cy + 1.5), (cx - 6.5, cy + 6.5)], &[(cx - 2.0, cy + 6.5), (cx - 6.5, cy + 6.5), (cx - 6.5, cy + 2.0)]];
            if let Some(arrows) = lines(&arrows, false) { on.stroke_path(&arrows, &paint, &thin, ours, None) }
            None
        }
    };
    if let Some(shape) = shape { on.fill_path(&shape, &paint, FillRule::Winding, ours, None) }
}
