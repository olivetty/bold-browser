// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The window's side of its control socket (src/control.rs, docs/CONTROL.md): each request is done through the
//! same calls as the person's keys and clicks (open a tab, switch, close, back, follow a link), and answered when
//! its page came. What only the page can do (click an element, type, a key, a picture, a script, the console, the
//! network, the memory of the web processes) is asked of lector-web, whose answer is passed on.
use super::*;
use crate::control::{answer, Asked, Control};

/// A request that waits: for the front tab's page (then its state), for the page's Markdown, or for the helper.
pub(crate) enum Waiting {
    Page { conn: u32, id: Vec<u8>, since: Instant, grabs: usize, limit: f64 },
    Read { conn: u32, id: Vec<u8>, since: Instant },
    Helper { conn: u32, id: Vec<u8>, ask: u64, before: Vec<u8> },
}

/// The window's control: the socket, the requests waiting, and the number of the last question to the helper.
pub(crate) struct Controlled {
    pub(crate) socket: Option<Control>,
    pub(crate) waiting: Vec<Waiting>,
    pub(crate) asks: u64,
}

impl Controlled {
    pub(crate) fn none() -> Controlled {
        Controlled { socket: None, waiting: Vec::new(), asks: 0 }
    }
}

/// The text of a field, or empty.
fn get(f: &[Vec<u8>], k: usize) -> Vec<u8> {
    if k < f.len() { f[k].clone() } else { Vec::new() }
}

/// A tab's number as the person counts them, from 1, as an index; None if it is no number.
fn tab_index(s: &[u8]) -> Option<usize> {
    let n = crate::web::number(s) as usize;
    if n == 0 { None } else { Some(n - 1) }
}

/// The address that link `n` of a page's Markdown goes to: its `[n]: ADDRESS` line.
pub(crate) fn link_address(md: &[u8], n: &[u8]) -> Option<Vec<u8>> {
    let mut key = b"[".to_vec();
    key.extend_from_slice(n);
    key.extend_from_slice(b"]: ");
    let mut i = 0;
    while i + key.len() <= md.len() {
        if (i == 0 || md[i - 1] == b'\n') && md[i..].starts_with(&key) {
            let start = i + key.len();
            let mut end = start;
            while end < md.len() && md[end] != b'\n' && md[end] != b' ' {
                end += 1;
            }
            return Some(md[start..end].to_vec());
        }
        i += 1;
    }
    None
}

impl Browser {
    /// Listens for an agent's requests, unless LECTOR_CONTROL=off; a bench listens only when LECTOR_CONTROL says
    /// where.
    pub(crate) fn control_start(&mut self) {
        if std::env::var("LECTOR_BENCH").is_ok() && std::env::var("LECTOR_CONTROL").is_err() {
            return;
        }
        self.control.socket = Control::listen(self.loader.wake);
        if let Some(c) = &self.control.socket {
            self.say(format!("control: an agent can drive this window through {}", c.path));
        }
    }

    pub(crate) fn control_end(&mut self) {
        if let Some(c) = &self.control.socket {
            c.remove();
        }
    }

    /// The front tab's state, as an answer: its number, title, address, whether it loads, and the view.
    fn state_text(&self) -> Vec<u8> {
        let k = self.current;
        let mut out = format!("tab {} of {}: ", k + 1, self.tabs.len()).into_bytes();
        out.extend_from_slice(&self.tabs[k].title);
        out.extend_from_slice(b"\naddress: ");
        let a = if self.address.is_empty() { &self.tabs[k].asked } else { &self.address };
        out.extend_from_slice(a);
        let loading = self.tabs[k].loading != 0 || (self.web.link.is_some() && self.web.loading);
        out.extend_from_slice(if loading { b"\nloading: yes".as_slice() } else { b"\nloading: no".as_slice() });
        out.extend_from_slice(if self.web.link.is_some() {
            b"\nview: WebKit (lector-web)\n".as_slice()
        } else {
            b"\nview: lector's own\n".as_slice()
        });
        out
    }

    /// Every tab: its number, the front one marked, whether it loads, its title and address.
    fn tabs_text(&self) -> Vec<u8> {
        let mut out = format!("{} tabs; the front one is {}\n", self.tabs.len(), self.current + 1).into_bytes();
        let mut k = 0;
        while k < self.tabs.len() {
            let t = &self.tabs[k];
            let mark = if k == self.current { ">" } else { " " };
            let state = if t.loading != 0 { " (loading)" } else if t.failed { " (failed)" } else { "" };
            out.extend_from_slice(format!("{}{:>3}{} ", mark, k + 1, state).as_bytes());
            out.extend_from_slice(&t.title);
            out.extend_from_slice(b"  ");
            let a = if k == self.current { &self.address } else if t.address.is_empty() { &t.asked } else { &t.address };
            out.extend_from_slice(a);
            out.push(b'\n');
            k += 1;
        }
        out
    }

