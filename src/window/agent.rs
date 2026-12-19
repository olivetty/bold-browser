// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The two views of a page: as a person reads it, laid out, and as an agent reads it, the Markdown that `lector URL`
//! prints and MCP's `read` returns, as it is (text.rs's raw layout). The switch at the toolbar's right, Ctrl + U
//! (Chrome's key for a page's source) or the page's menu changes it; the view holds for every tab until changed.
use super::*;

impl Browser {
    /// The switch at the toolbar's right: left, the middle where its halves meet, right, top, bottom.
    pub(crate) fn switch_box(&self) -> (usize, usize, usize, usize, usize) {
        let u = 16.0 * self.scale;
        let half = (4.4 * u) as usize;
        let edge = (0.5 * u) as usize;
        let x1 = if self.width > edge + 2 * half { self.width - edge } else { 2 * half };
        let x0 = x1 - 2 * half;
        let top = self.top();
        let y0 = self.strip() + (0.4 * u) as usize;
        let y1 = if top > y0 + (0.4 * u) as usize + 1 { top - (0.4 * u) as usize } else { y0 + 1 };
        (x0, x0 + half, x1, y0, y1)
    }

    pub(crate) fn draw_switch(&mut self) {
        let (x0, mid, x1, y0, y1) = self.switch_box();
        if y1 < y0 + 3 || self.frame.len() != self.width * self.height * 4 {
            return;
        }
        let width = self.width;
        let agent = self.page.raw;
        rect(&mut self.frame, width, x0, x1, y0, y1, FIELD_EDGE);
        rect(&mut self.frame, width, x0 + 1, mid, y0 + 1, y1 - 1, if agent { FIELD_BACK } else { SELECTED });
        rect(&mut self.frame, width, mid, x1 - 1, y0 + 1, y1 - 1, if agent { SELECTED } else { FIELD_BACK });
        let size = 0.8 * 16.0 * self.scale;
        let baseline = ((y0 + y1) as f32 / 2.0 + 0.35 * size) as i32;
        let halves: [(&[u8], usize, usize, bool); 2] = [(b"Human", x0, mid, !agent), (b"Agent", mid, x1, agent)];
        let mut k = 0;
        while k < 2 {
            let (label, a, z, on) = halves[k];
            let at = self.measure(label, size);
            let wide = if at.is_empty() { 0.0 } else { at[at.len() - 1].1 };
            let x = a as f32 + ((z - a) as f32 - wide) / 2.0;
            self.page.label(&mut self.frame, width, y0, y1, x, baseline, label, size, if on { TOOL_TEXT } else { TOOL_OFF });
            k += 1;
        }
    }

    /// Shows the page as an agent reads it, or as a person does, at about the same place in it.
    pub(crate) fn set_agent(&mut self, agent: bool) -> Result<(), String> {
        if self.page.raw == agent {
            return Ok(());
        }
        let old = self.page.height;
        let fraction = if old > 0 { self.scroll as f64 / old as f64 } else { 0.0 };
        self.page.raw = agent;
        let lay = Instant::now();
        let width = self.width;
        self.page.layout(width);
        self.layout_ms = ms(&lay);
        self.scroll = (fraction * self.page.height as f64) as i32;
        let most = self.max_scroll();
        if self.scroll > most {
            self.scroll = most;
        }
        self.say(format!("view: {}", if agent { "as an agent reads the page" } else { "as a person reads the page" }));
        self.show_title()?;
        self.full()
    }
}
