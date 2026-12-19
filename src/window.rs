// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --window [URL]`: pages as lector reads them, in a window that lector draws itself. The page is laid out
//! once (text.rs) and drawn into a frame kept in memory; scrolling copies the window onto itself and draws only the
//! strip that comes into view (docs/WINDOW.md says why). Click a link to follow it; BackSpace goes back.
//!
//! Keys: Up, Down, Page Up, Page Down, Space, Home, End; BackSpace or the mouse's back button; F12 shows or hides
//! the bar of measurements; Escape or Q closes the window.
//!
//! For development (tools/dev.sh), `--hold DIR` makes a window and keeps it, and `--window --into DIR` draws into
//! that window, so that each new build takes over the same window at the same page and place. The page and the
//! place are kept in DIR, and the bar shows what the build loop writes to DIR/status.

use std::io::Read;
use std::time::Instant;

use crate::text;
use crate::text::Page;
use crate::x11;
use crate::x11::{Connection, Event};

const BAR_BACK: [u8; 3] = [28, 30, 34];
const BAR_TEXT: [u8; 3] = [222, 221, 214];
const BAR_GOOD: [u8; 3] = [126, 206, 126];
const BAR_WAIT: [u8; 3] = [238, 194, 84];
const BAR_FAILED: [u8; 3] = [128, 26, 26];