    /// This window's own memory, read from Linux.
    fn own_resources(&self) -> Vec<u8> {
        let mut held = 0;
        let mut k = 0;
        while k < self.tabs.len() {
            held += if k == self.current { self.page.source().len() } else { self.tabs[k].source.len() };
            k += 1;
        }
        format!(
            "lector (this window, pid {}): {} MB resident, {} MB at the peak; {} tabs hold {} KB of Markdown; {} pages came\n",
            std::os::linux::getpid(),
            memory_kb(b"VmRSS:") / 1024,
            memory_kb(b"VmHWM:") / 1024,
            self.tabs.len(),
            held / 1024,
            self.net.len()
        )
        .into_bytes()
    }

    /// The debug panel's sections (debug.rs) as text: one, or all four.
    fn debug_text(&mut self, which: &[u8]) -> Vec<u8> {
        let shown = self.panel;
        let mut out = Vec::new();
        let mut k = 0;
        while k < SECTIONS.len() {
            if which.is_empty() || which.eq_ignore_ascii_case(SECTIONS[k].as_bytes()) {
                self.panel = k;
                out.extend_from_slice(b"## ");
                out.extend_from_slice(SECTIONS[k].as_bytes());
                out.push(b'\n');
                for line in self.panel_lines() {
                    out.extend_from_slice(&line);
                    out.push(b'\n');
                }
                out.push(b'\n');
            }
            k += 1;
        }
        self.panel = shown;
        out
    }

    /// Asks the helper `what` about the front tab, and keeps the request until it answers.
    fn ask_helper(&mut self, a: &Asked, what: &[u8], args: &[Vec<u8>], before: Vec<u8>) {
        if self.web.link.is_none() {
            answer(a.conn, &a.id, b"error", b"lector-web does not run, so the page shows in lector's own view, which cannot do this; start lector from its icon, or run tools/lector-web.py");
            return;
        }
        self.control.asks += 1;
        let ask = self.control.asks;
        let tab = format!("{}", self.web_tab());
        let n = format!("{}", ask);
        let mut fields: Vec<&[u8]> = vec![b"ask", n.as_bytes(), tab.as_bytes(), what];
        for x in args {
            fields.push(x);
        }
        if let Some(l) = &mut self.web.link {
            l.send_body(&fields, &a.body);
        }
        self.control.waiting.push(Waiting::Helper { conn: a.conn, id: a.id.clone(), ask, before });
    }

    /// Waits for the front tab's page, then answers with its state.
    fn wait_page(&mut self, a: &Asked, limit: f64) {
        let grabs = self.web.html_count;
        self.control.waiting.push(Waiting::Page { conn: a.conn, id: a.id.clone(), since: Instant::now(), grabs, limit });
    }

    /// Does what an agent asked.
    fn control_do(&mut self, a: Asked) -> Result<(), String> {
        let f = &a.fields;
        let what = get(f, 0);
        let web = self.web.link.is_some();
        match what.as_slice() {
            b"tabs" => answer(a.conn, &a.id, b"text", &self.tabs_text()),
            b"state" => answer(a.conn, &a.id, b"text", &self.state_text()),
            b"open" => {
                let address = get(f, 1);
                if !(address.starts_with(b"http://") || address.starts_with(b"https://")) {
                    answer(a.conn, &a.id, b"error", b"the address must start with http:// or https://");
                } else if get(f, 2) == b"1" {
                    let behind = get(f, 3) == b"1";
                    self.open_tab(address, !behind)?;
                    if behind {
                        answer(a.conn, &a.id, b"text", &self.tabs_text());
                    } else {
                        self.wait_page(&a, 30.0);
                    }
                } else {
                    self.open(address)?;
                    self.wait_page(&a, 30.0);
                }
            }
            b"select" | b"close" => {
                let k = match tab_index(&get(f, 1)) {
                    Some(k) => k,
                    None => self.tabs.len(),
                };
                if k >= self.tabs.len() {
                    answer(a.conn, &a.id, b"error", b"no such tab: see window_tabs");
                } else if what == b"select" {
                    self.switch(k)?;
                    self.wait_page(&a, 30.0);
                } else {
                    self.close_tab(k)?;
                    answer(a.conn, &a.id, b"text", &self.tabs_text());
                }
            }
            b"navigate" => {
                let how = get(f, 1);
                match how.as_slice() {
                    b"back" => self.back()?,
                    b"forward" => self.go_forward()?,
                    b"reload" => self.reload()?,
                    b"stop" => {
                        if web {
                            self.web_command(b"stop")?;
                        }
                    }
                    _ => {
                        answer(a.conn, &a.id, b"error", b"navigate takes back, forward, reload or stop");
                        return Ok(());
                    }
                }
                if how == b"stop" {
                    answer(a.conn, &a.id, b"text", &self.state_text());
                } else {
                    self.wait_page(&a, 30.0);
                }
            }
            b"read" => self.control.waiting.push(Waiting::Read { conn: a.conn, id: a.id.clone(), since: Instant::now() }),
            b"follow" => match link_address(self.page.source(), &get(f, 1)) {
                Some(address) => {
                    self.open(address)?;
                    self.wait_page(&a, 30.0);
                }
                None => answer(a.conn, &a.id, b"error", b"no such link in the page's Markdown: see window_read"),
            },
            b"scroll" => {
                if web {
                    let args: Vec<Vec<u8>> = f[1..].to_vec();
                    self.ask_helper(&a, &what, &args, Vec::new());
                    return Ok(());
                }
                let by = get(f, 1);
                let to = match by.as_slice() {
                    b"top" => 0,
                    b"bottom" => self.max_scroll(),
                    _ => {
                        let negative = by.starts_with(b"-");
                        let n = crate::web::number(if negative { &by[1..] } else { &by }) as i32;
                        if negative { self.scroll - n } else { self.scroll + n }
                    }
                };
                let to = if to < 0 { 0 } else if to > self.max_scroll() { self.max_scroll() } else { to };
                self.scroll_to(to)?;
                answer(a.conn, &a.id, b"text", format!("at {} px of {}\n", self.scroll, self.max_scroll()).as_bytes());
            }
            b"resources" => {
                let own = self.own_resources();
                if web {
                    self.ask_helper(&a, b"resources", &[], own);
                } else {
                    answer(a.conn, &a.id, b"text", &own);
                }
            }
            b"debug" => {
                let text = self.debug_text(&get(f, 1));
                answer(a.conn, &a.id, b"text", &text);
            }
            b"snapshot" | b"click" | b"hover" | b"type" | b"press" | b"screenshot" | b"eval" | b"console" | b"network" => {
                let args: Vec<Vec<u8>> = f[1..].to_vec();
                self.ask_helper(&a, &what, &args, Vec::new());
            }
            _ => answer(a.conn, &a.id, b"error", b"no such command"),
        }
        Ok(())
    }

