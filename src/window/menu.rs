// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The right button's menu: its rows for a link, the page, a tab or the address bar, drawn over the window, and what
//! each row does.
use super::*;

/// What a row of the right button's menu does; 0 is a line between groups.
pub(crate) const DO_BACK: u8 = 1;
pub(crate) const DO_FORWARD: u8 = 2;
pub(crate) const DO_RELOAD: u8 = 3;
pub(crate) const DO_NEW_TAB: u8 = 4;
pub(crate) const DO_LINK_TAB: u8 = 5;
pub(crate) const DO_LINK: u8 = 6;
pub(crate) const DO_COPY_LINK: u8 = 7;
pub(crate) const DO_COPY_ADDRESS: u8 = 8;
pub(crate) const DO_COPY_MARKDOWN: u8 = 9;
pub(crate) const DO_RELOAD_TAB: u8 = 10;
pub(crate) const DO_DUPLICATE: u8 = 11;
pub(crate) const DO_CLOSE_TAB: u8 = 12;
pub(crate) const DO_CLOSE_OTHERS: u8 = 13;
pub(crate) const DO_CLOSE_RIGHT: u8 = 14;
pub(crate) const DO_REOPEN: u8 = 15;
pub(crate) const DO_CUT: u8 = 16;
pub(crate) const DO_COPY: u8 = 17;
pub(crate) const DO_PASTE: u8 = 18;
pub(crate) const DO_PASTE_GO: u8 = 19;
pub(crate) const DO_SELECT_ALL: u8 = 20;
pub(crate) const DO_AGENT: u8 = 21;
pub(crate) const DO_DEBUG: u8 = 22;

pub(crate) fn row(label: &str, action: u8, on: bool) -> (Vec<u8>, u8, bool) {
    (label.as_bytes().to_vec(), action, on)
}

/// The menu that the right button opens, drawn over the window: its corner and width, its rows (label, what it
/// does, whether it can), the row under the pointer (`rows.len()` for none), and what it was opened on.
pub(crate) struct Menu {
    pub(crate) x: usize,
    pub(crate) y: usize,
    pub(crate) w: usize,
    pub(crate) rows: Vec<(Vec<u8>, u8, bool)>,
    pub(crate) hover: usize,
    pub(crate) link: Vec<u8>,
    pub(crate) tab: usize,
}

impl Menu {
    /// Each row's rows of pixels, from and to.
    pub(crate) fn spans(&self, u: f32) -> Vec<(usize, usize)> {
        let mut y = self.y + (0.35 * u) as usize;
        let mut out = Vec::with_capacity(self.rows.len());
        let mut k = 0;
        while k < self.rows.len() {
            let h = if self.rows[k].1 == 0 { (0.7 * u) as usize } else { (1.9 * u) as usize };
            out.push((y, y + h));
            y += h;
            k += 1;
        }
        out
    }

    pub(crate) fn height(&self, u: f32) -> usize {
        let s = self.spans(u);
        let last = if s.is_empty() { self.y } else { s[s.len() - 1].1 };
        last + (0.35 * u) as usize - self.y
    }

    /// The row that can be chosen at (x, y), or `rows.len()`.
    pub(crate) fn row_at(&self, x: i32, y: i32, u: f32) -> usize {
        if x < self.x as i32 || x >= (self.x + self.w) as i32 || y < 0 {
            return self.rows.len();
        }
        let s = self.spans(u);
        let mut k = 0;
        while k < s.len() {
            if (y as usize) >= s[k].0 && (y as usize) < s[k].1 && self.rows[k].1 != 0 && self.rows[k].2 {
                return k;
            }
            k += 1;
        }
        self.rows.len()
    }
}

