// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The debug panel, as Chrome's DevTools docked at the bottom (developer.chrome.com/docs/devtools): F12, Ctrl +
//! Shift + I or the page's menu opens and closes it. Its first three lines are the window's measurements (frames,
//! memory, the build loop's news); below them, one section at a time, chosen by a click on its name: Network (each
//! page that came, newest first), Console (what went wrong, and the build loop's news), Tabs (each tab and what it
//! holds) and Agent (what an agent gets of the page in front). The wheel over the panel scrolls it.
use super::*;

pub(crate) const SECTIONS: [&str; 4] = ["Network", "Console", "Tabs", "Agent"];

/// The width of a section's name in the panel, in units of 16 px times the scale.
const SECTION: usize = 6;

const DIM: [u8; 3] = [146, 146, 140];
const PANEL_LINE: [u8; 3] = [64, 67, 74];

/// A page that came: when (seconds since the window opened), how long it took, how much Markdown, and what went
/// wrong.
pub(crate) struct Net {
    pub(crate) at: f64,
    pub(crate) ms: f64,
    pub(crate) bytes: usize,
    pub(crate) failed: bool,
    pub(crate) asked: Vec<u8>,
    pub(crate) note: String,
}

/// `s` with spaces before it, `n` characters in all.
fn right(s: String, n: usize) -> String {
    let mut out = String::new();
    let mut k = s.chars().count();
    while k < n {
        out.push(' ');
        k += 1;
    }
    out.push_str(&s);
    out
}

impl Browser {
    /// A line for the Console section.
    pub(crate) fn say(&mut self, text: String) {
        let at = self.born.elapsed().as_secs_f64();
        self.console.push((at, text.into_bytes()));
        if self.console.len() > 500 {
            self.console.remove(0);
        }
    }

    /// The panel's rows below its three lines, the sections' names and then the shown section's rows: with the
    /// three lines, about 40% of the window. None while the panel is closed.
    pub(crate) fn panel_rows(&self) -> usize {
        if !self.bar {
            return 0;
        }
        let line = 1.5 * self.bar_size();
        let rows = (0.4 * self.height as f32 / line) as usize;
        if rows > 5 { rows - 3 } else { 0 }
    }

    /// The shown section's rows, newest first where that matters.
    pub(crate) fn panel_lines(&self) -> Vec<Vec<u8>> {
        let mut out: Vec<Vec<u8>> = Vec::new();
        if self.panel == 0 {
            let failed = self.net.iter().filter(|n| n.failed).count();
            let loading = self.tabs.iter().filter(|t| t.loading != 0).count();
            out.push(format!("{} pages came, {} failed; {} loading; {} threads started", self.net.len(), failed, loading, self.loader.threads).into_bytes());
            out.push(b"     came       took   Markdown  address".to_vec());
            let mut k = self.net.len();
            while k > 0 {
                k -= 1;
                let n = &self.net[k];
                let what = if n.failed {
                    String::from("failed")
                } else if n.bytes < 1024 {
                    format!("{} B", n.bytes)
                } else {
                    format!("{} KB", (n.bytes + 512) / 1024)
                };
                let mut line = format!("{} {} {}  ", right(format!("{:.1} s", n.at), 9), right(format!("{:.0} ms", n.ms), 10), right(what, 9)).into_bytes();
                line.extend_from_slice(&n.asked);
                if !n.note.is_empty() {
                    line.extend_from_slice(b"   ");
                    line.extend_from_slice(n.note.as_bytes());
                }
                out.push(line);
            }
        } else if self.panel == 1 {
            if self.console.is_empty() {
                out.push(b"Nothing to say yet: failed pages, error statuses and the build loop's news come here.".to_vec());
            }
            let mut k = self.console.len();
            while k > 0 {
                k -= 1;
                let mut line = right(format!("{:.1} s", self.console[k].0), 9).into_bytes();
                line.extend_from_slice(b"  ");
                line.extend_from_slice(&self.console[k].1);
                out.push(line);
            }
        } else if self.panel == 2 {
            let mut held = 0;
            let mut k = 0;
            while k < self.tabs.len() {
                held += if k == self.current { self.page.source().len() } else { self.tabs[k].source.len() };
                k += 1;
            }
            let kept = match &self.keep {
                Some(dir) => format!("kept in {}", dir),
                None => String::from("not kept"),
            };
            out.push(format!("{} tabs hold {} KB of Markdown; memory {:.1} MB; {}", self.tabs.len(), (held + 512) / 1024, memory_kb(b"VmRSS:") as f64 / 1024.0, kept).into_bytes());
            k = 0;
            while k < self.tabs.len() {
                let t = &self.tabs[k];
                let size = if k == self.current { self.page.source().len() } else { t.source.len() };
                let state = if t.loading != 0 { "loading" } else if t.failed { "failed" } else { "" };
                let mark = if k == self.current { ">" } else { " " };
                let mut line = format!("{}{} {} {}  ", mark, right(format!("{}", k + 1), 4), right(format!("{} KB", (size + 512) / 1024), 8), right(String::from(state), 7)).into_bytes();
                line.extend_from_slice(&t.title);
                line.extend_from_slice(b"   ");
                let a = if k == self.current { &self.address } else if t.address.is_empty() { &t.asked } else { &t.address };
                line.extend_from_slice(a);
                out.push(line);
                k += 1;
            }
        } else {
            let src = self.page.source();
            let (mut lines, mut words, mut headings, mut links, mut fences) = (0, 0, 0, 0, 0);
            let mut word = false;
            let mut start = true;
            let mut i = 0;
            while i < src.len() {
                let c = src[i];
                if start {
                    lines += 1;
                    if c == b'#' {
                        headings += 1;
                    }
                    if c == b'[' && i + 1 < src.len() && src[i + 1].is_ascii_digit() {
                        let mut j = i + 1;
                        while j < src.len() && src[j].is_ascii_digit() {
                            j += 1;
                        }
                        if j + 1 < src.len() && src[j] == b']' && src[j + 1] == b':' {
                            links += 1;
                        }
                    }
                    if src[i..].starts_with(b"```") {
                        fences += 1;
                    }
                }
                start = c == b'\n';
                let space = c == b' ' || c == b'\n' || c == b'\t';
                if !space && !word {
                    words += 1;
                }
                word = !space;
                i += 1;
            }
            let n = src.len();
            let shown = if self.page.raw { "shown in place of the page" } else { "Ctrl + U shows it in place of the page" };
            out.push(b"What an agent gets: the Markdown of `lector URL` and MCP's `read`".to_vec());
            let mut line = b"  address  ".to_vec();
            line.extend_from_slice(&self.address);
            out.push(line);
            out.push(format!("  size     {} bytes, about {} tokens (bytes / 4, a rule of thumb)", n, (n + 2) / 4).into_bytes());
            out.push(format!("  holds    {} lines, {} words, {} headings, {} links, {} code blocks", lines, words, headings, links, fences / 2).into_bytes());
            out.push(format!("  view     {}", shown).into_bytes());
        }
        out
    }

