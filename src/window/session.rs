// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! What the window keeps between runs: the page in front, the place in it, and the list of tabs.
use super::*;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// Where the window keeps what it keeps: $LECTOR_STATE, else $XDG_STATE_HOME/lector, else ~/.local/state/lector (the
/// XDG Base Directory spec's place for "state data that should persist between (application) restarts"). One window
/// keeps it: while another that keeps it runs, a second keeps nothing, as Chrome's profile lock, simply.
pub(crate) fn state_dir() -> Option<String> {
    let dir = if !var("LECTOR_STATE").is_empty() {
        var("LECTOR_STATE")
    } else if !var("XDG_STATE_HOME").is_empty() {
        format!("{}/lector", var("XDG_STATE_HOME"))
    } else if !var("HOME").is_empty() {
        format!("{}/.local/state/lector", var("HOME"))
    } else {
        return None;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let me = std::process::id() as i64;
    let holder = number(&std::fs::read(format!("{}/lock", dir)).unwrap_or_default());
    if holder > 0 && holder != me && std::fs::read(format!("/proc/{}/stat", holder)).is_ok() {
        eprintln!("lector: another window (process {}) keeps the tabs in {}; this one keeps nothing", holder, dir);
        return None;
    }
    save(&dir, "lock", format!("{}\n", me).as_bytes());
    Some(dir)
}

/// What the last run left in `keep`. With no address asked for (`fresh` false): the page in front, its place and
/// address, and its tabs, those left of it returned and those right of it added to `more`; if that page is not
/// there, nothing. With an address: all the tabs, returned to go left of the new page.
pub(crate) fn read_session(keep: &Option<String>, fresh: bool, more: &mut Vec<Vec<u8>>) -> (Option<(Vec<u8>, i32, Vec<u8>)>, Vec<Vec<u8>>) {
    let mut resume: Option<(Vec<u8>, i32, Vec<u8>)> = None;
    let mut left: Vec<Vec<u8>> = Vec::new();
    let dir = match keep {
        Some(d) => d.clone(),
        None => return (resume, left),
    };
    if !fresh {
        if let (Ok(md), Ok(place)) = (std::fs::read(format!("{}/page.md", dir)), std::fs::read(format!("{}/place", dir))) {
            let parts = lines(&place);
            if parts.len() >= 2 {
                resume = Some((md, number(&parts[0]) as i32, parts[1].clone()));
            }
        }
        if resume.is_none() {
            return (resume, left);
        }
    }
    if let Ok(list) = std::fs::read(format!("{}/tabs", dir)) {
        let all = lines(&list);
        if !all.is_empty() && all[0].starts_with(b"front ") {
            let front = if fresh { -1 } else { number(&all[0][6..]) };
            let mut k = 1;
            while k < all.len() {
                let i = (k - 1) as i64;
                if !all[k].is_empty() {
                    if fresh || i < front {
                        left.push(all[k].clone());
                    } else if i > front {
                        more.push(all[k].clone());
                    }
                }
                k += 1;
            }
        }
    }
    (resume, left)
}

impl Browser {
    /// Keeps the page and the place, for the next run or build.
    pub(crate) fn keep_page(&mut self) {
        if let Some(dir) = self.keep.clone() {
            save(&dir, "page.md", self.page.source());
            self.saved = (-1, Vec::new());
            self.keep_place();
        }
    }

    pub(crate) fn keep_place(&mut self) {
        if let Some(dir) = self.keep.clone() {
            if self.saved.0 != self.scroll || self.saved.1 != self.address {
                let mut place = format!("{}\n", self.scroll).into_bytes();
                place.extend_from_slice(&self.address);
                place.push(b'\n');
                save(&dir, "place", &place);
                self.saved = (self.scroll, self.address.clone());
            }
        }
    }

    /// In development, keeps the tabs' addresses in DIR/tabs (the one in front first named), so that the next
    /// build opens them again; the page in front comes back from page.md as before.
    pub(crate) fn keep_tabs(&mut self) {
        let dir = match self.keep.clone() {
            Some(d) => d,
            None => return,
        };
        // Not before the last build's tabs are open again: a build that came quickly after would read only these.
        if !self.tabs_back {
            return;
        }
        let mut list = format!("front {}\n", self.current).into_bytes();
        let mut k = 0;
        while k < self.tabs.len() {
            let a = if k == self.current {
                if self.blank { self.tabs[k].asked.clone() } else { self.address.clone() }
            } else if !self.tabs[k].address.is_empty() {
                self.tabs[k].address.clone()
            } else {
                self.tabs[k].asked.clone()
            };
            if a.is_empty() {
                list.push(b'-');
            } else {
                list.extend_from_slice(&a);
            }
            list.push(b'\n');
            k += 1;
        }
        if list != self.saved_tabs {
            save(&dir, "tabs", &list);
            self.saved_tabs = list;
        }
    }
}