fn ms(since: &Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// A line of /proc/self/status, in KB: VmRSS is the memory held now, VmHWM the most ever held. The man page warns
/// that both are approximate.
fn memory_kb(key: &[u8]) -> usize {
    let mut file = match std::fs::File::open("/proc/self/status") {
        Ok(f) => f,
        Err(_) => return 0,
    };
    let mut text = Vec::new();
    if file.read_to_end(&mut text).is_err() {
        return 0;
    }
    let mut i = 0;
    while i + key.len() <= text.len() {
        if &text[i..i + key.len()] == key {
            let mut j = i + key.len();
            while j < text.len() && (text[j] == b' ' || text[j] == b'\t') {
                j += 1;
            }
            let mut n = 0usize;
            while j < text.len() && text[j] >= b'0' && text[j] <= b'9' {
                n = n * 10 + (text[j] - b'0') as usize;
                j += 1;
            }
            return n;
        }
        i += 1;
    }
    0
}

/// How many screen pixels make one CSS pixel: `Xft.dpi` / 96 from the root window's RESOURCE_MANAGER, unless
/// LECTOR_SCALE says otherwise; 1 when neither is set.
fn screen_scale(c: &mut Connection) -> Result<f32, String> {
    if let Ok(v) = std::env::var("LECTOR_SCALE") {
        if let Ok(s) = v.parse::<f32>() {
            if s >= 0.5 && s <= 8.0 {
                return Ok(s);
            }
        }
    }
    let root = c.root;
    let resources = c.get_property(root, 23, 1 << 16)?;
    let key = b"Xft.dpi:";
    let mut i = 0;
    while i + key.len() <= resources.len() {
        if &resources[i..i + key.len()] == key && (i == 0 || resources[i - 1] == b'\n') {
            let mut j = i + key.len();
            while j < resources.len() && (resources[j] == b' ' || resources[j] == b'\t') {
                j += 1;
            }
            let mut dpi = 0usize;
            while j < resources.len() && resources[j] >= b'0' && resources[j] <= b'9' && dpi < 10000 {
                dpi = dpi * 10 + (resources[j] - b'0') as usize;
                j += 1;
            }
            if dpi >= 48 {
                return Ok(dpi as f32 / 96.0);
            }
        }
        i += 1;
    }
    Ok(1.0)
}

/// Writes a file of the development directory whole: to a new name first, then renamed over the old one, so that
/// a reader never sees half of it.
fn save(dir: &str, name: &str, data: &[u8]) {
    let fresh = format!("{}/{}.new", dir, name);
    let path = format!("{}/{}", dir, name);
    if std::fs::write(&fresh, data).is_ok() {
        let _ = std::fs::rename(&fresh, &path);
    }
}

fn number(s: &[u8]) -> i64 {
    let mut n: i64 = 0;
    let mut i = 0;
    let negative = !s.is_empty() && s[0] == b'-';
    if negative {
        i = 1;
    }
    while i < s.len() && s[i] >= b'0' && s[i] <= b'9' && n < 1_000_000_000_000 {
        n = n * 10 + (s[i] - b'0') as i64;
        i += 1;
    }
    if negative { -n } else { n }
}

fn lines(s: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i <= s.len() {
        if i == s.len() || s[i] == b'\n' {
            if i > start || i < s.len() {
                out.push(s[start..i].to_vec());
            }
            start = i + 1;
        }
        i += 1;
    }
    out
}

const WELCOME: &str = "# lector

A reader for AI agents, written in Rattle. This window shows a page exactly as an agent gets it: Markdown, with
nothing else.

Start it with an address: `lector --window https://en.wikipedia.org/wiki/Romania`

- Scroll with the wheel, the arrow keys, Page Up, Page Down, Space, Home and End.
- Click a blue link to follow it; BackSpace goes back.
- F12 shows or hides the bar of measurements.
- Escape or Q closes the window.
";

/// A page left for another: its address, its Markdown and where it was scrolled to.
struct Visit {
    address: Vec<u8>,
    source: Vec<u8>,
    scroll: i32,
}

struct Browser {
    c: Connection,
    window: u32,
    gc: u32,
    net_name: u32,
    utf8: u32,
    width: usize,
    height: usize,
    scale: f32,
    frame: Vec<u8>,
    page: Page,
    address: Vec<u8>,
    scroll: i32,
    history: Vec<Visit>,
    /// Whether the bar of measurements shows, at the bottom.
    bar: bool,
    /// The development directory, when a build loop runs this window.
    dev: Option<String>,
    /// What DIR/status said last: its first line, and the lines after it.
    status: Vec<u8>,
    message: Vec<Vec<u8>>,
    saved: (i32, Vec<u8>),
    // What the event loop measured.
    started_ms: f64,
    fetch_ms: f64,
    layout_ms: f64,
    full_frames: usize,
    full_ms: f64,
    last_full_ms: f64,
    scrolls: usize,
    scroll_ms: f64,
    last_step_ms: f64,
    /// The scroll steps since the last tick: their sum, count and longest, for the bar.
    steps: (f64, usize, f64),
    shown_steps: (f64, f64),
    scroll_bytes: usize,
    lost: usize,
    shown: usize,
    shown_rate: f64,
    tick: Instant,
}

impl Browser {
    fn title(&mut self, text: &[u8]) -> Result<(), String> {
        let mut t = text.to_vec();
        t.extend_from_slice(" \u{2014} lector".as_bytes());
        if self.dev.is_some() {
            t.extend_from_slice(" (development)".as_bytes());
        }
        let (window, name, utf8) = (self.window, self.net_name, self.utf8);
        self.c.change_property(window, name, utf8, 8, &t)?;
        // WM_NAME is Latin-1: keep only ASCII there.
        let mut ascii = Vec::with_capacity(t.len());
        let mut i = 0;
        while i < t.len() {
            ascii.push(if t[i] < 128 { t[i] } else { b'?' });
            i += 1;
        }
        self.c.change_property(window, x11::WM_NAME, x11::STRING, 8, &ascii)
    }

    fn show_title(&mut self) -> Result<(), String> {
        let t = if self.page.title.is_empty() { self.address.clone() } else { self.page.title.clone() };
        if t.is_empty() {
            self.title(b"Welcome")
        } else {
            self.title(&t)
        }
    }

    fn row_bytes(&self) -> usize {
        self.width * 4
    }

    fn bar_size(&self) -> f32 {
        0.72 * 16.0 * self.scale
    }

    fn bar_height(&self) -> usize {
        if !self.bar {
            return 0;
        }
        let h = (3.0 * 1.5 * self.bar_size() + 0.6 * 16.0 * self.scale) as usize;
        if h + 1 < self.height { h } else { 0 }
    }

    /// The rows that show the page: the window above the bar.
    fn view(&self) -> usize {
        self.height - self.bar_height()
    }

    fn put_rows(&mut self, y0: usize, y1: usize) -> Result<usize, String> {
        if y1 <= y0 {
            return Ok(0);
        }
        let row = self.row_bytes();
        let (window, gc, width) = (self.window, self.gc, self.width);
        self.c.put_image(window, gc, 0, y0, width, y1 - y0, &self.frame[y0 * row..y1 * row])?;
        Ok((y1 - y0) * row)
    }

    fn max_scroll(&self) -> i32 {
        let m = self.page.height - self.view() as i32;
        if m > 0 { m } else { 0 }
    }

    /// Draws the bar of measurements into the frame, and sends it.
    fn draw_bar(&mut self) -> Result<(), String> {
        let h = self.bar_height();
        if h == 0 || self.frame.len() != self.width * self.height * 4 {
            return Ok(());
        }
        let (width, height) = (self.width, self.height);
        let top = height - h;
        text::fill(&mut self.frame, width, top, height, BAR_BACK);
        let size = self.bar_size();
        let line = 1.5 * size;
        let pad = 0.3 * 16.0 * self.scale;
        let x = 0.75 * 16.0 * self.scale;
        let base = |k: usize| -> i32 { (top as f32 + pad + line * (k as f32) + 1.1 * size) as i32 };

        // Frame times, and the frames per second that the work alone would allow: the screen shows at most its
        // refresh rate.
        let possible = |t: f64| -> String { if t > 0.0 { format!("{:.0}", 1000.0 / t) } else { String::from("-") } };
        let step = if self.shown_steps.0 > 0.0 {
            format!("{:.2} ms avg, {:.2} max \u{2192} {} fps", self.shown_steps.0, self.shown_steps.1, possible(self.shown_steps.0))
        } else {
            String::from("-")
        };
        let first = format!(
            "frame {:.1} ms \u{2192} {} fps   scroll {}   shown {:.0}/s",
            self.last_full_ms,
            possible(self.last_full_ms),
            step,
            self.shown_rate
        );
        let second = format!(
            "memory {:.1} MB, peak {:.1}   layout {:.1} ms   fetch {:.0} ms   {} letters",
            memory_kb(b"VmRSS:") as f64 / 1024.0,
            memory_kb(b"VmHWM:") as f64 / 1024.0,
            self.layout_ms,
            self.fetch_ms,
            self.page.cached_glyphs()
        );
        self.page.label(&mut self.frame, width, top, height, x, base(0), first.as_bytes(), size, BAR_TEXT);
        self.page.label(&mut self.frame, width, top, height, x, base(1), second.as_bytes(), size, BAR_TEXT);

        let mut third: Vec<u8> = Vec::new();
        let mut color = BAR_TEXT;
        let words = lines(&self.status);
        let state: Vec<u8> = if words.is_empty() { Vec::new() } else { words[0].clone() };
        if self.dev.is_none() {
            third.extend_from_slice(format!("fps: what the work allows   first frame {:.0} ms   F12 hides", self.started_ms).as_bytes());
        } else if state.starts_with(b"building") {
            third.extend_from_slice("rebuilding lector\u{2026}".as_bytes());
            color = BAR_WAIT;
        } else if state.starts_with(b"failed") {
            let row0 = (top as f32 + pad + 2.0 * line) as usize;
            let row1 = if row0 + line as usize + (pad as usize) < height { row0 + line as usize + pad as usize } else { height };
            text::fill(&mut self.frame, width, row0, row1, BAR_FAILED);
            third.extend_from_slice(b"build failed: ");
            let mut k = 0;
            while k < self.message.len() {
                if k > 0 {
                    third.extend_from_slice(b"  ");
                }
                third.extend_from_slice(&self.message[k]);
                k += 1;
            }
            color = [255, 236, 236];
        } else if state.starts_with(b"ok") {
            let parts: Vec<&[u8]> = state.split(|&c| c == b' ').collect();
            let seconds = if parts.len() > 1 { String::from_utf8_lossy(parts[1]).into_owned() } else { String::from("?") };
            let count = if parts.len() > 2 { String::from_utf8_lossy(parts[2]).into_owned() } else { String::from("?") };
            third.extend_from_slice(
                format!("build {} ok in {} s   took the window over in {:.0} ms   F12 hides", count, seconds, self.started_ms).as_bytes(),
            );
            color = BAR_GOOD;
        } else {
            third.extend_from_slice(format!("waiting for the build loop   first frame {:.0} ms   F12 hides", self.started_ms).as_bytes());
        }
        self.page.label(&mut self.frame, width, top, height, x, base(2), &third, size, color);
        self.put_rows(top, height)?;
        Ok(())
    }

    fn full(&mut self) -> Result<(), String> {
        let t = Instant::now();
        let need = self.width * self.height * 4;
        if self.frame.len() != need {
            self.frame = vec![0u8; need];
        }
        let (width, view, scroll) = (self.width, self.view(), self.scroll);
        self.page.paint(&mut self.frame, width, scroll, 0, view);
        self.put_rows(0, view)?;
        self.last_full_ms = ms(&t);
        self.full_frames += 1;
        self.full_ms += self.last_full_ms;
        self.shown += 1;
        self.draw_bar()
    }

    /// Moves the page to `target`: the page's rows are copied within the window and only the new strip is drawn
    /// and sent. The bar below them stays.
    fn scroll_to(&mut self, target: i32) -> Result<(), String> {
        let max = self.max_scroll();
        let to = if target < 0 { 0 } else if target > max { max } else { target };
        let d = to - self.scroll;
        if d == 0 {
            return Ok(());
        }
        let t = Instant::now();
        self.scroll = to;
        let h = self.view();
        let shift = if d > 0 { d as usize } else { (-d) as usize };
        if shift >= h {
            let (width, scroll) = (self.width, self.scroll);
            self.page.paint(&mut self.frame, width, scroll, 0, h);
            self.scroll_bytes += self.put_rows(0, h)?;
        } else {
            let row = self.row_bytes();
            let (window, gc, width) = (self.window, self.gc, self.width);
            let (y0, y1) = if d > 0 {
                self.frame.copy_within(shift * row..h * row, 0);
                self.c.copy_area(window, gc, (0, shift), (0, 0), width, h - shift)?;
                (h - shift, h)
            } else {
                self.frame.copy_within(0..(h - shift) * row, shift * row);
                self.c.copy_area(window, gc, (0, 0), (0, shift), width, h - shift)?;
                (0, shift)
            };
            let scroll = self.scroll;
            self.page.paint(&mut self.frame, width, scroll, y0, y1);
            self.scroll_bytes += self.put_rows(y0, y1)?;
        }
        self.last_step_ms = ms(&t);
        self.steps.0 += self.last_step_ms;
        self.steps.1 += 1;
        if self.last_step_ms > self.steps.2 {
            self.steps.2 = self.last_step_ms;
        }
        self.scrolls += 1;
        self.scroll_ms += self.last_step_ms;
        self.shown += 1;
        Ok(())
    }

    /// Keeps the page and the place in the development directory, for the next build.
    fn keep_page(&mut self) {
        if let Some(dir) = self.dev.clone() {
            save(&dir, "page.md", self.page.source());
            self.saved = (-1, Vec::new());
            self.keep_place();
        }
    }

    fn keep_place(&mut self) {
        if let Some(dir) = self.dev.clone() {
            if self.saved.0 != self.scroll || self.saved.1 != self.address {
                let mut place = format!("{}\n", self.scroll).into_bytes();
                place.extend_from_slice(&self.address);
                place.push(b'\n');
                save(&dir, "place", &place);
                self.saved = (self.scroll, self.address.clone());
            }
        }
    }

    /// What runs twice a second and when the window is idle: the bar's numbers, the build loop's news, and the
    /// place kept for the next build.
    fn tick(&mut self) -> Result<(), String> {
        let since = self.tick.elapsed().as_secs_f64();
        let mut changed = false;
        if let Some(dir) = self.dev.clone() {
            let now = std::fs::read(format!("{}/status", dir)).unwrap_or_default();
            if now != self.status {
                let all = lines(&now);
                self.message = if all.len() > 1 { all[1..].to_vec() } else { Vec::new() };
                self.status = now;
                changed = true;
            }
            self.keep_place();
        }
        if since >= 0.5 || changed {
            self.shown_rate = if since > 0.0 { self.shown as f64 / since } else { 0.0 };
            self.shown = 0;
            if self.steps.1 > 0 {
                self.shown_steps = (self.steps.0 / self.steps.1 as f64, self.steps.2);
                self.steps = (0.0, 0, 0.0);
            }
            self.tick = Instant::now();
            self.draw_bar()?;
        }
        Ok(())
    }

    /// Opens an address, keeping the page left in the history.
    fn open(&mut self, address: Vec<u8>) -> Result<(), String> {
        if !(address.starts_with(b"http://") || address.starts_with(b"https://")) {
            let mut t = b"cannot open ".to_vec();
            t.extend_from_slice(&address);
            return self.title(&t);
        }
        self.title("Loading\u{2026}".as_bytes())?;
        self.c.sync()?;
        let t = Instant::now();
        let (source, at) = match crate::load(&address) {
            Ok(r) => r,
            Err(e) => (format!("# Cannot open this page\n\n{}\n", e).into_bytes(), address.clone()),
        };
        self.fetch_ms = ms(&t);
        let old = std::mem::replace(&mut self.address, at);
        let old_source = self.page.source().to_vec();
        self.history.push(Visit { address: old, source: old_source, scroll: self.scroll });
        let lay = Instant::now();
        let width = self.width;
        self.page.set_source(source, width);
        self.layout_ms = ms(&lay);
        self.scroll = 0;
        self.show_title()?;
        self.full()?;
        self.keep_page();
        eprintln!(
            "lector: opened {} in {:.0} ms (fetch and convert), laid out in {:.1} ms, drawn and sent in {:.1} ms",
            String::from_utf8_lossy(&self.address),
            self.fetch_ms,
            self.layout_ms,
            self.last_full_ms
        );
        Ok(())
    }

    fn back(&mut self) -> Result<(), String> {
        let visit = match self.history.pop() {
            Some(v) => v,
            None => return Ok(()),
        };
        self.address = visit.address;
        let width = self.width;
        let lay = Instant::now();
        self.page.set_source(visit.source, width);
        self.layout_ms = ms(&lay);
        let max = self.max_scroll();
        self.scroll = if visit.scroll > max { max } else { visit.scroll };
        self.show_title()?;
        self.full()?;
        self.keep_page();
        Ok(())
    }
}

/// `lector --hold DIR`: makes the window that the development builds draw into, writes its id to DIR/window and
/// keeps it until its close button is pressed or a build destroys it (Escape or Q).
pub fn hold(dir: &str) -> Result<(), String> {
    let mut c = Connection::open()?;
    let scale = screen_scale(&mut c)?;
    let width = (720.0 * scale) as usize;
    let height = (900.0 * scale) as usize;
    let paper = ((text::PAPER[0] as u32) << 16) | ((text::PAPER[1] as u32) << 8) | (text::PAPER[2] as u32);
    let window = c.create_window(width, height, paper, x11::STRUCTURE_NOTIFY)?;
    let utf8 = c.intern_atom(b"UTF8_STRING")?;
    let net_name = c.intern_atom(b"_NET_WM_NAME")?;
    c.change_property(window, net_name, utf8, 8, "lector (development)".as_bytes())?;
    c.change_property(window, x11::WM_NAME, x11::STRING, 8, b"lector (development)")?;
    c.change_property(window, x11::WM_CLASS, x11::STRING, 8, b"lector\0lector\0")?;
    c.take_close(window)?;
    c.map_window(window)?;
    c.sync()?;
    save(dir, "window", format!("{}\n", window).as_bytes());
    loop {
        match c.next_event()? {
            Event::Close => {
                c.destroy_window(window)?;
                c.sync()?;
                break;
            }
            Event::Destroyed(w) => {
                if w == window {
                    break;
                }
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_file(format!("{}/window", dir));
    Ok(())
}

pub fn run(address: Vec<u8>, preloaded: Option<Vec<u8>>, into: Option<String>) -> Result<(), String> {
    let started = Instant::now();
    let mut c = Connection::open()?;
    let connect_ms = ms(&started);
    let scale = screen_scale(&mut c)?;
    let fonts = text::load_fonts()?;

    // In development, the holder's window and what the last build left: the page and the place.
    let mut adopted: Option<u32> = None;
    let mut resume: Option<(Vec<u8>, i32, Vec<u8>)> = None;
    if let Some(dir) = &into {
        let id = std::fs::read(format!("{}/window", dir)).unwrap_or_default();
        let n = number(&id);
        if n <= 0 || n > u32::MAX as i64 {
            return Err(format!("no window to draw into: {}/window does not name one (is `lector --hold` running?)", dir));
        }
        adopted = Some(n as u32);
        if let (Ok(md), Ok(place)) = (std::fs::read(format!("{}/page.md", dir)), std::fs::read(format!("{}/place", dir))) {
            let parts = lines(&place);
            if parts.len() >= 2 {
                resume = Some((md, number(&parts[0]) as i32, parts[1].clone()));
            }
        }
    }

    let mut source = WELCOME.as_bytes().to_vec();
    let mut at = address.clone();
    let mut fetch_ms = 0.0;
    let mut scroll = 0;
    if let Some((md, place, from)) = resume {
        source = md;
        scroll = place;
        at = from;
    } else if let Some(p) = preloaded {
        source = p;
    } else if !address.is_empty() {
        let t = Instant::now();
        match crate::load(&address) {
            Ok((s, a)) => {
                source = s;
                at = a;
            }
            Err(e) => source = format!("# Cannot open this page\n\n{}\n", e).into_bytes(),
        }
        fetch_ms = ms(&t);
    }

    let events = x11::KEY_PRESS | x11::KEY_RELEASE | x11::BUTTON_PRESS | x11::EXPOSURE | x11::STRUCTURE_NOTIFY;
    let (window, width, height) = match adopted {
        Some(w) => {
            let (ww, hh) = c.size(w)?;
            c.select_input(w, events)?;
            (w, ww, hh)
        }
        None => {
            let ww = (720.0 * scale) as usize;
            let hh = (900.0 * scale) as usize;
            let paper = ((text::PAPER[0] as u32) << 16) | ((text::PAPER[1] as u32) << 8) | (text::PAPER[2] as u32);
            let w = c.create_window(ww, hh, paper, events)?;
            c.change_property(w, x11::WM_CLASS, x11::STRING, 8, b"lector\0lector\0")?;
            c.take_close(w)?;
            (w, ww, hh)
        }
    };
    let lay = Instant::now();
    let page = Page::new(fonts, source, width, scale);
    let layout_ms = ms(&lay);
    let utf8 = c.intern_atom(b"UTF8_STRING")?;
    let net_name = c.intern_atom(b"_NET_WM_NAME")?;
    let gc = c.create_gc(window, true)?;
    if adopted.is_none() {
        c.map_window(window)?;
    }

    let bar = into.is_some() || std::env::var("LECTOR_DEBUG").is_ok();
    let mut b = Browser {
        c,
        window,
        gc,
        net_name,
        utf8,
        width,
        height,
        scale,
        frame: Vec::new(),
        page,
        address: at,
        scroll,
        history: Vec::new(),
        bar,
        dev: into,
        status: Vec::new(),
        message: Vec::new(),
        saved: (-1, Vec::new()),
        started_ms: 0.0,
        fetch_ms,
        layout_ms,
        full_frames: 0,
        full_ms: 0.0,
        last_full_ms: 0.0,
        scrolls: 0,
        scroll_ms: 0.0,
        last_step_ms: 0.0,
        steps: (0.0, 0, 0.0),
        shown_steps: (0.0, 0.0),
        scroll_bytes: 0,
        lost: 0,
        shown: 0,
        shown_rate: 0.0,
        tick: Instant::now(),
    };
    b.show_title()?;
    if b.dev.is_some() {
        b.tick()?;
    }

    let mut target = b.scroll;
    let mut damage: Option<(usize, usize)> = None;
    let mut redraw = true;
    let mut first = true;
    // A key that went down while the window was open, not one held from before: a held key repeats as a release
    // and a press with the same time, and that press must not count.
    let mut armed: u8 = 0;
    let mut last_release: (u8, u32) = (0, 0);
    let mut quit_destroys = false;

    loop {
        if !first && !b.c.wait(250) {
            b.tick()?;
            continue;
        }
        let mut go: Option<Vec<u8>> = None;
        let mut back = false;
        if !first || b.c.has_pending() {
            match b.c.next_event()? {
                Event::Expose(_, y, _, h, _) => {
                    let (a, z) = (y, y + h);
                    damage = Some(match damage {
                        Some((p, q)) => (if a < p { a } else { p }, if z > q { z } else { q }),
                        None => (a, z),
                    });
                }
                Event::Lost(_, _, _, _, _) => {
                    b.lost += 1;
                    redraw = true;
                }
                Event::Resized(w, h) => {
                    if w != b.width || h != b.height {
                        if w != b.width {
                            let lay = Instant::now();
                            b.page.layout(w);
                            b.layout_ms = ms(&lay);
                        }
                        b.width = w;
                        b.height = h;
                        redraw = true;
                    }
                }
                Event::Key(code, down, time) => {
                    let page = b.view() as i32 - 2 * b.page.step() / 3;
                    if down {
                        let repeat = last_release.0 == code && last_release.1 == time;
                        armed = if !repeat && (code == 9 || code == 24) { code } else { 0 };
                        match code {
                            111 => target -= b.page.step(),
                            116 => target += b.page.step(),
                            112 => target -= page,
                            117 | 65 => target += page,
                            110 => target = 0,
                            115 => target = b.max_scroll(),
                            22 => back = !repeat,
                            96 => {
                                if !repeat {
                                    b.bar = !b.bar;
                                    redraw = true;
                                }
                            }
                            _ => {}
                        }
                    } else {
                        last_release = (code, time);
                        if armed != 0 && code == armed {
                            quit_destroys = b.dev.is_some();
                            break;
                        }
                    }
                }
                Event::Button(button, x, y) => match button {
                    4 => target -= b.page.step(),
                    5 => target += b.page.step(),
                    8 => back = true,
                    1 => {
                        let n = if (y as usize) < b.view() { b.page.link_at(x, y + b.scroll) } else { 0 };
                        if n > 0 && n <= b.page.urls.len() && !b.page.urls[n - 1].is_empty() {
                            go = Some(b.page.urls[n - 1].clone());
                        }
                    }
                    _ => {}
                },
                Event::Close => break,
                Event::Destroyed(w) => {
                    if w == b.window {
                        break;
                    }
                }
                Event::Error(code, request) => eprintln!("lector: the X server reported error {} for request {}", code, request),
                _ => {}
            }
        }
        if let Some(address) = go {
            b.open(address)?;
            target = 0;
            damage = None;
            continue;
        }
        if back {
            b.back()?;
            target = b.scroll;
            damage = None;
            continue;
        }
        if b.c.has_pending() {
            continue;
        }
        let max = b.max_scroll();
        if target < 0 {
            target = 0;
        }
        if target > max {
            target = max;
        }
        if redraw {
            if b.scroll > max {
                b.scroll = max;
            }
            b.full()?;
            redraw = false;
            damage = None;
            if first {
                b.c.sync()?;
                b.started_ms = ms(&started);
                b.draw_bar()?;
                eprintln!(
                    "lector: connected in {:.1} ms; page fetched in {:.0} ms and laid out in {:.1} ms ({} px tall, scale {}); first frame on the server at {:.1} ms",
                    connect_ms, fetch_ms, layout_ms, b.page.height, scale, b.started_ms
                );
                b.keep_page();
                first = false;
                let bench = match std::env::var("LECTOR_BENCH") {
                    Ok(v) => v.parse::<usize>().unwrap_or(0),
                    Err(_) => 0,
                };
                if bench > 0 {
                    bench_run(&mut b, bench)?;
                    break;
                }
            }
        }
        if target != b.scroll {
            b.scroll_to(target)?;
        }
        if let Some((y0, y1)) = damage {
            let bottom = if y1 < b.height { y1 } else { b.height };
            b.put_rows(y0, bottom)?;
            damage = None;
        }
        if b.tick.elapsed().as_secs_f64() >= 0.5 {
            b.tick()?;
        }
    }

    if quit_destroys {
        // Escape or Q ends the development session too: the holder sees its window go and stops.
        let w = b.window;
        b.c.destroy_window(w)?;
        b.c.sync()?;
    }
    eprintln!(
        "lector: {} full frames of {}x{}, {:.2} ms each to draw and send",
        b.full_frames,
        b.width,
        b.height,
        if b.full_frames > 0 { b.full_ms / b.full_frames as f64 } else { 0.0 }
    );
    if b.scrolls > 0 {
        eprintln!(
            "lector: {} scroll steps, {:.2} ms each to copy, draw and send the new strip ({} KB each on average)",
            b.scrolls,
            b.scroll_ms / b.scrolls as f64,
            b.scroll_bytes / b.scrolls / 1024
        );
    }
    eprintln!(
        "lector: {} different letters drawn; {} rectangles the server could not copy; peak memory {} KB",
        b.page.cached_glyphs(),
        b.lost,
        memory_kb(b"VmHWM:")
    );
    Ok(())
}

/// LECTOR_BENCH=N: the window scrolls by itself, one wheel notch at a time, waiting for the server after each, then
/// holds the last frame for 3 seconds (to look at it). With LECTOR_BENCH_CLICK, it then follows the first link in
/// view through the same hit test as a click, and goes back. No input is faked.
fn bench_run(b: &mut Browser, bench: usize) -> Result<(), String> {
    // The window manager may still resize the new window: take its answer first.
    std::thread::sleep(std::time::Duration::from_millis(500));
    b.c.sync()?;
    while b.c.has_pending() {
        if let Event::Resized(w, h) = b.c.next_event()? {
            if w != b.width {
                b.page.layout(w);
            }
            b.width = w;
            b.height = h;
        }
    }
    b.full()?;
    let t = Instant::now();
    let mut k = 0;
    while k < bench {
        let to = b.scroll + b.page.step();
        b.scroll_to(to)?;
        b.c.sync()?;
        k += 1;
    }
    let each = ms(&t) / bench as f64;
    b.tick()?;
    eprintln!(
        "lector: {} scroll steps of {} px in a {}x{} window, {:.2} ms each with the server's answer; now at {}",
        bench,
        b.page.step(),
        b.width,
        b.height,
        each,
        b.scroll
    );
    std::thread::sleep(std::time::Duration::from_secs(3));
    if std::env::var("LECTOR_BENCH_CLICK").is_ok() {
        let (top, bottom) = (b.scroll, b.scroll + b.view() as i32);
        if let Some((x, y)) = b.page.first_link_between(top, bottom) {
            let n = b.page.link_at(x, y);
            if n > 0 && n <= b.page.urls.len() {
                let url = b.page.urls[n - 1].clone();
                eprintln!("lector: following link {} at ({}, {}): {}", n, x, y - b.scroll, String::from_utf8_lossy(&url));
                b.open(url)?;
                b.c.sync()?;
                std::thread::sleep(std::time::Duration::from_secs(3));
                let t = Instant::now();
                b.back()?;
                b.c.sync()?;
                eprintln!("lector: back in {:.1} ms, at {} again", ms(&t), b.scroll);
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }
    }
    Ok(())
}
