// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --window [URL]`: pages as lector reads them, in a window that lector draws itself. The page is laid out
//! once (text.rs) and drawn into a frame kept in memory; scrolling copies the window onto itself and draws only the
//! strip that comes into view (docs/WINDOW.md says why). Click a link to follow it; BackSpace goes back.
//!
//! Keys: Up, Down, Page Up, Page Down, Space, Home, End; BackSpace or the mouse's back button; Escape or Q to close.

use std::io::Read;
use std::time::Instant;

use crate::text;
use crate::text::Page;
use crate::x11;
use crate::x11::{Connection, Event};

fn ms(since: &Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// The most memory this process has held, from /proc/self/status, in KB.
fn peak_memory_kb() -> usize {
    let mut file = match std::fs::File::open("/proc/self/status") {
        Ok(f) => f,
        Err(_) => return 0,
    };
    let mut text = Vec::new();
    if file.read_to_end(&mut text).is_err() {
        return 0;
    }
    let key = b"VmHWM:";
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

const WELCOME: &str = "# lector

A reader for AI agents, written in Rattle. This window shows a page exactly as an agent gets it: Markdown, with
nothing else.

Start it with an address: `lector --window https://en.wikipedia.org/wiki/Romania`

- Scroll with the wheel, the arrow keys, Page Up, Page Down, Space, Home and End.
- Click a blue link to follow it; BackSpace goes back.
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
    frame: Vec<u8>,
    page: Page,
    address: Vec<u8>,
    scroll: i32,
    history: Vec<Visit>,
    // What the event loop measured.
    full_frames: usize,
    full_ms: f64,
    scrolls: usize,
    scroll_ms: f64,
    scroll_bytes: usize,
    lost: usize,
}

impl Browser {
    fn title(&mut self, text: &[u8]) -> Result<(), String> {
        let mut t = text.to_vec();
        t.extend_from_slice(" \u{2014} lector".as_bytes());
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
        let m = self.page.height - self.height as i32;
        if m > 0 { m } else { 0 }
    }

    fn full(&mut self) -> Result<(), String> {
        let t = Instant::now();
        let need = self.width * self.height * 4;
        if self.frame.len() != need {
            self.frame = vec![0u8; need];
        }
        let (width, height, scroll) = (self.width, self.height, self.scroll);
        self.page.paint(&mut self.frame, width, scroll, 0, height);
        self.put_rows(0, height)?;
        self.full_frames += 1;
        self.full_ms += ms(&t);
        Ok(())
    }

    /// Moves the page to `target`: the window is copied onto itself and only the new strip is drawn and sent.
    fn scroll_to(&mut self, target: i32) -> Result<(), String> {
        let max = self.max_scroll();
        let to = if target < 0 { 0 } else if target > max { max } else { target };
        let d = to - self.scroll;
        if d == 0 {
            return Ok(());
        }
        let t = Instant::now();
        self.scroll = to;
        let h = self.height;
        let shift = if d > 0 { d as usize } else { (-d) as usize };
        if shift >= h {
            let before = self.full_frames;
            self.full()?;
            self.full_frames = before;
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
        self.scrolls += 1;
        self.scroll_ms += ms(&t);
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
        let fetch_ms = ms(&t);
        let old = std::mem::replace(&mut self.address, at);
        let old_source = self.page.source().to_vec();
        self.history.push(Visit { address: old, source: old_source, scroll: self.scroll });
        let lay = Instant::now();
        let width = self.width;
        self.page.set_source(source, width);
        let layout_ms = ms(&lay);
        self.scroll = 0;
        self.show_title()?;
        let draw = Instant::now();
        self.full()?;
        eprintln!(
            "lector: opened {} in {:.0} ms (fetch and convert), laid out in {:.1} ms, drawn and sent in {:.1} ms",
            String::from_utf8_lossy(&self.address),
            fetch_ms,
            layout_ms,
            ms(&draw)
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
        self.page.set_source(visit.source, width);
        let max = self.max_scroll();
        self.scroll = if visit.scroll > max { max } else { visit.scroll };
        self.show_title()?;
        self.full()
    }
}

pub fn run(address: Vec<u8>, preloaded: Option<Vec<u8>>) -> Result<(), String> {
    let started = Instant::now();
    let mut c = Connection::open()?;
    let connect_ms = ms(&started);
    let scale = screen_scale(&mut c)?;
    let fonts = text::load_fonts()?;

    let mut source = WELCOME.as_bytes().to_vec();
    let mut at = address.clone();
    let mut fetch_ms = 0.0;
    if let Some(p) = preloaded {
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

    let width = (720.0 * scale) as usize;
    let height = (900.0 * scale) as usize;
    let lay = Instant::now();
    let page = Page::new(fonts, source, width, scale);
    let layout_ms = ms(&lay);

    let events = x11::KEY_PRESS | x11::KEY_RELEASE | x11::BUTTON_PRESS | x11::EXPOSURE | x11::STRUCTURE_NOTIFY;
    let paper = ((text::PAPER[0] as u32) << 16) | ((text::PAPER[1] as u32) << 8) | (text::PAPER[2] as u32);
    let window = c.create_window(width, height, paper, events)?;
    let utf8 = c.intern_atom(b"UTF8_STRING")?;
    let net_name = c.intern_atom(b"_NET_WM_NAME")?;
    c.change_property(window, x11::WM_CLASS, x11::STRING, 8, b"lector\0lector\0")?;
    c.take_close(window)?;
    let gc = c.create_gc(window, true)?;
    c.map_window(window)?;

    let mut b = Browser {
        c,
        window,
        gc,
        net_name,
        utf8,
        width,
        height,
        frame: Vec::new(),
        page,
        address: at,
        scroll: 0,
        history: Vec::new(),
        full_frames: 0,
        full_ms: 0.0,
        scrolls: 0,
        scroll_ms: 0.0,
        scroll_bytes: 0,
        lost: 0,
    };
    b.show_title()?;

    let mut target = 0i32;
    let mut damage: Option<(usize, usize)> = None;
    let mut redraw = false;
    let mut first = true;
    // A key that went down while the window was open, not one held from before: a held key repeats as a release
    // and a press with the same time, and that press must not count.
    let mut armed: u8 = 0;
    let mut last_release: (u8, u32) = (0, 0);

    loop {
        let mut go: Option<Vec<u8>> = None;
        let mut back = false;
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
                        b.page.layout(w);
                    }
                    b.width = w;
                    b.height = h;
                    redraw = true;
                }
            }
            Event::Key(code, down, time) => {
                let page = b.height as i32 - 2 * b.page.step() / 3;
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
                        _ => {}
                    }
                } else {
                    last_release = (code, time);
                    if armed != 0 && code == armed {
                        break;
                    }
                }
            }
            Event::Button(button, x, y) => match button {
                4 => target -= b.page.step(),
                5 => target += b.page.step(),
                8 => back = true,
                1 => {
                    let n = b.page.link_at(x, y + b.scroll);
                    if n > 0 && n <= b.page.urls.len() && !b.page.urls[n - 1].is_empty() {
                        go = Some(b.page.urls[n - 1].clone());
                    }
                }
                _ => {}
            },
            Event::Close => break,
            Event::Error(code, request) => eprintln!("lector: the X server reported error {} for request {}", code, request),
            _ => {}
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
        if redraw || first {
            if b.scroll > max {
                b.scroll = max;
            }
            b.full()?;
            if first {
                b.c.sync()?;
                let bench = match std::env::var("LECTOR_BENCH") {
                    Ok(v) => v.parse::<usize>().unwrap_or(0),
                    Err(_) => 0,
                };
                eprintln!(
                    "lector: connected in {:.1} ms; page fetched in {:.0} ms and laid out in {:.1} ms ({} px tall, scale {}); first frame on the server at {:.1} ms",
                    connect_ms,
                    fetch_ms,
                    layout_ms,
                    b.page.height,
                    scale,
                    ms(&started)
                );
                first = false;
                if bench > 0 {
                    // Scrolls by itself, one wheel notch at a time, waiting for the server after each, then holds the
                    // last frame for 3 seconds (to look at it) and closes. No input is faked.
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
                        // Follows the first link in view through the same hit test as a click, then goes back.
                        let (top, bottom) = (b.scroll, b.scroll + b.height as i32);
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
                    break;
                }
            }
            redraw = false;
            damage = None;
        }
        if target != b.scroll {
            b.scroll_to(target)?;
        }
        if let Some((y0, y1)) = damage {
            let bottom = if y1 < b.height { y1 } else { b.height };
            b.put_rows(y0, bottom)?;
            damage = None;
        }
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
        peak_memory_kb()
    );
    Ok(())
}
