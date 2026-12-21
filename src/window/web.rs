// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The Human view through lector-web (src/web.rs, tools/lector-web.py). A child window over the page area holds
//! the helper's WebKitGTK view by XEmbed. While the helper is there it drives the window's tabs: the address bar,
//! back, forward, reload and stop go to it, and each page's HTML after its scripts ran comes back and becomes the
//! tab's Markdown, which the Agent view shows: the agent reads the page the person sees. Without the helper the
//! window is as it was, with lector's own Human view.
use super::*;
use crate::web::{socket_path, Link, Said};
use crate::x11::{
    XEMBED_EMBEDDED_NOTIFY, XEMBED_FOCUS_CURRENT, XEMBED_FOCUS_FIRST, XEMBED_FOCUS_IN, XEMBED_FOCUS_LAST, XEMBED_FOCUS_NEXT,
    XEMBED_FOCUS_OUT, XEMBED_FOCUS_PREV, XEMBED_REQUEST_FOCUS, XEMBED_WINDOW_ACTIVATE,
};

/// The window's side of lector-web.
pub(crate) struct Web {
    pub(crate) link: Option<Link>,
    /// The child window that holds the helper's plug, and the plug (0 until each exists).
    socket: u32,
    plug: u32,
    /// Whether the plug asks to be mapped (its _XEMBED_INFO), whether the child window is mapped, and whether the
    /// page has the keys (the last FOCUS_IN or FOCUS_OUT sent).
    plug_mapped: bool,
    mapped: bool,
    focus: bool,
    /// Where the child window is: x, y, width, height.
    at: (usize, usize, usize, usize),
    xembed: u32,
    xembed_info: u32,
    /// The focus window: while the helper's view is in the window, the window's keys go here, wherever the pointer
    /// is, and the page gets them from lector (XEmbed's rule) and not from the server.
    proxy: u32,
    /// The number the last tab got, and the tab the helper shows.
    next: u64,
    shown: u64,
    /// Whether the page in front is loading, as the helper says, and how many pages' HTML it gave (for the bench).
    pub(crate) loading: bool,
    pub(crate) html_count: usize,
    /// When the helper connected, and how long after it its view came (for the bench).
    pub(crate) since: Instant,
    pub(crate) embedded_ms: f64,
}

impl Web {
    pub(crate) fn none() -> Web {
        Web {
            link: None,
            socket: 0,
            plug: 0,
            plug_mapped: false,
            mapped: false,
            focus: false,
            at: (0, 0, 0, 0),
            xembed: 0,
            xembed_info: 0,
            proxy: 0,
            next: 0,
            shown: 0,
            loading: false,
            html_count: 0,
            since: Instant::now(),
            embedded_ms: 0.0,
        }
    }

    /// Whether the helper's view is in the window and shows.
    pub(crate) fn showing(&self) -> bool {
        self.mapped && self.plug != 0
    }
}

