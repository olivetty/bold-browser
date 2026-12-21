// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! Tabs: the tab in front and the others (park and unpark), opening, closing and reopening them, the strip that
//! shows them, and the list of tabs kept across builds in development.
use super::*;

/// A tab. The one in front keeps its page, place and history in the Browser itself, laid out; the others keep
/// theirs here, as Markdown. `park` and `unpark` move them across.
pub(crate) struct Tab {
    pub(crate) address: Vec<u8>,
    pub(crate) source: Vec<u8>,
    pub(crate) scroll: i32,
    pub(crate) history: Vec<Visit>,
    pub(crate) forward: Vec<Visit>,
    /// What the strip shows: the page's title, or the address's host while there is none.
    pub(crate) title: Vec<u8>,
    /// The load under way (its job's number, 0 for none), the address asked for, and whether it replaces the page
    /// in place (a reload) or is a visit that puts the page before it into the history.
    pub(crate) loading: u64,
    pub(crate) asked: Vec<u8>,
    pub(crate) reloading: bool,
    pub(crate) failed: bool,
    /// The tab's number for lector-web (0 before it has one), and the address of the page whose HTML it gave last.
    pub(crate) web: u64,
    pub(crate) web_uri: Vec<u8>,
    /// The address the helper was asked to read (lector's reader), and whether the load under way is its page.
    pub(crate) read: Vec<u8>,
    pub(crate) web_job: bool,
}

impl Tab {
    pub(crate) fn new() -> Tab {
        Tab {
            address: Vec::new(),
            source: Vec::new(),
            scroll: 0,
            history: Vec::new(),
            forward: Vec::new(),
            title: Vec::new(),
            loading: 0,
            asked: Vec::new(),
            reloading: false,
            failed: false,
            web: 0,
            web_uri: Vec::new(),
            read: Vec::new(),
            web_job: false,
        }
    }
}

/// A page's title for its tab: the `Title:` line of lector's header, else the first heading, else the host.
pub(crate) fn title_of(source: &[u8], address: &[u8]) -> Vec<u8> {
    let mut i = 0;
    let mut n = 0;
    while i < source.len() && n < 40 {
        let mut j = i;
        while j < source.len() && source[j] != b'\n' {
            j += 1;
        }
        let line = &source[i..j];
        if line.len() > 7 && line.starts_with(b"Title: ") {
            return line[7..].to_vec();
        }
        if line.len() > 2 && line.starts_with(b"# ") {
            return line[2..].to_vec();
        }
        i = j + 1;
        n += 1;
    }
    host_of(address)
}

/// The host of an address, or the address itself when it has none.
pub(crate) fn host_of(address: &[u8]) -> Vec<u8> {
    let mut i = 0;
    let mut k = 0;
    while k + 3 <= address.len() {
        if &address[k..k + 3] == b"://" {
            i = k + 3;
            break;
        }
        k += 1;
    }
    let mut j = i;
    while j < address.len() && address[j] != b'/' && address[j] != b'?' && address[j] != b'#' {
        j += 1;
    }
    address[i..j].to_vec()
}

/// What a tab that has not loaded yet shows when it comes to the front.
pub(crate) fn placeholder(asked: &[u8]) -> Vec<u8> {
    let mut s = b"# Loading\xe2\x80\xa6\n\n".to_vec();
    s.extend_from_slice(asked);
    s.push(b'\n');
    s
}

/// The addresses of a list: one a line, the last word of each (so `kind<TAB>address` lines work), `#` for notes.
pub fn read_list(path: &str) -> Result<Vec<Vec<u8>>, String> {
    let all = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return Err(format!("cannot read {}: {}", path, e)),
    };
    let mut out = Vec::new();
    let every = lines(&all);
    let mut k = 0;
    while k < every.len() {
        let line = &every[k];
        let mut end = line.len();
        while end > 0 && (line[end - 1] == b' ' || line[end - 1] == b'\t' || line[end - 1] == b'\r') {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && line[start - 1] != b' ' && line[start - 1] != b'\t' {
            start -= 1;
        }
        if end > start && line[0] != b'#' {
            out.push(line[start..end].to_vec());
        }
        k += 1;
    }
    Ok(out)
}