impl Browser {
    /// The link under (x, y) in the page, if there is one.
    pub(crate) fn link_under(&mut self, x: i32, y: i32) -> Option<Vec<u8>> {
        let top = self.top() as i32;
        if self.web_over_page() {
            // WebKit's view is over the page: lector's own page under it is hidden, and its links are not where the
            // person sees them. A click that came here missed WebKit's window.
            eprintln!("lector: a click at {}, {} came to the window, under WebKit's view; no link of lector's own page is followed", x, y);
            self.say(format!("a click at {}, {} under WebKit's view; ignored", x, y));
            return None;
        }
        let inside = y >= top && ((y - top) as usize) < self.view();
        let n = if inside { self.page.link_at(x, y - top + self.scroll) } else { 0 };
        if n > 0 && n <= self.page.urls.len() && !self.page.urls[n - 1].is_empty() {
            Some(self.page.urls[n - 1].clone())
        } else {
            None
        }
    }

    /// Opens the right button's menu at (x, y), with what fits there: a tab's, the address bar's, or the page's
    /// and a link's.
    pub(crate) fn open_menu(&mut self, x: i32, y: i32) -> Result<(), String> {
        let s = self.strip() as i32;
        let top = self.top() as i32;
        let mut rows: Vec<(Vec<u8>, u8, bool)> = Vec::new();
        let mut link = Vec::new();
        let mut tab = self.current;
        let n = self.tabs.len();
        if y < s {
            let (kind, k) = self.strip_at(x);
            if kind == 1 {
                tab = k;
                rows.push(row("Reload", DO_RELOAD_TAB, true));
                rows.push(row("Duplicate", DO_DUPLICATE, true));
                rows.push(row("", 0, true));
                rows.push(row("Close tab", DO_CLOSE_TAB, true));
                rows.push(row("Close other tabs", DO_CLOSE_OTHERS, n > 1));
                rows.push(row("Close tabs to the right", DO_CLOSE_RIGHT, k + 1 < n));
                rows.push(row("", 0, true));
            }
            rows.push(row("New tab", DO_NEW_TAB, true));
            rows.push(row("Reopen closed tab", DO_REOPEN, !self.closed.is_empty()));
        } else if y < top && self.tool_at(x) == 4 {
            if self.field.is_none() {
                self.edit()?;
            }
            let chosen = match &self.field {
                Some(f) => {
                    let (a, b) = f.selection();
                    a < b
                }
                None => false,
            };
            rows.push(row("Cut", DO_CUT, chosen));
            rows.push(row("Copy", DO_COPY, chosen));
            rows.push(row("Paste", DO_PASTE, true));
            rows.push(row("Paste and go", DO_PASTE_GO, true));
            rows.push(row("", 0, true));
            rows.push(row("Select all", DO_SELECT_ALL, true));
        } else {
            if let Some(url) = self.link_under(x, y) {
                link = url;
                rows.push(row("Open link in new tab", DO_LINK_TAB, true));
                rows.push(row("Open link", DO_LINK, true));
                rows.push(row("Copy link address", DO_COPY_LINK, true));
                rows.push(row("", 0, true));
            }
            rows.push(row("Back", DO_BACK, !self.history.is_empty()));
            rows.push(row("Forward", DO_FORWARD, !self.forward.is_empty()));
            rows.push(row("Reload", DO_RELOAD, !self.address.is_empty()));
            rows.push(row("", 0, true));
            rows.push(row("Copy page address", DO_COPY_ADDRESS, !self.address.is_empty()));
            rows.push(row("Copy page as Markdown", DO_COPY_MARKDOWN, !self.blank));
            rows.push(row("", 0, true));
            rows.push(row(if self.page.raw { "View as a person reads it" } else { "View as an agent reads it" }, DO_AGENT, true));
            rows.push(row(if self.bar { "Close the debug panel" } else { "Debug panel" }, DO_DEBUG, true));
            rows.push(row("", 0, true));
            rows.push(row("New tab", DO_NEW_TAB, true));
            rows.push(row("Reopen closed tab", DO_REOPEN, !self.closed.is_empty()));
        }
        let u = 16.0 * self.scale;
        let size = 0.85 * u;
        let mut wide: f32 = 0.0;
        let mut k = 0;
        while k < rows.len() {
            let text = rows[k].0.clone();
            let at = self.measure(&text, size);
            let w = if at.is_empty() { 0.0 } else { at[at.len() - 1].1 };
            if w > wide {
                wide = w;
            }
            k += 1;
        }
        let hover = rows.len();
        let mut m = Menu { x: 0, y: 0, w: (wide + 2.4 * u) as usize, rows, hover, link, tab };
        let h = m.height(u);
        let bottom = self.height - self.bar_height();
        let x = if x < 0 { 0 } else { x as usize };
        let y = if y < 0 { 0 } else { y as usize };
        m.x = if x + m.w < self.width { x } else if self.width > m.w { self.width - m.w } else { 0 };
        m.y = if y + h < bottom { y } else if bottom > h { bottom - h } else { 0 };
        self.menu = Some(m);
        self.draw_menu()
    }