impl Browser {
    /// Connects to lector-web if it runs, and makes the child window that its view goes into. LECTOR_WEB=off keeps
    /// it out, and so does a bench unless LECTOR_BENCH_WEB or LECTOR_BENCH_WEB_TABS is set.
    pub(crate) fn web_start(&mut self) -> Result<(), String> {
        if let Ok(v) = std::env::var("LECTOR_WEB") {
            if v == "off" {
                return Ok(());
            }
        }
        if std::env::var("LECTOR_BENCH").is_ok()
            && std::env::var("LECTOR_BENCH_WEB").is_err()
            && std::env::var("LECTOR_BENCH_WEB_TABS").is_err()
        {
            return Ok(());
        }
        let path = match socket_path() {
            Some(p) => p,
            None => return Ok(()),
        };
        let link = match Link::connect(&path, self.loader.wake) {
            Some(l) => l,
            None => {
                self.say(format!("lector-web: none listens on {}, so the Human view is lector's own", path));
                return Ok(());
            }
        };
        if std::env::var("LECTOR_WEB_SHOW").map(|v| v != "1").unwrap_or(true) {
            // lector's reader: lector shows every page, and the helper only reads them, hidden (web_read).
            self.web.link = Some(link);
            self.web.since = Instant::now();
            self.say(format!("lector-web: connected on {}; it reads pages hidden, and lector shows them", path));
            return Ok(());
        }
        self.web.xembed = self.c.intern_atom(b"_XEMBED")?;
        self.web.xembed_info = self.c.intern_atom(b"_XEMBED_INFO")?;
        let at = self.web_box();
        let paper = ((text::PAPER[0] as u32) << 16) | ((text::PAPER[1] as u32) << 8) | (text::PAPER[2] as u32);
        // Notify: the helper's window coming and going; redirect: its own wishes to map itself or change its size come
        // here, and the page area decides.
        let events = x11::SUBSTRUCTURE_NOTIFY | x11::SUBSTRUCTURE_REDIRECT;
        self.web.socket = self.c.create_child(self.window, at.0, at.1, at.2, at.3, paper, events)?;
        self.web.at = at;
        self.web.proxy = self.c.create_input_only(self.window, x11::KEY_PRESS | x11::KEY_RELEASE)?;
        self.c.map_window(self.web.proxy)?;
        // The window's events (events.rs), and its focus coming, to hand the keys on to the focus window.
        let mine = x11::KEY_PRESS | x11::KEY_RELEASE | x11::BUTTON_PRESS | x11::POINTER_MOTION | x11::EXPOSURE;
        self.c.select_input(self.window, mine | x11::STRUCTURE_NOTIFY | x11::FOCUS_CHANGE)?;
        if self.c.input_focus()? == self.window {
            self.c.set_input_focus(self.web.proxy, 0)?;
        }
        // The helper's window goes into this one: the server must know it first.
        self.c.sync()?;
        self.web.link = Some(link);
        self.web.since = Instant::now();
        let id = format!("{}", self.web.socket);
        let scale = format!("{}", self.scale);
        self.web_send(&[b"embed", id.as_bytes(), scale.as_bytes()]);
        self.say(format!("lector-web: connected on {}", path));
        Ok(())
    }

    fn web_send(&mut self, fields: &[&[u8]]) {
        if let Some(l) = &mut self.web.link {
            // A helper that went is noticed by the reading thread, which says Gone.
            let _ = l.send(fields);
        }
    }

    /// The page area: under the tab strip and the toolbar, above the panel.
    fn web_box(&self) -> (usize, usize, usize, usize) {
        (0, self.top(), self.width, self.view())
    }

    /// The front tab's address: its page's, or the one asked for while there is none.
    fn web_address(&self) -> Vec<u8> {
        if !self.address.is_empty() {
            self.address.clone()
        } else {
            self.tabs[self.current].asked.clone()
        }
    }

    /// Whether the page shows through the helper now: it is there, the view is a person's, no menu of lector's is
    /// open over the page, and the tab has an address (a new tab shows lector's welcome).
    fn web_wanted(&self) -> bool {
        self.web.link.is_some() && !self.page.raw && self.menu.is_none() && !self.web_address().is_empty()
    }

    /// The front tab's number for the helper, given when first needed.
    pub(crate) fn web_tab(&mut self) -> u64 {
        let k = self.current;
        if self.tabs[k].web == 0 {
            self.web.next += 1;
            self.tabs[k].web = self.web.next;
        }
        self.tabs[k].web
    }

    /// Whether WebKit's own view is in the window (LECTOR_WEB_SHOW=1); else lector shows every page itself.
    pub(crate) fn web_shows(&self) -> bool {
        self.web.socket != 0
    }