impl Browser {
    /// Puts the tab in front away: its page, place and history go back into `tabs`.
    pub(crate) fn park(&mut self) {
        let source = if self.blank { Vec::new() } else { self.page.source().to_vec() };
        let address = std::mem::replace(&mut self.address, Vec::new());
        let history = std::mem::replace(&mut self.history, Vec::new());
        let forward = std::mem::replace(&mut self.forward, Vec::new());
        let k = self.current;
        self.tabs[k].address = address;
        self.tabs[k].source = source;
        self.tabs[k].scroll = self.scroll;
        self.tabs[k].history = history;
        self.tabs[k].forward = forward;
    }

    /// Brings tab `k` to the front and lays it out; the tab in front before must have been parked.
    pub(crate) fn unpark(&mut self, k: usize) -> Result<(), String> {
        self.current = k;
        self.opened = 0;
        let address = std::mem::replace(&mut self.tabs[k].address, Vec::new());
        let source = std::mem::replace(&mut self.tabs[k].source, Vec::new());
        self.history = std::mem::replace(&mut self.tabs[k].history, Vec::new());
        self.forward = std::mem::replace(&mut self.tabs[k].forward, Vec::new());
        let scroll = self.tabs[k].scroll;
        self.blank = source.is_empty();
        let source = if self.blank { placeholder(&self.tabs[k].asked) } else { source };
        self.reveal();
        self.show(address, source, scroll)
    }

    /// Brings tab `k` to the front.
    pub(crate) fn switch(&mut self, k: usize) -> Result<(), String> {
        if k >= self.tabs.len() || k == self.current {
            return Ok(());
        }
        self.park();
        self.unpark(k)
    }

    /// The next tab (1) or the one before (-1), round the ends as Ctrl + Tab goes.
    pub(crate) fn step_tab(&mut self, by: i32) -> Result<(), String> {
        let n = self.tabs.len();
        let k = if by > 0 { (self.current + 1) % n } else { (self.current + n - 1) % n };
        self.switch(k)
    }

    /// A new tab at the end with the welcome page, in front, its address bar taking the keys (Ctrl + T).
    pub(crate) fn new_tab(&mut self) -> Result<(), String> {
        let mut t = Tab::new();
        t.source = WELCOME.as_bytes().to_vec();
        self.tabs.push(t);
        let k = self.tabs.len() - 1;
        self.switch(k)?;
        self.edit()
    }

    /// Opens `address` in a new tab beside this one, after those opened from it (a middle click or Ctrl + click
    /// on a link), in front or behind.
    pub(crate) fn open_tab(&mut self, address: Vec<u8>, front: bool) -> Result<(), String> {
        if !(address.starts_with(b"http://") || address.starts_with(b"https://")) {
            return Ok(());
        }
        let mut t = Tab::new();
        t.title = host_of(&address);
        t.asked = address.clone();
        t.loading = self.loader.load(address);
        let at = if self.current + 1 + self.opened < self.tabs.len() { self.current + 1 + self.opened } else { self.tabs.len() };
        self.tabs.insert(at, t);
        if front {
            self.switch(at)
        } else {
            self.opened += 1;
            self.draw_top()
        }
    }

    /// Opens `address` in a new tab at the end, behind (a list of tabs).
    pub(crate) fn append_tab(&mut self, address: Vec<u8>) {
        let at = self.tabs.len();
        self.add_tab(at, address);
    }

    /// Opens `address` in a new tab at `at`, behind; `-` is a new tab with the welcome page.
    pub(crate) fn add_tab(&mut self, at: usize, address: Vec<u8>) {
        let mut t = Tab::new();
        if address == b"-" {
            t.source = WELCOME.as_bytes().to_vec();
            t.title = b"lector".to_vec();
        } else {
            t.title = host_of(&address);
            t.asked = address.clone();
            t.loading = self.loader.load(address);
        }
        let at = if at < self.tabs.len() { at } else { self.tabs.len() };
        self.tabs.insert(at, t);
        if at <= self.current && self.tabs.len() > 1 {
            self.current += 1;
        }
    }

    /// Loads tab `k` again.
    pub(crate) fn reload_tab(&mut self, k: usize) -> Result<(), String> {
        if k == self.current {
            return self.reload();
        }
        if k >= self.tabs.len() || self.tabs[k].address.is_empty() {
            return Ok(());
        }
        let address = self.tabs[k].address.clone();
        self.tabs[k].loading = self.loader.load(address.clone());
        self.tabs[k].asked = address;
        self.tabs[k].reloading = true;
        self.draw_top()
    }