    /// Draws the sections' names and the shown section's rows, below the panel's three lines; `top` is the panel's
    /// first row, and the rest as draw_bar measures them.
    pub(crate) fn draw_panel(&mut self, top: usize, pad: f32, line: f32, size: f32, x: f32) {
        let rows = self.panel_rows();
        if rows < 2 {
            return;
        }
        let (width, height) = (self.width, self.height);
        let u = 16.0 * self.scale;
        let base = |k: usize| -> i32 { (top as f32 + pad + line * (k as f32) + 1.1 * size) as i32 };
        let rule = (top as f32 + pad + 3.0 * line + 0.15 * line) as usize;
        if rule + 1 < height {
            text::fill(&mut self.frame, width, rule, rule + 1, PANEL_LINE);
        }
        let mut k = 0;
        while k < SECTIONS.len() {
            let color = if k == self.panel { BAR_GOOD } else { DIM };
            self.page.label(&mut self.frame, width, top, height, x + k as f32 * SECTION as f32 * u, base(3), SECTIONS[k].as_bytes(), size, color);
            k += 1;
        }
        let hint = b"click a name; the wheel scrolls";
        self.page.label(&mut self.frame, width, top, height, x + SECTIONS.len() as f32 * SECTION as f32 * u, base(3), hint, size, DIM);
        let all = self.panel_lines();
        let shown = rows - 1;
        if self.panel_scroll + shown > all.len() {
            self.panel_scroll = if all.len() > shown { all.len() - shown } else { 0 };
        }
        let mut r = 0;
        while r < shown && self.panel_scroll + r < all.len() {
            self.page.label(&mut self.frame, width, top, height, x, base(4 + r), &all[self.panel_scroll + r], size, BAR_TEXT);
            r += 1;
        }
    }

    /// A click in the panel: on a section's name, shows that section.
    pub(crate) fn panel_click(&mut self, x: i32, y: i32) -> Result<(), String> {
        let h = self.bar_height();
        if h == 0 || y < (self.height - h) as i32 {
            return Ok(());
        }
        let line = 1.5 * self.bar_size();
        let u = 16.0 * self.scale;
        let row = ((y as f32 - (self.height - h) as f32 - 0.3 * u) / line) as i32;
        let x0 = 0.75 * u;
        let k = ((x as f32 - x0) / (SECTION as f32 * u)) as i32;
        if row == 3 && x as f32 >= x0 && k >= 0 && (k as usize) < SECTIONS.len() {
            self.panel = k as usize;
            self.panel_scroll = 0;
            self.draw_bar()?;
        }
        Ok(())
    }

    /// Scrolls the panel's rows by `by`.
    pub(crate) fn scroll_panel(&mut self, by: i32) -> Result<(), String> {
        let n = self.panel_lines().len() as i32;
        let shown = self.panel_rows() as i32 - 1;
        let most = if n > shown { n - shown } else { 0 };
        let mut s = self.panel_scroll as i32 + by;
        if s > most {
            s = most;
        }
        if s < 0 {
            s = 0;
        }
        self.panel_scroll = s as usize;
        self.draw_bar()
    }
}
