// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The link to lector-web (tools/lector-web.py), the helper that shows pages through WebKitGTK in the window's
//! Human view and gives back each page's HTML after its scripts ran. lector starts no programs, so the helper runs
//! beside it and listens on a Unix socket, $LECTOR_WEB or else $XDG_RUNTIME_DIR/lector-web.sock. A thread reads
//! what the helper says into a queue and wakes the window through the loader's eventfd, as a finished page does.
//!
//! The protocol is the helper's (see its header): lines of fields split by tabs, and an HTML body after its line.
use crate::unix;
use std::sync::{Arc, Mutex};

/// What the helper said.
pub enum Said {
    /// A tab's view: its number, whether it is loading, whether it can go back and forward, its address, its title.
    State(u64, bool, bool, bool, Vec<u8>, Vec<u8>),
    /// A tab's page after its scripts ran: its number, its address, the HTML.
    Html(u64, Vec<u8>, Vec<u8>),
    /// A load failed: the tab's number, the address, why.
    Failed(u64, Vec<u8>, Vec<u8>),
    /// A page opened a window (target=_blank, window.open): its address, and the number of the helper's view that
    /// holds it already, related to the page that opened it (0 if none), for a new tab.
    NewTab(Vec<u8>, u64),
    /// A page closed its own window (window.close()): its tab's number, and that of the tab that opened it.
    CloseTab(u64, u64),
    /// The answer to a question of lector's control (control.rs): its number, its kind (text, png, error), its body.
    Answer(u64, Vec<u8>, Vec<u8>),
    /// The helper closed the socket.
    Gone,
}

pub struct Link {
    fd: u32,
    shared: Arc<Mutex<Vec<Said>>>,
}

/// The reading thread's stack, as the loader's.
const STACK: usize = 8 << 20;

/// The socket's path: $LECTOR_WEB, else lector-web.sock in $XDG_RUNTIME_DIR.
pub fn socket_path() -> Option<String> {
    if let Ok(p) = std::env::var("LECTOR_WEB") {
        return Some(p);
    }
    match std::env::var("XDG_RUNTIME_DIR") {
        Ok(d) => Some(format!("{}/lector-web.sock", d)),
        Err(_) => None,
    }
}

impl Link {
    /// Connects to the helper and starts the thread that reads it, which bumps `wake` after each message; None if
    /// no helper listens.
    pub fn connect(path: &str, wake: u32) -> Option<Link> {
        let fd = match unix::connect(path.as_bytes()) {
            Ok(fd) => fd,
            Err(_) => return None,
        };
        let shared = Arc::new(Mutex::new(Vec::new()));
        let theirs = shared.clone();
        std::thread::spawn_detached_with_stack(STACK, move || read_all(fd, theirs, wake));
        Some(Link { fd, shared })
    }

    /// Sends one line of fields; a byte below a space in a field becomes a space. Whether it went.
    pub fn send(&mut self, fields: &[&[u8]]) -> bool {
        let mut line = Vec::new();
        let mut k = 0;
        while k < fields.len() {
            if k > 0 {
                line.push(b'\t');
            }
            for &c in fields[k] {
                line.push(if c < b' ' { b' ' } else { c });
            }
            k += 1;
        }
        line.push(b'\n');
        unix::write_all(self.fd, &line).is_ok()
    }

    /// Sends one line of fields with LENGTH last, then `body`. Whether it went.
    pub fn send_body(&mut self, fields: &[&[u8]], body: &[u8]) -> bool {
        let mut line = Vec::new();
        let mut k = 0;
        while k < fields.len() {
            for &c in fields[k] {
                line.push(if c < b' ' { b' ' } else { c });
            }
            line.push(b'\t');
            k += 1;
        }
        line.extend_from_slice(format!("{}\n", body.len()).as_bytes());
        line.extend_from_slice(body);
        unix::write_all(self.fd, &line).is_ok()
    }

    /// What the helper said since the last time.
    pub fn take(&mut self) -> Vec<Said> {
        std::mem::replace(&mut *self.shared.lock().unwrap(), Vec::new())
    }
}

/// A decimal number, or 0.
pub fn number(s: &[u8]) -> u64 {
    let mut n: u64 = 0;
    for &c in s {
        if c < b'0' || c > b'9' || n > 1_000_000_000_000 {
            return 0;
        }
        n = n * 10 + (c - b'0') as u64;
    }
    n
}

/// The fields of a line.
pub fn fields(line: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i <= line.len() {
        if i == line.len() || line[i] == b'\t' {
            out.push(line[start..i].to_vec());
            start = i + 1;
        }
        i += 1;
    }
    out
}

/// The message at the start of `input`, and how many bytes it took; None until all of it is here.
fn parse(input: &[u8]) -> Option<(Option<Said>, usize)> {
    let mut end = 0;
    while end < input.len() && input[end] != b'\n' {
        end += 1;
    }
    if end == input.len() {
        return None;
    }
    let f = fields(&input[..end]);
    let what: &[u8] = &f[0];
    let get = |k: usize| -> Vec<u8> { if k < f.len() { f[k].clone() } else { Vec::new() } };
    if what == b"html" {
        let length = number(&get(3)) as usize;
        if input.len() - (end + 1) < length {
            return None;
        }
        let html = input[end + 1..end + 1 + length].to_vec();
        return Some((Some(Said::Html(number(&get(1)), get(2), html)), end + 1 + length));
    }
    if what == b"answer" {
        let length = number(&get(3)) as usize;
        if input.len() - (end + 1) < length {
            return None;
        }
        let body = input[end + 1..end + 1 + length].to_vec();
        return Some((Some(Said::Answer(number(&get(1)), get(2), body)), end + 1 + length));
    }
    let said = if what == b"state" {
        Some(Said::State(number(&get(1)), get(2) == b"1", get(3) == b"1", get(4) == b"1", get(5), get(6)))
    } else if what == b"failed" {
        Some(Said::Failed(number(&get(1)), get(2), get(3)))
    } else if what == b"newtab" {
        Some(Said::NewTab(get(1), number(&get(2))))
    } else if what == b"closetab" {
        Some(Said::CloseTab(number(&get(1)), number(&get(2))))
    } else {
        None
    };
    Some((said, end + 1))
}

/// The reading thread: reads until the helper closes the socket, leaving each message in the queue.
fn read_all(fd: u32, shared: Arc<Mutex<Vec<Said>>>, wake: u32) {
    let mut input: Vec<u8> = Vec::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let n = unix::read(fd, &mut buffer);
        if n <= 0 {
            shared.lock().unwrap().push(Said::Gone);
            unix::bump(wake);
            return;
        }
        input.extend_from_slice(&buffer[..n as usize]);
        let mut used = 0;
        let mut any = false;
        while let Some((said, took)) = parse(&input[used..]) {
            used += took;
            if let Some(s) = said {
                shared.lock().unwrap().push(s);
                any = true;
            }
        }
        if used > 0 {
            input.drain(..used);
        }
        if any {
            unix::bump(wake);
        }
    }
}