    /// Takes the agent's requests that came, and does them: whether there were any.
    pub(crate) fn take_control(&mut self) -> Result<bool, String> {
        let asked = match &mut self.control.socket {
            Some(c) => c.take(),
            None => return Ok(false),
        };
        if asked.is_empty() {
            return Ok(false);
        }
        for a in asked {
            self.control_do(a)?;
        }
        // The helper shows the tab that is in front now.
        self.web_place()?;
        Ok(true)
    }

    /// The helper's answer to question `ask`: passed on to the agent that asked.
    pub(crate) fn helper_answered(&mut self, ask: u64, kind: &[u8], body: &[u8]) {
        let mut k = 0;
        while k < self.control.waiting.len() {
            if let Waiting::Helper { conn, id, ask: n, before } = &self.control.waiting[k] {
                if *n == ask {
                    let mut all = before.clone();
                    all.extend_from_slice(body);
                    answer(*conn, id, kind, &all);
                    self.control.waiting.remove(k);
                    return;
                }
            }
            k += 1;
        }
    }

    /// The helper went: the questions asked of it are answered with an error.
    pub(crate) fn helper_gone(&mut self) {
        let mut k = 0;
        while k < self.control.waiting.len() {
            if let Waiting::Helper { conn, id, .. } = &self.control.waiting[k] {
                answer(*conn, id, b"error", b"lector-web went before it answered");
                self.control.waiting.remove(k);
            } else {
                k += 1;
            }
        }
    }

    /// Answers the requests whose page came or whose time ran out: after each turn of the window's loop.
    pub(crate) fn control_tick(&mut self) {
        if self.control.waiting.is_empty() {
            return;
        }
        let web = self.web.link.is_some();
        let busy = self.tabs[self.current].loading != 0 || (web && self.web.loading);
        let mut k = 0;
        while k < self.control.waiting.len() {
            let done = match &self.control.waiting[k] {
                Waiting::Page { conn, id, since, grabs, limit } => {
                    let t = since.elapsed().as_secs_f64();
                    // Through the helper, the page counts as come when its HTML came and was converted, or 2 s
                    // after the request if nothing loads (a tab that was alive already).
                    let came = !busy && t > 0.3 && (!web || self.web.html_count > *grabs || t > 2.0);
                    if came || t > *limit {
                        let mut text = self.state_text();
                        if !came {
                            text.extend_from_slice(format!("(still loading after {:.0} s)\n", t).as_bytes());
                        }
                        answer(*conn, id, b"text", &text);
                        true
                    } else {
                        false
                    }
                }
                Waiting::Read { conn, id, since } => {
                    if !busy || since.elapsed().as_secs_f64() > 10.0 {
                        let mut text = self.state_text();
                        text.push(b'\n');
                        text.extend_from_slice(self.page.source());
                        answer(*conn, id, b"text", &text);
                        true
                    } else {
                        false
                    }
                }
                Waiting::Helper { .. } => false,
            };
            if done {
                self.control.waiting.remove(k);
            } else {
                k += 1;
            }
        }
    }
}
