// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! Loading pages through the loader (loader.rs): a visit or a reload of the tab in front, and taking what came into
//! the tab that asked.
use super::*;

impl Browser {
    /// Starts loading `address` in the tab in front, in the background: when it comes, the page left goes into
    /// the history and the pages ahead are dropped.
    pub(crate) fn open(&mut self, address: Vec<u8>) -> Result<(), String> {
        if !(address.starts_with(b"http://") || address.starts_with(b"https://")) {
            let mut t = b"cannot open ".to_vec();
            t.extend_from_slice(&address);
            return self.title(&t);
        }
        if self.web_shows() {
            return self.web_go(address);
        }
        self.start_load(address, false)
    }

    /// Loads the page in front again; when it comes, the place on it stays and the history is as it was.
    pub(crate) fn reload(&mut self) -> Result<(), String> {
        if self.web_shows() {
            return self.web_command(b"reload");
        }
        // The reader reads the page again too.
        let k = self.current;
        self.tabs[k].read.clear();
        if self.address.is_empty() {
            return Ok(());
        }
        let address = self.address.clone();
        self.start_load(address, true)
    }

    pub(crate) fn start_load(&mut self, address: Vec<u8>, reloading: bool) -> Result<(), String> {
        let job = self.loader.load(address.clone());
        let k = self.current;
        self.tabs[k].loading = job;
        self.tabs[k].asked = address;
        self.tabs[k].reloading = reloading;
        self.tabs[k].web_job = false;
        self.tabs[k].failed = false;
        self.field = None;
        self.notice.clear();
        self.title("Loading\u{2026}".as_bytes())?;
        self.draw_top()
    }

    /// Stops the load of the tab in front: what comes later is passed over.
    pub(crate) fn stop(&mut self) -> Result<(), String> {
        if self.web.link.is_some() {
            self.web_command(b"stop")?;
        }
        let k = self.current;
        self.tabs[k].loading = 0;
        self.forget_loads();
        self.show_title()?;
        self.draw_top()
    }

    /// Takes the loads that no tab waits for any more out of the queue.
    pub(crate) fn forget_loads(&mut self) {
        let mut live = Vec::with_capacity(self.tabs.len());
        let mut k = 0;
        while k < self.tabs.len() {
            if self.tabs[k].loading != 0 {
                live.push(self.tabs[k].loading);
            }
            k += 1;
        }
        self.loader.forget(&live);
    }

    /// Takes the pages that finished loading into their tabs: whether the page in front changed.
    pub(crate) fn take_loads(&mut self) -> Result<bool, String> {
        let done = self.loader.take();
        if done.is_empty() {
            return Ok(false);
        }
        let mut front = false;
        for d in done {
            if self.arrived(d)? {
                front = true;
            }
        }
        if !front {
            self.draw_top()?;
        }
        Ok(front)
    }

    /// A page came for the tab that asked for it, if it is still open and still waits for it: whether that tab is
    /// the one in front.
    pub(crate) fn arrived(&mut self, d: Done) -> Result<bool, String> {
        let mut k = 0;
        while k < self.tabs.len() && self.tabs[k].loading != d.job {
            k += 1;
        }
        if k == self.tabs.len() {
            return Ok(false);
        }
        let failed = d.result.is_err();
        let why = match &d.result {
            Ok(_) => String::new(),
            Err(e) => e.clone(),
        };
        // For the debug panel: what came, and what went wrong (a failure, or a page with an error status).
        let mut note = String::new();
        let mut bytes = 0;
        if let Ok((src, _)) = &d.result {
            bytes = src.len();
            let status = b"> The server answered with status ";
            if src.starts_with(status) && src.len() >= status.len() + 3 {
                note = format!("status {}", String::from_utf8_lossy(&src[status.len()..status.len() + 3]));
            }
        } else {
            note = why.lines().next().unwrap_or("").to_string();
        }
        if !note.is_empty() {
            self.say(format!("{}: {}", String::from_utf8_lossy(&d.asked), note));
        }
        let at = self.born.elapsed().as_secs_f64();
        self.net.push(Net { at, ms: d.ms, bytes, failed, asked: d.asked.clone(), note });
        if self.net.len() > 1000 {
            self.net.remove(0);
        }
        self.loads_log.push((d.ms, failed, d.asked.clone(), why));
        let (source, at) = match d.result {
            Ok(r) => r,
            Err(e) => (format!("# Cannot open this page\n\n{}\n", e).into_bytes(), d.asked),
        };
        let reload = self.tabs[k].reloading;
        // The reader's page (web.rs, web_read) takes the place of lector's own only if it has at least half as much:
        // a page that refused WebKit, or that asks it to sign in or to accept cookies, has less (measured on 50
        // pages: ebay.com 165 characters against 8,407, nih.gov 213 against 5,914), and lector's own stays.
        if self.tabs[k].web_job && reload && !failed {
            let shown = if k == self.current { self.page.source().len() } else { self.tabs[k].source.len() };
            if source.len() < shown / 2 {
                self.say(format!(
                    "{}: the reader's page has {} bytes of Markdown, lector's own {}: lector's own stays",
                    String::from_utf8_lossy(&at),
                    source.len(),
                    shown
                ));
                self.tabs[k].loading = 0;
                self.tabs[k].web_job = false;
                self.tabs[k].reloading = false;
                return Ok(false);
            }
        }
        self.tabs[k].loading = 0;
        self.tabs[k].web_job = false;
        self.tabs[k].reloading = false;
        self.tabs[k].failed = failed;
        // A page that failed is named by its host, as Chrome's tab does.
        self.tabs[k].title = if failed { host_of(&at) } else { title_of(&source, &at) };
        if k == self.current {
            self.fetch_ms = d.ms;
            if reload {
                let scroll = self.scroll;
                self.show(at, source, scroll)?;
            } else {
                if !self.blank {
                    let left = self.here();
                    self.history.push(left);
                }
                self.forward.clear();
                self.blank = false;
                self.show(at, source, 0)?;
                eprintln!(
                    "lector: opened {} in {:.0} ms (fetch and convert), laid out in {:.1} ms, drawn and sent in {:.1} ms",
                    String::from_utf8_lossy(&self.address),
                    self.fetch_ms,
                    self.layout_ms,
                    self.last_full_ms
                );
            }
            self.blank = false;
            return Ok(true);
        }
        if reload {
            self.tabs[k].source = source;
            self.tabs[k].address = at;
        } else {
            if !self.tabs[k].source.is_empty() {
                let address = std::mem::replace(&mut self.tabs[k].address, Vec::new());
                let old = std::mem::replace(&mut self.tabs[k].source, Vec::new());
                let scroll = self.tabs[k].scroll;
                self.tabs[k].history.push(Visit { address, source: old, scroll });
            }
            self.tabs[k].forward.clear();
            self.tabs[k].address = at;
            self.tabs[k].source = source;
            self.tabs[k].scroll = 0;
        }
        Ok(false)
    }

    /// Waits up to `seconds` for every load to finish, taking each into its tab (for the bench).
    pub(crate) fn settle(&mut self, seconds: f64) -> Result<(), String> {
        let t = Instant::now();
        while self.loader.outstanding > 0 && t.elapsed().as_secs_f64() < seconds {
            if unix::readable(self.loader.wake, 100) {
                self.take_loads()?;
            }
        }
        Ok(())
    }
}
