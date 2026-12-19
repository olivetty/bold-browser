// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --window [URL]`: pages as lector reads them, in a window that lector draws itself. The page is laid out
//! once (text.rs) and drawn into a frame kept in memory; scrolling copies the window onto itself and draws only the
//! strip that comes into view (docs/WINDOW.md says why). Click a link to follow it.
//!
//! A bar at the top holds back, forward and reload, and the address: click it (or Ctrl + L, Alt + D, F6) to type
//! another and Enter to open it, as in Chrome. History is the standard's session history: opening a page drops the
//! pages ahead (HTML, "clear the forward session history").
//!
//! Keys: Up, Down, Page Up, Page Down, Space, Home, End; BackSpace, Alt + Left or the mouse's back button; Alt +
//! Right or the forward button; F5 or Ctrl + R reloads; F12 shows or hides the bar of measurements; Escape or Q
//! closes the window. Keys are read through the server's keyboard map (keys.rs), so they follow the layout.
//!
//! For development (tools/dev.sh), `--hold DIR` makes a window and keeps it, and `--window --into DIR` draws into
//! that window, so that each new build takes over the same window at the same page and place. The page and the
//! place are kept in DIR, and the bar shows what the build loop writes to DIR/status.

use std::io::Read;
use std::time::Instant;

use crate::field;
use crate::field::Field;
use crate::keys;
use crate::keys::Keymap;
use crate::text;
use crate::text::Page;
use crate::x11;
use crate::x11::{Connection, Event};

const BAR_BACK: [u8; 3] = [28, 30, 34];
const BAR_TEXT: [u8; 3] = [222, 221, 214];
const BAR_GOOD: [u8; 3] = [126, 206, 126];
const BAR_WAIT: [u8; 3] = [238, 194, 84];
const BAR_FAILED: [u8; 3] = [128, 26, 26];
const TOOL_BACK: [u8; 3] = [234, 232, 226];
const TOOL_LINE: [u8; 3] = [208, 205, 196];
const TOOL_TEXT: [u8; 3] = [40, 40, 44];
const TOOL_OFF: [u8; 3] = [184, 182, 176];
const FIELD_BACK: [u8; 3] = [255, 255, 255];
const FIELD_EDGE: [u8; 3] = [196, 193, 184];
const FIELD_FOCUS: [u8; 3] = [66, 118, 204];
const SELECTED: [u8; 3] = [184, 207, 242];
const NOTICE: [u8; 3] = [168, 52, 40];
/// STRING, a predefined atom: Latin-1 text, asked for when the owner of a selection has no UTF8_STRING.
const STRING: u32 = 31;
/// PRIMARY, a predefined atom: the text selected last, pasted with the middle button.
const PRIMARY: u32 = 1;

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
- Click a blue link to follow it. Back and forward: the arrows at the top, Alt + Left and Alt + Right, BackSpace, or
  the mouse's side buttons. F5 or Ctrl + R reloads.