    /// A copy of tab `k`, with its history, beside it and in front.
    pub(crate) fn duplicate(&mut self, k: usize) -> Result<(), String> {
        if k >= self.tabs.len() {
            return Ok(());
        }
        if k == self.current {
            self.park();
        }
        let mut t = Tab::new();
        t.address = self.tabs[k].address.clone();
        t.source = self.tabs[k].source.clone();
        t.scroll = self.tabs[k].scroll;
        t.title = self.tabs[k].title.clone();
        t.asked = self.tabs[k].asked.clone();
        let mut i = 0;
        while i < self.tabs[k].history.len() {
            let v = &self.tabs[k].history[i];
            t.history.push(Visit { address: v.address.clone(), source: v.source.clone(), scroll: v.scroll });
            i += 1;
        }
        if t.source.is_empty() && !t.asked.is_empty() {
            t.loading = self.loader.load(t.asked.clone());
        }
        self.tabs.insert(k + 1, t);
        if k == self.current {
            // Parked above: bring it back before the copy comes in front.
            let here = self.current;
            self.unpark(here)?;
        }
        self.switch(k + 1)
    }

    /// Keeps a closed tab for Ctrl + Shift + T, at most 25 of them.
    pub(crate) fn keep_closed(&mut self, t: Tab) {
        self.web_close(t.web);
        self.closed.push(t);
        if self.closed.len() > 25 {
            self.closed.remove(0);
        }
    }

    /// Closes tab `k`. The tab to its right comes to the front if it was in front; the last tab becomes a new
    /// one, since lector has no window without a tab.
    pub(crate) fn close_tab(&mut self, k: usize) -> Result<(), String> {
        if k >= self.tabs.len() {
            return Ok(());
        }
        if k == self.current {
            self.park();
            let t = self.tabs.remove(k);
            self.keep_closed(t);
            if self.tabs.is_empty() {
                let mut t = Tab::new();
                t.source = WELCOME.as_bytes().to_vec();
                self.tabs.push(t);
            }
            self.forget_loads();
            let next = if k < self.tabs.len() { k } else { self.tabs.len() - 1 };
            return self.unpark(next);
        }
        let t = self.tabs.remove(k);
        self.keep_closed(t);
        if k < self.current {
            self.current -= 1;
        }
        self.forget_loads();
        self.clamp_strip();
        self.draw_top()
    }

    /// Closes every tab but `k` (`only`), or those right of `k`.
    pub(crate) fn close_many(&mut self, k: usize, only: bool) -> Result<(), String> {
        if k >= self.tabs.len() {
            return Ok(());
        }
        self.switch(k)?;
        while self.tabs.len() > k + 1 {
            let last = self.tabs.len() - 1;
            let t = self.tabs.remove(last);
            self.keep_closed(t);
        }
        if only {
            while self.current > 0 {
                let t = self.tabs.remove(0);
                self.keep_closed(t);
                self.current -= 1;
            }
        }
        self.forget_loads();
        self.first_tab = 0;
        self.reveal();
        self.draw_top()
    }

    /// Opens the tab closed last again, beside this one and in front (Ctrl + Shift + T).
    pub(crate) fn reopen(&mut self) -> Result<(), String> {
        let mut t = match self.closed.pop() {
            Some(t) => t,
            None => return Ok(()),
        };
        t.loading = 0;
        t.reloading = false;
        if t.source.is_empty() && !t.asked.is_empty() {
            t.loading = self.loader.load(t.asked.clone());
        }
        let at = self.current + 1;
        self.tabs.insert(at, t);
        self.switch(at)
    }

    /// The tab strip's room: where the first tab starts, each tab's width, and how many fit. Tabs share the width
    /// down to 7 units each, as Chrome's shrink; past that the strip scrolls.
    pub(crate) fn strip_room(&self) -> (f32, f32, usize) {
        let u = 16.0 * self.scale;
        let x0 = 0.5 * u;
        let x1 = self.width as f32 - 2.5 * u - 4.5 * u;
        let room = if x1 > x0 { x1 - x0 } else { 0.0 };
        let n = if self.tabs.is_empty() { 1 } else { self.tabs.len() };
        let mut w = room / n as f32;
        if w > 15.0 * u {
            w = 15.0 * u;
        }
        if w < 7.0 * u {
            w = 7.0 * u;
        }
        let fit = (room / w) as usize;
        (x0, w, if fit == 0 { 1 } else { fit })
    }