    /// Draws the menu over what is in the frame, and sends it.
    pub(crate) fn draw_menu(&mut self) -> Result<(), String> {
        let m = match self.menu.take() {
            Some(m) => m,
            None => return Ok(()),
        };
        let u = 16.0 * self.scale;
        let width = self.width;
        let h = m.height(u);
        let x1 = if m.x + m.w < width { m.x + m.w } else { width };
        let y1 = if m.y + h < self.height { m.y + h } else { self.height };
        rect(&mut self.frame, width, m.x, x1, m.y, y1, MENU_EDGE);
        rect(&mut self.frame, width, m.x + 1, x1 - 1, m.y + 1, y1 - 1, MENU_BACK);
        let spans = m.spans(u);
        let size = 0.85 * u;
        let mut k = 0;
        while k < m.rows.len() {
            let (a, b) = spans[k];
            if m.rows[k].1 == 0 {
                let mid = (a + b) / 2;
                rect(&mut self.frame, width, m.x + (0.5 * u) as usize, x1 - (0.5 * u) as usize, mid, mid + 1, TOOL_LINE);
            } else {
                if k == m.hover {
                    rect(&mut self.frame, width, m.x + 1, x1 - 1, a, b, SELECTED);
                }
                let baseline = ((a + b) as f32 / 2.0 + 0.35 * size) as i32;
                let color = if m.rows[k].2 { TOOL_TEXT } else { TOOL_OFF };
                let label = m.rows[k].0.clone();
                self.page.label(&mut self.frame, width, a, b, m.x as f32 + 1.2 * u, baseline, &label, size, color);
            }
            k += 1;
        }
        let y0 = m.y;
        self.menu = Some(m);
        self.put_rows(y0, y1)?;
        Ok(())
    }

    /// Closes the menu and draws again what it covered.
    pub(crate) fn close_menu(&mut self) -> Result<(), String> {
        if self.menu.is_some() {
            self.menu = None;
            self.full()?;
        }
        Ok(())
    }

    /// The pointer moved while the menu is open: the row under it lights up.
    pub(crate) fn menu_hover(&mut self, x: i32, y: i32) -> Result<(), String> {
        let u = 16.0 * self.scale;
        let k = match &self.menu {
            Some(m) => m.row_at(x, y, u),
            None => return Ok(()),
        };
        let changed = match &mut self.menu {
            Some(m) => {
                let c = m.hover != k;
                m.hover = k;
                c
            }
            None => false,
        };
        if changed {
            self.draw_menu()?;
        }
        Ok(())
    }