- Click the address, or press Ctrl + L, to type another; Enter opens it, Escape gives up. Ctrl + V pastes.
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
    /// The pages ahead, after going back: the last is the next.
    forward: Vec<Visit>,
    keymap: Keymap,
    /// The address being typed, while the address bar has the keyboard.
    field: Option<Field>,
    /// Why the typed address was not opened, shown in the address bar until the next key.
    notice: Vec<u8>,
    clipboard: u32,
    paste_property: u32,
    /// The selection asked for and the time of the event that asked, to ask again for STRING if need be.
    paste_from: (u32, u32),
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

    /// The height of the bar at the top: back, forward, reload and the address.
    fn top(&self) -> usize {
        let h = (2.5 * 16.0 * self.scale) as usize;
        if h + self.bar_height() + 1 < self.height { h } else { 0 }
    }

    /// The rows that show the page: the window between the two bars.
    fn view(&self) -> usize {
        let used = self.top() + self.bar_height();
        if used < self.height { self.height - used } else { 0 }
    }

    /// Where the address box is: x from, x to, y from, y to.
    fn field_box(&self) -> (usize, usize, usize, usize) {
        let u = 16.0 * self.scale;
        let top = self.top();
        let x0 = (0.5 * u + 6.0 * u + 0.4 * u) as usize;
        let x1 = if self.width > x0 + (0.5 * u) as usize + 1 { self.width - (0.5 * u) as usize } else { x0 + 1 };
        let y0 = (0.4 * u) as usize;
        let y1 = if top > y0 + (0.4 * u) as usize + 1 { top - (0.4 * u) as usize } else { y0 + 1 };
        (x0, x1, y0, y1)
    }

    /// What is under `x` in the top bar: 1 back, 2 forward, 3 reload, 4 the address, 0 nothing.
    fn tool_at(&self, x: i32) -> u8 {
        let u = 16.0 * self.scale;
        let x = x as f32;
        let k = (x - 0.5 * u) / (2.0 * u);
        if x >= 0.5 * u && k < 3.0 {
            return 1 + k as u8;
        }
        let (x0, x1, _, _) = self.field_box();
        if x >= x0 as f32 && x < x1 as f32 { 4 } else { 0 }
    }

    /// How wide `text` is in the bar's monospaced font at `size`, and where each character starts.
    fn measure(&mut self, text: &[u8], size: f32) -> Vec<(usize, f32)> {
        let mut out = Vec::new();
        let mut x = 0.0;
        let mut i = 0;
        let mut none: [u8; 0] = [];
        while i < text.len() {
            out.push((i, x));
            let (_, len) = crate::html::utf8(text, i, text.len());
            let step = if len == 0 { 1 } else { len };
            x = x + self.page.label(&mut none, 0, 0, 0, 0.0, 0, &text[i..i + step], size, TOOL_TEXT);
            i += step;
        }
        out.push((text.len(), x));
        out
    }

    /// Draws the top bar into the frame, and sends it.
    fn draw_top(&mut self) -> Result<(), String> {
        let top = self.top();
        if top == 0 || self.frame.len() != self.width * self.height * 4 {
            return Ok(());
        }
        let width = self.width;
        let u = 16.0 * self.scale;
        text::fill(&mut self.frame, width, 0, top, TOOL_BACK);
        text::fill(&mut self.frame, width, top - 1, top, TOOL_LINE);
        let glyph = 1.2 * u;
        let base = ((top as f32 + 0.7 * glyph) / 2.0) as i32;
        let buttons: [(&str, bool); 3] = [
            ("\u{2190}", !self.history.is_empty()),
            ("\u{2192}", !self.forward.is_empty()),
            ("\u{21bb}", !self.address.is_empty()),
        ];
        let mut k = 0;
        while k < 3 {
            let w = self.measure(buttons[k].0.as_bytes(), glyph);
            let wide = if w.is_empty() { 0.0 } else { w[w.len() - 1].1 };
            let x = 0.5 * u + 2.0 * u * k as f32 + (2.0 * u - wide) / 2.0;
            let color = if buttons[k].1 { TOOL_TEXT } else { TOOL_OFF };
            self.page.label(&mut self.frame, width, 0, top, x, base, buttons[k].0.as_bytes(), glyph, color);
            k += 1;
        }

        let (x0, x1, y0, y1) = self.field_box();
        let editing = self.field.is_some();
        let edge = if editing { 2 } else { 1 };
        rect(&mut self.frame, width, x0, x1, y0, y1, if editing { FIELD_FOCUS } else { FIELD_EDGE });
        rect(&mut self.frame, width, x0 + edge, x1 - edge, y0 + edge, y1 - edge, FIELD_BACK);
        let size = 0.85 * u;
        let left = x0 as f32 + 0.5 * u;
        let room = (x1 - x0) as f32 - u;
        let baseline = ((y0 + y1) as f32 / 2.0 + 0.35 * size) as i32;
        let shown: Vec<u8> = match &self.field {
            Some(f) => f.text.clone(),
            None => self.address.clone(),
        };
        let at = self.measure(&shown, size);
        let (sel_a, sel_b, caret) = match &self.field {
            Some(f) => {
                let (a, b) = f.selection();
                (a, b, f.caret)
            }
            None => (0, 0, 0),
        };
        let x_of = |i: usize| -> f32 {
            let mut k = 0;
            while k < at.len() && at[k].0 < i {
                k += 1;
            }
            if k < at.len() { at[k].1 } else { 0.0 }
        };
        // While typing, the text slides left to keep the caret in view.
        let shift = if editing && x_of(caret) > room { x_of(caret) - room } else { 0.0 };
        if sel_a < sel_b {
            let a = left + x_of(sel_a) - shift;
            let b = left + x_of(sel_b) - shift;
            let a = if a < left { left } else { a };
            let b = if b > left + room { left + room } else { b };
            if b > a {
                rect(&mut self.frame, width, a as usize, b as usize, y0 + edge + 2, y1 - edge - 2, SELECTED);
            }
        }
        let ellipsis = "\u{2026}".as_bytes();
        let mut k = 0;
        while k + 1 < at.len() {
            let (i, x) = at[k];
            let (j, end) = at[k + 1];
            let xa = x - shift;
            if xa >= 0.0 {
                if end - shift > room {
                    if !editing {
                        self.page.label(&mut self.frame, width, y0, y1, left + xa, baseline, ellipsis, size, TOOL_OFF);
                    }
                    break;
                }
                self.page.label(&mut self.frame, width, y0, y1, left + xa, baseline, &shown[i..j], size, TOOL_TEXT);
            }
            k += 1;
        }
        if editing {
            let cx = (left + x_of(caret) - shift) as usize;
            let thick = if self.scale >= 1.5 { 2 } else { 1 };
            let top_y = (baseline as f32 - 0.9 * size) as usize;
            let bottom_y = (baseline as f32 + 0.25 * size) as usize;
            rect(&mut self.frame, width, cx, cx + thick, top_y, bottom_y, TOOL_TEXT);
        }
        if !self.notice.is_empty() {
            let end = if at.is_empty() { 0.0 } else { at[at.len() - 1].1 };
            let x = left + end - shift + u;
            if x < left + room {
                let notice = self.notice.clone();
                self.page.label(&mut self.frame, width, y0, y1, x, baseline, &notice, size, NOTICE);
            }
        }
        self.put_rows(0, top)?;
        Ok(())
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
        let (width, view, scroll, top) = (self.width, self.view(), self.scroll, self.top());
        self.draw_top()?;
        self.page.paint(&mut self.frame, width, scroll - top as i32, top, top + view);
        self.put_rows(top, top + view)?;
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
        let top = self.top();
        let shift = if d > 0 { d as usize } else { (-d) as usize };
        if shift >= h {
            let (width, scroll) = (self.width, self.scroll);
            self.page.paint(&mut self.frame, width, scroll - top as i32, top, top + h);
            self.scroll_bytes += self.put_rows(top, top + h)?;
        } else {
            let row = self.row_bytes();
            let (window, gc, width) = (self.window, self.gc, self.width);
            let (y0, y1) = if d > 0 {
                self.frame.copy_within((top + shift) * row..(top + h) * row, top * row);
                self.c.copy_area(window, gc, (0, top + shift), (0, top), width, h - shift)?;
                (top + h - shift, top + h)
            } else {
                self.frame.copy_within(top * row..(top + h - shift) * row, (top + shift) * row);
                self.c.copy_area(window, gc, (0, top), (0, top + shift), width, h - shift)?;
                (top, top + shift)
            };
            let scroll = self.scroll;
            self.page.paint(&mut self.frame, width, scroll - top as i32, y0, y1);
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

    /// Fetches and converts `address`, with "Loading" in the title meanwhile: the Markdown and the address it ended
    /// at, or a page that says why it could not.
    fn fetch(&mut self, address: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
        self.title("Loading\u{2026}".as_bytes())?;
        self.c.sync()?;
        let t = Instant::now();
        let got = match crate::load(address) {
            Ok(r) => r,
            Err(e) => (format!("# Cannot open this page\n\n{}\n", e).into_bytes(), address.to_vec()),
        };
        self.fetch_ms = ms(&t);
        Ok(got)
    }

    /// The page as it is now, to keep in the history.
    fn here(&self) -> Visit {
        Visit { address: self.address.clone(), source: self.page.source().to_vec(), scroll: self.scroll }
    }

    /// Shows a page: lays it out, draws it at `scroll` (or as near as the page allows) and keeps it for the next
    /// build.
    fn show(&mut self, address: Vec<u8>, source: Vec<u8>, scroll: i32) -> Result<(), String> {
        self.address = address;
        self.field = None;
        self.notice.clear();
        let width = self.width;
        let lay = Instant::now();
        self.page.set_source(source, width);
        self.layout_ms = ms(&lay);
        let max = self.max_scroll();
        self.scroll = if scroll > max { max } else if scroll < 0 { 0 } else { scroll };
        self.show_title()?;
        self.full()?;
        self.keep_page();
        Ok(())
    }

    /// Opens an address: the page left goes into the history, and the pages ahead are dropped.
    fn open(&mut self, address: Vec<u8>) -> Result<(), String> {
        if !(address.starts_with(b"http://") || address.starts_with(b"https://")) {
            let mut t = b"cannot open ".to_vec();
            t.extend_from_slice(&address);
            return self.title(&t);
        }
        let (source, at) = self.fetch(&address)?;
        let left = self.here();
        self.history.push(left);
        self.forward.clear();
        self.show(at, source, 0)?;
        eprintln!(
            "lector: opened {} in {:.0} ms (fetch and convert), laid out in {:.1} ms, drawn and sent in {:.1} ms",
            String::from_utf8_lossy(&self.address),
            self.fetch_ms,
            self.layout_ms,
            self.last_full_ms
        );
        Ok(())
    }

    /// Fetches the page again and keeps the place on it; the history stays as it is.
    fn reload(&mut self) -> Result<(), String> {
        if self.address.is_empty() {
            return Ok(());
        }
        let address = self.address.clone();
        let (source, at) = self.fetch(&address)?;
        let scroll = self.scroll;
        self.show(at, source, scroll)
    }

    fn back(&mut self) -> Result<(), String> {
        let visit = match self.history.pop() {
            Some(v) => v,
            None => return Ok(()),
        };
        let left = self.here();
        self.forward.push(left);
        self.show(visit.address, visit.source, visit.scroll)
    }

    fn go_forward(&mut self) -> Result<(), String> {
        let visit = match self.forward.pop() {
            Some(v) => v,
            None => return Ok(()),
        };
        let left = self.here();
        self.history.push(left);
        self.show(visit.address, visit.source, visit.scroll)
    }

    /// Gives the address bar the keyboard, with the address selected.
    fn edit(&mut self) -> Result<(), String> {
        if self.field.is_none() {
            self.field = Some(Field::new(&self.address));
        } else if let Some(f) = &mut self.field {
            f.select_all();
        }
        self.notice.clear();
        self.draw_top()
    }

    /// Types `s` into the address bar, as the keys that make it would.
    fn type_text(&mut self, s: &[u8]) -> Result<(), String> {
        if let Some(f) = &mut self.field {
            f.insert(s);
        }
        self.notice.clear();
        self.draw_top()
    }

    /// Enter in the address bar: the address to open, or why not (shown in the bar).
    fn submit(&mut self) -> Result<Option<Vec<u8>>, String> {
        let typed = match &self.field {
            Some(f) => f.text.clone(),
            None => return Ok(None),
        };
        match field::address_of(&typed) {
            Ok(a) => {
                self.field = None;
                Ok(Some(a))
            }
            Err(e) => {
                self.notice = e.into_bytes();
                self.draw_top()?;
                Ok(None)
            }
        }
    }

    /// Asks for the text of `selection` (the clipboard, or PRIMARY for the middle button), to be pasted into the
    /// address bar when it comes.
    fn paste(&mut self, selection: u32, time: u32) -> Result<(), String> {
        self.paste_from = (selection, time);
        let (window, utf8, property) = (self.window, self.utf8, self.paste_property);
        self.c.convert_selection(window, selection, utf8, property, time)
    }

    /// A key that went down while the address bar has the keyboard: the address to open, if Enter opened one.
    fn edit_key(&mut self, sym: u32, state: u16, time: u32) -> Result<Option<Vec<u8>>, String> {
        let shift = state & keys::SHIFT != 0;
        let ctrl = state & keys::CONTROL != 0;
        let alt = state & keys::MOD1 != 0;
        if sym == keys::RETURN || sym == keys::KP_ENTER {
            return self.submit();
        }
        if sym == keys::ESCAPE {
            self.field = None;
            self.notice.clear();
            self.draw_top()?;
            return Ok(None);
        }
        let letter = if sym < 0x80 { (sym as u8).to_ascii_lowercase() } else { 0 };
        if ctrl && letter == b'v' {
            self.paste(self.clipboard, time)?;
            return Ok(None);
        }
        if ctrl && (letter == b'a' || letter == b'l') {
            self.edit()?;
            return Ok(None);
        }
        let f = match &mut self.field {
            Some(f) => f,
            None => return Ok(None),
        };
        if sym == keys::BACKSPACE {
            f.backspace(ctrl);
        } else if sym == keys::DELETE || sym == keys::KP_DELETE {
            f.delete(ctrl);
        } else if sym == keys::LEFT || sym == keys::KP_LEFT {
            f.left(shift, ctrl);
        } else if sym == keys::RIGHT || sym == keys::KP_RIGHT {
            f.right(shift, ctrl);
        } else if sym == keys::HOME || sym == keys::KP_HOME {
            f.home(shift);
        } else if sym == keys::END || sym == keys::KP_END {
            f.end(shift);
        } else if !ctrl && !alt {
            if let Some(cp) = keys::char_of(sym) {
                let mut s = Vec::new();
                crate::html::push_utf8(&mut s, cp);
                return self.type_text(&s).map(|_| None);
            }
            return Ok(None);
        } else {
            return Ok(None);
        }
        self.notice.clear();
        self.draw_top()?;
        Ok(None)
    }

    /// The text of a selection that came, put into the address bar.
    fn pasted(&mut self, target: u32, property: u32) -> Result<(), String> {
        if property == 0 {
            // No UTF8_STRING from this owner: ask for Latin-1 once.
            if target == self.utf8 {
                let (selection, time) = self.paste_from;
                let (window, p) = (self.window, self.paste_property);
                self.c.convert_selection(window, selection, STRING, p, time)?;
            }
            return Ok(());
        }
        let window = self.window;
        let data = self.c.take_property(window, property, 16384)?;
        let text = if target == STRING {
            let mut t = Vec::with_capacity(data.len());
            let mut k = 0;
            while k < data.len() {
                crate::html::push_utf8(&mut t, data[k] as u32);
                k += 1;
            }
            t
        } else {
            data
        };
        if self.field.is_none() {
            self.field = Some(Field::new(b""));
        }
        self.type_text(&text)
    }
}

/// The server's keyboard map, read once at the start and again when it changes.
fn read_keymap(c: &mut Connection) -> Result<Keymap, String> {
    let (per, syms) = c.keyboard_mapping()?;
    let (mods_per, mods) = c.modifier_mapping()?;
    Ok(Keymap::new(c.min_keycode, per, syms, mods_per, &mods))
}

/// Fills the rectangle from (`x0`, `y0`) to (`x1`, `y1`) of the frame with one color, within its bounds.
fn rect(frame: &mut [u8], width: usize, x0: usize, x1: usize, y0: usize, y1: usize, color: [u8; 3]) {
    let height = if width > 0 { frame.len() / (width * 4) } else { 0 };
    let x1 = if x1 > width { width } else { x1 };
    let y1 = if y1 > height { height } else { y1 };
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let o = (y * width + x) * 4;
            frame[o] = color[2];
            frame[o + 1] = color[1];
            frame[o + 2] = color[0];
            frame[o + 3] = 0;
            x += 1;
        }
        y += 1;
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
    let clipboard = c.intern_atom(b"CLIPBOARD")?;
    let paste_property = c.intern_atom(b"LECTOR_PASTE")?;
    let keymap = read_keymap(&mut c)?;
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
        forward: Vec::new(),
        keymap,
        field: None,
        notice: Vec::new(),
        clipboard,
        paste_property,
        paste_from: (0, 0),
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
        let mut ahead = false;
        let mut again = false;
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
                Event::Key(code, down, time, state) => {
                    let page = b.view() as i32 - 2 * b.page.step() / 3;
                    let sym = b.keymap.keysym(code, state);
                    let ctrl = state & keys::CONTROL != 0;
                    let alt = state & keys::MOD1 != 0;
                    let shift = state & keys::SHIFT != 0;
                    let letter = if sym < 0x80 { (sym as u8).to_ascii_lowercase() } else { 0 };
                    if down {
                        let repeat = last_release.0 == code && last_release.1 == time;
                        armed = 0;
                        if b.field.is_some() {
                            go = b.edit_key(sym, state, time)?;
                        } else if sym == keys::UP || sym == keys::KP_UP {
                            target -= b.page.step();
                        } else if sym == keys::DOWN || sym == keys::KP_DOWN {
                            target += b.page.step();
                        } else if sym == keys::PAGE_UP || sym == keys::KP_PAGE_UP || (sym == 0x20 && shift) {
                            target -= page;
                        } else if sym == keys::PAGE_DOWN || sym == keys::KP_PAGE_DOWN || sym == 0x20 {
                            target += page;
                        } else if (sym == keys::HOME || sym == keys::KP_HOME) && !alt {
                            target = 0;
                        } else if sym == keys::END || sym == keys::KP_END {
                            target = b.max_scroll();
                        } else if (sym == keys::LEFT && alt) || (sym == keys::BACKSPACE && !repeat) {
                            back = true;
                        } else if sym == keys::RIGHT && alt {
                            ahead = true;
                        } else if sym == keys::F5 || (ctrl && letter == b'r') {
                            again = !repeat;
                        } else if sym == keys::F6 || (ctrl && letter == b'l') || (alt && letter == b'd') {
                            b.edit()?;
                        } else if sym == keys::F12 {
                            if !repeat {
                                b.bar = !b.bar;
                                redraw = true;
                            }
                        } else if (sym == keys::ESCAPE || letter == b'q') && !ctrl && !alt && !repeat {
                            armed = code;
                        }
                    } else {
                        last_release = (code, time);
                        if armed != 0 && code == armed {
                            quit_destroys = b.dev.is_some();
                            break;
                        }
                    }
                }
                Event::Button(button, x, y, time) => {
                    let top = b.top() as i32;
                    if y < top && (button == 1 || button == 2) {
                        match b.tool_at(x) {
                            1 => back = button == 1,
                            2 => ahead = button == 1,
                            3 => again = button == 1,
                            4 => {
                                b.edit()?;
                                if button == 2 {
                                    b.paste(PRIMARY, time)?;
                                }
                            }
                            _ => {}
                        }
                    } else {
                        match button {
                            4 => target -= b.page.step(),
                            5 => target += b.page.step(),
                            8 => back = true,
                            9 => ahead = true,
                            1 => {
                                if b.field.is_some() {
                                    b.field = None;
                                    b.notice.clear();
                                    b.draw_top()?;
                                }
                                let inside = y >= top && ((y - top) as usize) < b.view();
                                let n = if inside { b.page.link_at(x, y - top + b.scroll) } else { 0 };
                                if n > 0 && n <= b.page.urls.len() && !b.page.urls[n - 1].is_empty() {
                                    go = Some(b.page.urls[n - 1].clone());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Event::Selection(_, target_atom, property) => b.pasted(target_atom, property)?,
                Event::Mapping => b.keymap = read_keymap(&mut b.c)?,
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
        if back || ahead || again {
            if back {
                b.back()?;
            } else if ahead {
                b.go_forward()?;
            } else {
                b.reload()?;
            }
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
/// view through the same hit test as a click, goes back and forward again. With LECTOR_BENCH_TYPE=TEXT, it then
/// gives the address bar the keyboard, types TEXT through the same calls as the keys, holds 3 seconds, and opens it
/// as Enter does. No input is faked: the window's id is printed, for `import -window ID` to take its picture.
fn bench_run(b: &mut Browser, bench: usize) -> Result<(), String> {
    eprintln!("lector: window 0x{:x}", b.window);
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
                eprintln!("lector: back in {:.1} ms, at {} again; {} page ahead", ms(&t), b.scroll, b.forward.len());
                std::thread::sleep(std::time::Duration::from_secs(2));
                let t = Instant::now();
                b.go_forward()?;
                b.c.sync()?;
                eprintln!(
                    "lector: forward in {:.1} ms, at {}; {} pages behind, {} ahead",
                    ms(&t),
                    String::from_utf8_lossy(&b.address),
                    b.history.len(),
                    b.forward.len()
                );
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }
    }
    if let Ok(typed) = std::env::var("LECTOR_BENCH_TYPE") {
        b.edit()?;
        let mut i = 0;
        let bytes = typed.as_bytes();
        while i < bytes.len() {
            let (_, len) = crate::html::utf8(bytes, i, bytes.len());
            let step = if len == 0 { 1 } else { len };
            b.type_text(&bytes[i..i + step])?;
            i += step;
        }
        b.c.sync()?;
        eprintln!("lector: typed {:?} into the address bar", typed);
        std::thread::sleep(std::time::Duration::from_secs(3));
        match b.submit()? {
            Some(address) => {
                b.open(address)?;
                b.c.sync()?;
                eprintln!("lector: opened {} from the address bar", String::from_utf8_lossy(&b.address));
            }
            None => {
                b.c.sync()?;
                eprintln!("lector: the address bar says {:?}", String::from_utf8_lossy(&b.notice));
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    Ok(())
}