    pub(crate) fn clamp_strip(&mut self) {
        let (_, _, fit) = self.strip_room();
        let n = self.tabs.len();
        let most = if n > fit { n - fit } else { 0 };
        if self.first_tab > most {
            self.first_tab = most;
        }
    }

    /// Scrolls the strip so that the tab in front shows.
    pub(crate) fn reveal(&mut self) {
        let (_, _, fit) = self.strip_room();
        if self.current < self.first_tab {
            self.first_tab = self.current;
        }
        if self.current >= self.first_tab + fit {
            self.first_tab = self.current + 1 - fit;
        }
        self.clamp_strip();
    }

    /// Scrolls the strip by `by` tabs (the wheel over it), leaving the tab in front as it is.
    pub(crate) fn scroll_strip(&mut self, by: i32) -> Result<(), String> {
        if by < 0 && self.first_tab > 0 {
            self.first_tab -= 1;
        } else if by > 0 {
            self.first_tab += 1;
        }
        self.clamp_strip();
        self.draw_top()
    }

    /// What is under `x` in the tab strip: (1, the tab), (2, 0) the new tab button, (0, 0) nothing.
    pub(crate) fn strip_at(&self, x: i32) -> (u8, usize) {
        let u = 16.0 * self.scale;
        let (x0, w, fit) = self.strip_room();
        let x = x as f32;
        let plus = self.width as f32 - 2.5 * u;
        if x >= plus && x < plus + 2.0 * u {
            return (2, 0);
        }
        if x >= x0 {
            let k = ((x - x0) / w) as usize;
            if k < fit && self.first_tab + k < self.tabs.len() {
                return (1, self.first_tab + k);
            }
        }
        (0, 0)
    }

    /// Paints the tab strip into the frame: the tabs that fit, a square on those loading (amber) or that failed
    /// (red), which tab of how many is in front, and the new tab button.
    pub(crate) fn paint_strip(&mut self) {
        let s = self.strip();
        if s == 0 {
            return;
        }
        let width = self.width;
        let u = 16.0 * self.scale;
        text::fill(&mut self.frame, width, 0, s, STRIP_BACK);
        self.clamp_strip();
        let (x0, w, fit) = self.strip_room();
        let size = 0.78 * u;
        let y0 = (0.4 * u) as usize;
        let baseline = ((y0 + s) as f32 / 2.0 + 0.35 * size) as i32;
        let mut k = 0;
        while k < fit && self.first_tab + k < self.tabs.len() {
            let i = self.first_tab + k;
            let xa = (x0 + w * k as f32) as usize;
            let xb = (x0 + w * (k + 1) as f32) as usize - 2;
            let front = i == self.current;
            rect(&mut self.frame, width, xa, xb, y0, s, if front { TOOL_BACK } else { TAB_BACK });
            let mut tx = xa as f32 + 0.5 * u;
            if self.tabs[i].loading != 0 || self.tabs[i].failed {
                let d = (0.45 * u) as usize;
                let dy = (y0 + s) / 2 - d / 2;
                let color = if self.tabs[i].loading != 0 { BAR_WAIT } else { NOTICE };
                rect(&mut self.frame, width, tx as usize, tx as usize + d, dy, dy + d, color);
                tx += 0.85 * u;
            }
            let title = if self.tabs[i].title.is_empty() {
                if front && !self.page.title.is_empty() { self.page.title.clone() } else { b"New tab".to_vec() }
            } else {
                self.tabs[i].title.clone()
            };
            let room = xb as f32 - 0.4 * u - tx;
            self.fit_label(&title, tx, room, y0, s, baseline, size, if front { TOOL_TEXT } else { STRIP_TEXT });
            k += 1;
        }
        let count = format!("{}/{}", self.current + 1, self.tabs.len()).into_bytes();
        let cx = self.width as f32 - 2.5 * u - 4.3 * u;
        self.fit_label(&count, cx, 4.1 * u, 0, s, baseline, size, STRIP_TEXT);
        let glyph = 1.2 * u;
        let plus = "+".as_bytes();
        let pw = self.measure(plus, glyph);
        let wide = if pw.is_empty() { 0.0 } else { pw[pw.len() - 1].1 };
        let px = self.width as f32 - 2.5 * u + (2.0 * u - wide) / 2.0;
        let pb = ((y0 + s) as f32 / 2.0 + 0.35 * glyph) as i32;
        self.page.label(&mut self.frame, width, 0, s, px, pb, plus, glyph, TOOL_TEXT);
    }
}