    /// lector's reader: the helper reads the front tab's address in a WebKit view never shown, runs its scripts,
    /// and sends back its article or its whole page, which takes the place of lector's own fetch (reader.py). Each
    /// reading has a number of its own, so that what comes from an earlier one is passed over. Both views show
    /// what it gives, the Human view as text and the Agent view as Markdown.
    fn web_read(&mut self) -> Result<(), String> {
        if self.web.link.is_none() {
            return Ok(());
        }
        let k = self.current;
        // What the tab was asked to open (a visit, a reload, a tab come back), not the address shown: lector's own
        // fetch may have followed a redirect meanwhile.
        let want = self.tabs[k].asked.clone();
        if want == self.tabs[k].read || !(want.starts_with(b"http://") || want.starts_with(b"https://")) {
            return Ok(());
        }
        let old = self.tabs[k].web;
        self.web_close(old);
        self.tabs[k].web = 0;
        let id = self.web_tab();
        let n = format!("{}", id);
        self.web_send(&[b"read", n.as_bytes(), &want]);
        self.tabs[k].read = want;
        Ok(())
    }

    /// Whether WebKit's view is over the page area now.
    pub(crate) fn web_over_page(&self) -> bool {
        self.web.socket != 0 && self.web.mapped
    }

    /// Puts the child window over the page area, maps or unmaps it, and has the helper show the front tab: after
    /// each full frame and each event.
    pub(crate) fn web_place(&mut self) -> Result<(), String> {
        if self.web.socket == 0 {
            return self.web_read();
        }
        let at = self.web_box();
        if self.c.debugging() && at != self.web.at {
            eprintln!("lector: lector-web's view placed at {:?} (its window {:#x})", at, self.web.plug);
        }
        if at != self.web.at {
            self.c.configure(self.web.socket, at.0, at.1, at.2, at.3)?;
            if self.web.plug != 0 {
                self.c.configure(self.web.plug, 0, 0, at.2, at.3)?;
                self.c.send_configure(self.web.plug, 0, 0, at.2, at.3)?;
            }
            self.web.at = at;
        }
        let wanted = self.web_wanted();
        if wanted {
            let id = self.web_tab();
            if id != self.web.shown {
                let address = self.web_address();
                let n = format!("{}", id);
                self.web_send(&[b"show", n.as_bytes(), &address]);
                self.web.shown = id;
            }
        }
        if wanted != self.web.mapped {
            if wanted {
                self.c.map_window(self.web.socket)?;
            } else {
                self.c.unmap_window(self.web.socket)?;
            }
            self.web.mapped = wanted;
        }
        self.web_focus()
    }

    /// Gives the page the keys while it shows and neither the address bar nor a menu has them, and tells the plug.
    fn web_focus(&mut self) -> Result<(), String> {
        if self.web.plug == 0 {
            self.web.focus = false;
            return Ok(());
        }
        let want = self.web.mapped && self.field.is_none() && self.menu.is_none();
        if want != self.web.focus {
            let (plug, xembed) = (self.web.plug, self.web.xembed);
            if want {
                self.c.xembed(plug, xembed, 0, XEMBED_WINDOW_ACTIVATE, 0, 0, 0)?;
                self.c.xembed(plug, xembed, 0, XEMBED_FOCUS_IN, XEMBED_FOCUS_CURRENT, 0, 0)?;
            } else {
                self.c.xembed(plug, xembed, 0, XEMBED_FOCUS_OUT, 0, 0, 0)?;
            }
            self.web.focus = want;
        }
        Ok(())
    }

    /// Back, forward, reload or stop in the front tab, through the helper.
    pub(crate) fn web_command(&mut self, what: &[u8]) -> Result<(), String> {
        let id = self.web_tab();
        let n = format!("{}", id);
        self.web_send(&[what, n.as_bytes()]);
        Ok(())
    }

    /// Visits `address` in the front tab through the helper; the page gets the keys.
    pub(crate) fn web_go(&mut self, address: Vec<u8>) -> Result<(), String> {
        let id = self.web_tab();
        let n = format!("{}", id);
        self.web_send(&[b"go", n.as_bytes(), &address]);
        self.web.shown = id;
        let k = self.current;
        self.tabs[k].asked = address;
        self.field = None;
        self.notice.clear();
        self.title("Loading\u{2026}".as_bytes())?;
        self.draw_top()?;
        self.web_place()
    }