    /// A click while the menu is open: a row does what it says, anywhere else closes the menu. Whether the page in
    /// front changed.
    pub(crate) fn menu_click(&mut self, x: i32, y: i32, time: u32) -> Result<bool, String> {
        let u = 16.0 * self.scale;
        let chosen = match &self.menu {
            Some(m) => {
                let k = m.row_at(x, y, u);
                if k < m.rows.len() { Some((m.rows[k].1, m.link.clone(), m.tab)) } else { None }
            }
            None => None,
        };
        let any = chosen.is_some();
        self.close_menu()?;
        if let Some((action, link, tab)) = chosen {
            self.act(action, link, tab, time)?;
        }
        Ok(any)
    }

    /// A key while the menu is open: the arrows move along the rows, Enter does the row's, Escape and any other key
    /// close it. Whether the page in front changed.
    pub(crate) fn menu_key(&mut self, sym: u32, time: u32) -> Result<bool, String> {
        let (n, hover, can) = match &self.menu {
            Some(m) => {
                let mut can = Vec::with_capacity(m.rows.len());
                let mut k = 0;
                while k < m.rows.len() {
                    can.push(m.rows[k].1 != 0 && m.rows[k].2);
                    k += 1;
                }
                (m.rows.len(), m.hover, can)
            }
            None => return Ok(false),
        };
        if sym == keys::UP || sym == keys::DOWN || sym == keys::KP_UP || sym == keys::KP_DOWN {
            let down = sym == keys::DOWN || sym == keys::KP_DOWN;
            let mut k = hover;
            let mut tries = 0;
            while tries < n {
                k = if down { if k + 1 >= n { 0 } else { k + 1 } } else if k == 0 || k >= n { n - 1 } else { k - 1 };
                if can[k] {
                    break;
                }
                tries += 1;
            }
            if tries < n {
                if let Some(m) = &mut self.menu {
                    m.hover = k;
                }
                self.draw_menu()?;
            }
            return Ok(false);
        }
        let chosen = if (sym == keys::RETURN || sym == keys::KP_ENTER) && hover < n {
            match &self.menu {
                Some(m) => Some((m.rows[hover].1, m.link.clone(), m.tab)),
                None => None,
            }
        } else {
            None
        };
        self.close_menu()?;
        if let Some((action, link, tab)) = chosen {
            self.act(action, link, tab, time)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Does what a menu's row says.
    pub(crate) fn act(&mut self, action: u8, link: Vec<u8>, tab: usize, time: u32) -> Result<(), String> {
        let clipboard = self.clipboard;
        match action {
            DO_BACK => self.back(),
            DO_FORWARD => self.go_forward(),
            DO_RELOAD => self.reload(),
            DO_NEW_TAB => self.new_tab(),
            DO_LINK_TAB => self.open_tab(link, false),
            DO_LINK => self.open(link),
            DO_COPY_LINK => self.copy(clipboard, link, time),
            DO_COPY_ADDRESS => {
                let a = self.address.clone();
                self.copy(clipboard, a, time)
            }
            DO_COPY_MARKDOWN => {
                let md = self.page.source().to_vec();
                self.copy(clipboard, md, time)
            }
            DO_AGENT => {
                let agent = !self.page.raw;
                self.set_agent(agent)
            }
            DO_DEBUG => {
                self.bar = !self.bar;
                self.full()
            }
            DO_RELOAD_TAB => self.reload_tab(tab),
            DO_DUPLICATE => self.duplicate(tab),
            DO_CLOSE_TAB => self.close_tab(tab),
            DO_CLOSE_OTHERS => self.close_many(tab, true),
            DO_CLOSE_RIGHT => self.close_many(tab, false),
            DO_REOPEN => self.reopen(),
            DO_CUT => self.copy_field(true, time),
            DO_COPY => self.copy_field(false, time),
            DO_PASTE => self.paste(clipboard, time),
            DO_PASTE_GO => {
                self.paste_go = true;
                self.paste(clipboard, time)
            }
            DO_SELECT_ALL => {
                if let Some(f) = &mut self.field {
                    f.select_all();
                }
                self.draw_top()
            }
            _ => Ok(()),
        }
    }
}
