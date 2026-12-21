// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! What the window shows: the title, the geometry of the bars, the top bar, the page's frame, scrolling, and the
//! page in front with its history (back and forward).
use super::*;

impl Browser {
    pub(crate) fn title(&mut self, text: &[u8]) -> Result<(), String> {
        let mut t = text.to_vec();
        t.extend_from_slice(" \u{2014} lector".as_bytes());
        if self.dev.is_some() {
            t.extend_from_slice(" (development)".as_bytes());
        }
        if self.page.raw {
            let n = self.page.source().len();
            t.extend_from_slice(format!(" (agent view: {} KB, about {} tokens)", (n + 512) / 1024, (n + 2) / 4).as_bytes());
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

    pub(crate) fn show_title(&mut self) -> Result<(), String> {
        if self.tabs[self.current].loading != 0 {
            return self.title("Loading\u{2026}".as_bytes());
        }
        let t = if self.page.title.is_empty() { self.address.clone() } else { self.page.title.clone() };
        if t.is_empty() {
            self.title(b"Welcome")
        } else {
            self.title(&t)
        }
    }

    pub(crate) fn row_bytes(&self) -> usize {
        self.width * 4
    }

    pub(crate) fn bar_size(&self) -> f32 {
        0.72 * 16.0 * self.scale
    }

    pub(crate) fn bar_height(&self) -> usize {
        // The panel's three lines and its sections while it is open (debug.rs); in development, the three lines
        // anyway, for the build loop's news.
        if !self.bar && self.dev.is_none() {
            return 0;
        }
        let h = ((3 + self.panel_rows()) as f32 * 1.5 * self.bar_size() + 0.6 * 16.0 * self.scale) as usize;
        if h + 1 < self.height { h } else { 0 }
    }

    /// The height of the tab strip, at the very top.
    pub(crate) fn strip(&self) -> usize {
        let s = (2.2 * 16.0 * self.scale) as usize;
        let h = (2.5 * 16.0 * self.scale) as usize;
        if s + h + self.bar_height() + 1 < self.height { s } else { 0 }
    }

    /// The height of what is above the page: the tab strip, then the bar with back, forward, reload and the
    /// address.
    pub(crate) fn top(&self) -> usize {
        let h = (2.5 * 16.0 * self.scale) as usize;
        if h + self.bar_height() + 1 < self.height { self.strip() + h } else { 0 }
    }

    /// The rows that show the page: the window between the two bars.
    pub(crate) fn view(&self) -> usize {
        let used = self.top() + self.bar_height();
        if used < self.height { self.height - used } else { 0 }
    }

    /// Where the address box is: x from, x to, y from, y to.
    pub(crate) fn field_box(&self) -> (usize, usize, usize, usize) {
        let u = 16.0 * self.scale;
        let top = self.top();
        let x0 = (0.5 * u + 6.0 * u + 0.4 * u) as usize;
        // The field ends before the switch of views (agent.rs).
        let (switch, _, _, _, _) = self.switch_box();
        let end = if switch > (0.5 * u) as usize { switch - (0.5 * u) as usize } else { 0 };
        let x1 = if end > x0 + 1 { end } else { x0 + 1 };
        let y0 = self.strip() + (0.4 * u) as usize;
        let y1 = if top > y0 + (0.4 * u) as usize + 1 { top - (0.4 * u) as usize } else { y0 + 1 };
        (x0, x1, y0, y1)
    }

    /// What is under `x` in the top bar: 1 back, 2 forward, 3 reload, 4 the address, 0 nothing.
    pub(crate) fn tool_at(&self, x: i32) -> u8 {
        let u = 16.0 * self.scale;
        let x = x as f32;
        let k = (x - 0.5 * u) / (2.0 * u);
        if x >= 0.5 * u && k < 3.0 {
            return 1 + k as u8;
        }
        let (x0, x1, _, _) = self.field_box();
        if x >= x0 as f32 && x < x1 as f32 {
            return 4;
        }
        let (a, m, z, _, _) = self.switch_box();
        if x >= a as f32 && x < m as f32 {
            5
        } else if x >= m as f32 && x < z as f32 {
            6
        } else {
            0
        }
    }

    /// How wide `text` is in the bar's monospaced font at `size`, and where each character starts.
    pub(crate) fn measure(&mut self, text: &[u8], size: f32) -> Vec<(usize, f32)> {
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
    pub(crate) fn draw_top(&mut self) -> Result<(), String> {
        let top = self.top();
        if top == 0 || self.frame.len() != self.width * self.height * 4 {
            return Ok(());
        }
        let width = self.width;
        let u = 16.0 * self.scale;
        let s = self.strip();
        self.paint_strip();
        text::fill(&mut self.frame, width, s, top, TOOL_BACK);
        text::fill(&mut self.frame, width, top - 1, top, TOOL_LINE);
        let glyph = 1.2 * u;
        let base = ((s + top) as f32 / 2.0 + 0.35 * glyph) as i32;
        let loading = self.tabs[self.current].loading != 0;
        // While the page in front loads, reload is stop, as in Chrome.
        let buttons: [(&str, bool); 3] = [
            ("\u{2190}", !self.history.is_empty()),
            ("\u{2192}", !self.forward.is_empty()),
            (if loading { "\u{00d7}" } else { "\u{21bb}" }, loading || !self.address.is_empty()),
        ];
        let mut k = 0;
        while k < 3 {
            let w = self.measure(buttons[k].0.as_bytes(), glyph);
            let wide = if w.is_empty() { 0.0 } else { w[w.len() - 1].1 };
            let x = 0.5 * u + 2.0 * u * k as f32 + (2.0 * u - wide) / 2.0;
            let color = if buttons[k].1 { TOOL_TEXT } else { TOOL_OFF };
            self.page.label(&mut self.frame, width, s, top, x, base, buttons[k].0.as_bytes(), glyph, color);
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
            None => {
                if loading { self.tabs[self.current].asked.clone() } else { self.address.clone() }
            }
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
        self.draw_switch();
        self.put_rows(0, top)?;
        if self.menu.is_some() {
            self.draw_menu()?;
        }
        Ok(())
    }

    pub(crate) fn put_rows(&mut self, y0: usize, y1: usize) -> Result<usize, String> {
        if y1 <= y0 {
            return Ok(0);
        }
        let row = self.row_bytes();
        let (window, gc, width) = (self.window, self.gc, self.width);
        self.c.put_image(window, gc, 0, y0, width, y1 - y0, &self.frame[y0 * row..y1 * row])?;
        Ok((y1 - y0) * row)
    }

    pub(crate) fn max_scroll(&self) -> i32 {
        let m = self.page.height - self.view() as i32;
        if m > 0 { m } else { 0 }
    }

    /// Draws the bar of measurements into the frame, and sends it.
    pub(crate) fn draw_bar(&mut self) -> Result<(), String> {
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

        let f12 = if self.bar { "F12 closes" } else { "F12 opens the panel" };
        let mut third: Vec<u8> = Vec::new();
        let mut color = BAR_TEXT;
        let words = lines(&self.status);
        let state: Vec<u8> = if words.is_empty() { Vec::new() } else { words[0].clone() };
        if self.dev.is_none() {
            third.extend_from_slice(format!("fps: what the work allows   first frame {:.0} ms   {}", self.started_ms, f12).as_bytes());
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
                format!("build {} ok in {} s   took the window over in {:.0} ms   {}", count, seconds, self.started_ms, f12).as_bytes(),
            );
            color = BAR_GOOD;
        } else {
            third.extend_from_slice(format!("waiting for the build loop   first frame {:.0} ms   {}", self.started_ms, f12).as_bytes());
        }
        self.page.label(&mut self.frame, width, top, height, x, base(2), &third, size, color);
        self.draw_panel(top, pad, line, size, x);
        self.put_rows(top, height)?;
        Ok(())
    }

    pub(crate) fn full(&mut self) -> Result<(), String> {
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
        self.web_place()?;
        self.draw_bar()
    }

    /// Moves the page to `target`: the page's rows are copied within the window and only the new strip is drawn
    /// and sent. The bar below them stays.
    pub(crate) fn scroll_to(&mut self, target: i32) -> Result<(), String> {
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

    /// What runs twice a second and when the window is idle: the bar's numbers, the build loop's news, and the
    /// place kept for the next build.
    pub(crate) fn tick(&mut self) -> Result<(), String> {
        let since = self.tick.elapsed().as_secs_f64();
        let mut changed = false;
        if let Some(dir) = self.dev.clone() {
            let now = std::fs::read(format!("{}/status", dir)).unwrap_or_default();
            if now != self.status {
                let all = lines(&now);
                self.message = if all.len() > 1 { all[1..].to_vec() } else { Vec::new() };
                let mut said = String::from("build loop:");
                let mut k = 0;
                while k < all.len() {
                    said.push_str("  ");
                    said.push_str(&String::from_utf8_lossy(&all[k]));
                    k += 1;
                }
                self.say(said);
                self.status = now;
                changed = true;
            }
        }
        if self.keep.is_some() {
            self.keep_place();
            self.keep_tabs();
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

    /// The page as it is now, to keep in the history.
    pub(crate) fn here(&self) -> Visit {
        Visit { address: self.address.clone(), source: self.page.source().to_vec(), scroll: self.scroll }
    }

    /// Shows a page: lays it out, draws it at `scroll` (or as near as the page allows) and keeps it for the next
    /// build.
    pub(crate) fn show(&mut self, address: Vec<u8>, source: Vec<u8>, scroll: i32) -> Result<(), String> {
        self.address = address;
        self.field = None;
        self.menu = None;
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

    /// Draws `text` from `x`, as much as fits in `room`, with "…" where it is cut.
    pub(crate) fn fit_label(&mut self, text: &[u8], x: f32, room: f32, y0: usize, y1: usize, baseline: i32, size: f32, color: [u8; 3]) {
        let at = self.measure(text, size);
        let total = if at.is_empty() { 0.0 } else { at[at.len() - 1].1 };
        let width = self.width;
        if total <= room {
            self.page.label(&mut self.frame, width, y0, y1, x, baseline, text, size, color);
            return;
        }
        let ellipsis = "\u{2026}".as_bytes();
        let e = self.measure(ellipsis, size);
        let ew = if e.is_empty() { 0.0 } else { e[e.len() - 1].1 };
        let mut k = 0;
        while k + 1 < at.len() && at[k + 1].1 <= room - ew {
            k += 1;
        }
        let (cut, end) = at[k];
        self.page.label(&mut self.frame, width, y0, y1, x, baseline, &text[..cut], size, color);
        self.page.label(&mut self.frame, width, y0, y1, x + end, baseline, ellipsis, size, color);
    }

    pub(crate) fn back(&mut self) -> Result<(), String> {
        if self.web_shows() {
            return self.web_command(b"back");
        }
        let visit = match self.history.pop() {
            Some(v) => v,
            None => return Ok(()),
        };
        let left = self.here();
        self.forward.push(left);
        self.show(visit.address, visit.source, visit.scroll)
    }

    pub(crate) fn go_forward(&mut self) -> Result<(), String> {
        if self.web_shows() {
            return self.web_command(b"forward");
        }
        let visit = match self.forward.pop() {
            Some(v) => v,
            None => return Ok(()),
        };
        let left = self.here();
        self.history.push(left);
        self.show(visit.address, visit.source, visit.scroll)
    }
}