    /// A tab closed: the helper drops its view.
    pub(crate) fn web_close(&mut self, web: u64) {
        if web == 0 {
            return;
        }
        let n = format!("{}", web);
        self.web_send(&[b"close", n.as_bytes()]);
        if self.web.shown == web {
            self.web.shown = 0;
        }
    }

    /// A page opened a window: the helper holds its view already, related to the page that opened it, so that the
    /// two can talk (a sign-in that answers its opener). It comes in a new tab in front, right after the tab that
    /// opened it, and lector does not fetch it itself.
    fn web_popup(&mut self, address: Vec<u8>, web: u64) -> Result<(), String> {
        let mut t = Tab::new();
        t.title = host_of(&address);
        t.asked = address;
        t.web = web;
        let at = if self.current < self.tabs.len() { self.current + 1 } else { self.tabs.len() };
        self.tabs.insert(at, t);
        self.switch(at)
    }

    /// A page closed its own window (window.close(), as a sign-in popup does when it is done): its tab goes, and the
    /// tab that opened it comes to the front.
    fn web_closed(&mut self, web: u64, opener: u64) -> Result<(), String> {
        if web == 0 {
            return Ok(());
        }
        if let Some(k) = self.tab_of(web) {
            self.close_tab(k)?;
            if opener != 0 {
                if let Some(o) = self.tab_of(opener) {
                    if o != self.current {
                        self.switch(o)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn tab_of(&self, web: u64) -> Option<usize> {
        let mut k = 0;
        while k < self.tabs.len() {
            if self.tabs[k].web == web {
                return Some(k);
            }
            k += 1;
        }
        None
    }

    /// Takes what the helper said: titles and addresses into the tabs, pages to convert into the loader, new
    /// tabs. Whether the page in front changed.
    pub(crate) fn take_web(&mut self) -> Result<bool, String> {
        let said = match &mut self.web.link {
            Some(l) => l.take(),
            None => return Ok(false),
        };
        let mut front = false;
        for s in said {
            match s {
                Said::State(tab, loading, _, _, uri, title) => {
                    let k = match self.tab_of(tab) {
                        Some(k) => k,
                        None => continue,
                    };
                    if !title.is_empty() {
                        self.tabs[k].title = title.clone();
                    }
                    if k == self.current && self.web_shows() {
                        if !uri.is_empty() && !uri.starts_with(b"about:") {
                            self.address = uri;
                        }
                        self.web.loading = loading;
                        if !title.is_empty() {
                            self.title(&title)?;
                        }
                    }
                    self.draw_top()?;
                }
                Said::Html(tab, uri, html) => {
                    let k = match self.tab_of(tab) {
                        Some(k) => k,
                        None => continue,
                    };
                    self.web.html_count += 1;
                    // Shown by WebKit: the same address again is a reload. Read hidden: the page takes the place of
                    // lector's own fetch if that has not come yet (a visit, into the history), else it replaces the
                    // page in place.
                    let reloading = if self.web_shows() {
                        uri == self.tabs[k].web_uri
                    } else if self.tabs[k].loading != 0 && !self.tabs[k].web_job {
                        self.tabs[k].reloading
                    } else {
                        true
                    };
                    self.tabs[k].web_job = true;
                    self.tabs[k].read = uri.clone();
                    self.tabs[k].web_uri = uri.clone();
                    self.say(format!("lector-web: {} KB of HTML for {}", html.len() / 1024, String::from_utf8_lossy(&uri)));
                    self.tabs[k].loading = self.loader.convert(uri.clone(), html);
                    self.tabs[k].asked = uri;
                    self.tabs[k].reloading = reloading;
                    self.tabs[k].failed = false;
                }
                Said::Failed(_, uri, why) => {
                    self.say(format!("lector-web: {} failed: {}", String::from_utf8_lossy(&uri), String::from_utf8_lossy(&why)));
                }
                Said::NewTab(address, held) => {
                    eprintln!("lector: the page opened a new tab: {} (the helper's view {})", String::from_utf8_lossy(&address), held);
                    self.say(format!("the page opened a new tab: {}", String::from_utf8_lossy(&address)));
                    if held == 0 {
                        self.open_tab(address, true)?;
                    } else {
                        self.web_popup(address, held)?;
                    }
                }
                Said::CloseTab(web, opener) => self.web_closed(web, opener)?,
                Said::Answer(ask, kind, body) => self.helper_answered(ask, &kind, &body),
                Said::Gone => {
                    self.helper_gone();
                    self.web_gone()?;
                    front = true;
                }
            }
        }
        Ok(front)
    }

    /// The helper went: the window shows lector's own Human view again.
    fn web_gone(&mut self) -> Result<(), String> {
        self.web.link = None;
        if self.web.socket != 0 {
            self.c.destroy_window(self.web.socket)?;
        }
        if self.web.proxy != 0 {
            self.c.destroy_window(self.web.proxy)?;
        }
        self.web.proxy = 0;
        self.web.socket = 0;
        self.web.plug = 0;
        self.web.plug_mapped = false;
        self.web.mapped = false;
        self.web.focus = false;
        self.web.shown = 0;
        self.say(String::from("lector-web: the helper went, so the Human view is lector's own again"));
        self.full()
    }

    /// The helper's window came into the child window: size it, tell it that it is embedded, map it as it asks.
    fn web_adopt(&mut self, w: u32) -> Result<(), String> {
        self.web.plug = w;
        self.c.select_input(w, x11::PROPERTY_CHANGE)?;
        let (_, _, width, height) = self.web.at;
        if self.c.debugging() {
            eprintln!("lector: lector-web's window {:#x} taken into {:#x}, at {:?}", w, self.web.socket, self.web.at);
        }
        self.c.configure(w, 0, 0, width, height)?;
        let (socket, xembed) = (self.web.socket, self.web.xembed);
        self.c.xembed(w, xembed, 0, XEMBED_EMBEDDED_NOTIFY, 0, socket, 0)?;
        self.web_info()?;
        self.web.embedded_ms = ms(&self.web.since);
        self.say(format!("lector-web: its view came {:.0} ms after connecting", self.web.embedded_ms));
        self.web.focus = false;
        self.web_place()
    }

    /// Reads the plug's _XEMBED_INFO (version, flags) and maps or unmaps it as the flag XEMBED_MAPPED says; a plug
    /// that has not said yet is mapped.
    fn web_info(&mut self) -> Result<(), String> {
        let (plug, info) = (self.web.plug, self.web.xembed_info);
        let v = self.c.get_property(plug, info, 8)?;
        let want = v.len() < 8 || v[4] & 1 != 0;
        if want != self.web.plug_mapped {
            if want {
                self.c.map_window(plug)?;
            } else {
                self.c.unmap_window(plug)?;
            }
            self.web.plug_mapped = want;
        }
        Ok(())
    }

    /// Whether a key is one of the window's own (tabs, the address bar, the views, reload, back and forward,
    /// quitting), which it keeps while the page has the keys.
    fn window_key(&self, code: u8, state: u16) -> bool {
        let sym = self.keymap.keysym(code, state);
        let ctrl = state & keys::CONTROL != 0;
        let alt = state & keys::MOD1 != 0;
        let shift = state & keys::SHIFT != 0;
        let letter = if sym < 0x80 { (sym as u8).to_ascii_lowercase() } else { 0 };
        let tabs = sym == keys::TAB || sym == keys::ISO_LEFT_TAB || sym == keys::PAGE_UP || sym == keys::PAGE_DOWN;
        let paging = sym == keys::KP_PAGE_UP || sym == keys::KP_PAGE_DOWN || sym == keys::F4;
        let letters = letter == b't' || letter == b'w' || letter == b'l' || letter == b'q' || letter == b'u' || letter == b'r';
        if ctrl && (tabs || paging || letters || (letter >= b'1' && letter <= b'9') || (shift && letter == b'i')) {
            return true;
        }
        if alt && (sym == keys::LEFT || sym == keys::RIGHT || letter == b'd') {
            return true;
        }
        sym == keys::F5 || sym == keys::F6 || sym == keys::F12
    }

    /// Takes the events that are the helper's: its window coming, its XEmbed messages, and the keys while the page
    /// has them, which go on to it. What is left is the window's (an event taken becomes Other).
    pub(crate) fn web_filter(&mut self, e: Event) -> Result<Event, String> {
        if self.web.socket == 0 {
            return Ok(e);
        }
        match e {
            Event::Created(parent, w) => {
                if parent == self.web.socket {
                    self.web_adopt(w)?;
                    return Ok(Event::Other(0));
                }
                Ok(Event::Created(parent, w))
            }
            Event::Reparented(w, parent) => {
                if parent == self.web.socket && w != self.web.plug {
                    self.web_adopt(w)?;
                    return Ok(Event::Other(0));
                }
                Ok(Event::Reparented(w, parent))
            }
            Event::Focus(w, detail, mode) => {
                // The window manager gave the window the keys: they go to the focus window, unless they came from it.
                if w == self.window && detail != 2 && mode != 1 && self.web.proxy != 0 {
                    let proxy = self.web.proxy;
                    self.c.set_input_focus(proxy, 0)?;
                }
                Ok(Event::Other(0))
            }
            Event::MapRequest(parent, w) => {
                if parent == self.web.socket {
                    if w != self.web.plug {
                        self.web_adopt(w)?;
                    }
                    self.c.map_window(w)?;
                    self.web.plug_mapped = true;
                    return Ok(Event::Other(0));
                }
                Ok(Event::MapRequest(parent, w))
            }
            Event::ConfigureRequest(parent, w) => {
                if parent == self.web.socket {
                    // The plug wants another size: it gets the page area's, and is told so.
                    let (_, _, width, height) = self.web.at;
                    self.c.configure(w, 0, 0, width, height)?;
                    self.c.send_configure(w, 0, 0, width, height)?;
                    return Ok(Event::Other(0));
                }
                Ok(Event::ConfigureRequest(parent, w))
            }
            Event::Property(w, atom, time) => {
                if w == self.web.plug && w != 0 && atom == self.web.xembed_info {
                    self.web_info()?;
                    return Ok(Event::Other(0));
                }
                Ok(Event::Property(w, atom, time))
            }
            Event::Message(w, kind, data) => {
                if kind != self.web.xembed || self.web.plug == 0 {
                    return Ok(Event::Message(w, kind, data));
                }
                let (plug, xembed) = (self.web.plug, self.web.xembed);
                if data[1] == XEMBED_REQUEST_FOCUS {
                    // A click in the page while the address bar had the keys: the page takes them.
                    if self.field.is_some() {
                        self.field = None;
                        self.draw_top()?;
                    }
                    self.web.focus = false;
                    self.web_focus()?;
                } else if data[1] == XEMBED_FOCUS_NEXT || data[1] == XEMBED_FOCUS_PREV {
                    // The page passed the focus on from its last (or first) control: the window has no other, so it
                    // goes round.
                    let detail = if data[1] == XEMBED_FOCUS_NEXT { XEMBED_FOCUS_FIRST } else { XEMBED_FOCUS_LAST };
                    self.c.xembed(plug, xembed, 0, XEMBED_FOCUS_IN, detail, 0, 0)?;
                }
                Ok(Event::Other(0))
            }
            Event::Destroyed(w) => {
                if w == self.web.plug && w != 0 {
                    self.web.plug = 0;
                    self.web.plug_mapped = false;
                    self.web.focus = false;
                }
                Ok(Event::Destroyed(w))
            }
            Event::Key(code, down, time, state) => {
                self.web_focus()?;
                if self.web.focus && !self.window_key(code, state) {
                    let plug = self.web.plug;
                    self.c.forward_key(plug, code, down, time, state)?;
                    return Ok(Event::Other(0));
                }
                Ok(Event::Key(code, down, time, state))
            }
            other => Ok(other),
        }
    }
}
