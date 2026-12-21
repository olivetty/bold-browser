// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The window's control socket, through which lector's MCP server (`lector --mcp --window-tools`) drives a window as
//! an agent would: tabs, addresses, clicks, typing, the page's Markdown, a picture of it, memory and the debug
//! panel's sections (docs/CONTROL.md). Each window listens on its own socket, $LECTOR_CONTROL or else
//! $XDG_RUNTIME_DIR/lector/window-PID.sock, which only this user can reach (the runtime folder is theirs alone,
//! mode 0700); LECTOR_CONTROL=off keeps it shut. The windows that listen write their PID in the file `windows`
//! beside the sockets, since Rattle's library cannot list a folder yet: the MCP server finds them there.
//! A thread accepts connections and one thread for each reads its requests into a queue, and wakes the window
//! through the loader's eventfd, as the helper's link does. The window answers each request in its own loop,
//! through the same calls as the person's keys and clicks: no input is faked.
//!
//! The protocol: a request is a line `ID<TAB>COMMAND<TAB>ARGUMENT...<TAB>LENGTH`, then LENGTH bytes (text to type,
//! a script); an answer is a line `ID<TAB>KIND<TAB>LENGTH`, then LENGTH bytes, KIND being text, png or error.
use crate::unix;
use crate::web::{fields, number};
use std::os::linux;
use std::sync::{Arc, Mutex};

/// A request: the connection to answer on, its number, the command and its arguments, and its body.
pub struct Asked {
    pub conn: u32,
    pub id: Vec<u8>,
    pub fields: Vec<Vec<u8>>,
    pub body: Vec<u8>,
}

pub struct Control {
    pub path: String,
    shared: Arc<Mutex<Vec<Asked>>>,
}

/// The threads' stack, as the loader's.
const STACK: usize = 8 << 20;

/// The socket's path: $LECTOR_CONTROL, else window-PID.sock in $XDG_RUNTIME_DIR/lector (made if missing); None
/// when it is off or there is no runtime folder.
pub fn socket_path() -> Option<String> {
    if let Ok(p) = std::env::var("LECTOR_CONTROL") {
        if p == "off" {
            return None;
        }
        return Some(p);
    }
    let dir = folder()?;
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    Some(format!("{}/window-{}.sock", dir, linux::getpid()))
}

/// $XDG_RUNTIME_DIR/lector, where the windows' sockets are.
pub fn folder() -> Option<String> {
    match std::env::var("XDG_RUNTIME_DIR") {
        Ok(d) => Some(format!("{}/lector", d)),
        Err(_) => None,
    }
}

/// The PIDs in the file `windows`, oldest first.
pub fn registered() -> Vec<u64> {
    let mut out = Vec::new();
    if let Some(dir) = folder() {
        if let Ok(text) = std::fs::read(format!("{}/windows", dir)) {
            for line in text.split(|&c| c == b'\n') {
                let n = number(line);
                if n > 0 && !out.contains(&n) {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// Writes the PIDs of the file `windows`, after adding or taking away this window's, and dropping those of windows
/// that ended.
fn register(add: bool) {
    let dir = match folder() {
        Some(d) => d,
        None => return,
    };
    let me = linux::getpid() as u64;
    let mut text = Vec::new();
    for n in registered() {
        if n != me && std::fs::read(format!("/proc/{}/stat", n)).is_ok() {
            text.extend_from_slice(format!("{}\n", n).as_bytes());
        }
    }
    if add {
        text.extend_from_slice(format!("{}\n", me).as_bytes());
    }
    let _ = std::fs::write(format!("{}/windows", dir), &text);
}

impl Control {
    /// Listens on the socket and starts the thread that accepts, which bumps `wake` after each request; None if it
    /// cannot.
    pub fn listen(wake: u32) -> Option<Control> {
        let path = socket_path()?;
        if path.len() > 107 {
            return None;
        }
        let _ = std::fs::remove_file(&path);
        // AF_UNIX, SOCK_STREAM.
        let made = linux::socket(1, 1, 0);
        if made < 0 {
            return None;
        }
        let fd = made as u32;
        let mut address = [0u8; 110];
        address[0] = 1;
        let bytes = path.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            address[2 + i] = bytes[i];
            i += 1;
        }
        let whole: &[u8] = &address;
        if linux::bind(fd, Some(whole), 110) < 0 {
            return None;
        }
        if linux::listen(fd, 8) < 0 {
            return None;
        }
        if std::env::var("LECTOR_CONTROL").is_err() {
            register(true);
        }
        let shared = Arc::new(Mutex::new(Vec::new()));
        let theirs = shared.clone();
        std::thread::spawn_detached_with_stack(STACK, move || accept_all(fd, theirs, wake));
        Some(Control { path, shared })
    }

    /// The requests since the last time.
    pub fn take(&mut self) -> Vec<Asked> {
        std::mem::replace(&mut *self.shared.lock().unwrap(), Vec::new())
    }

    /// Takes the socket's path away, as the window ends.
    pub fn remove(&self) {
        let _ = std::fs::remove_file(&self.path);
        if std::env::var("LECTOR_CONTROL").is_err() {
            register(false);
        }
    }
}

/// Answers request `id` on `conn`: KIND is text, png or error. A connection that went is passed over: MSG_NOSIGNAL
/// keeps its SIGPIPE from ending the window.
pub fn answer(conn: u32, id: &[u8], kind: &[u8], body: &[u8]) {
    let mut out = id.to_vec();
    out.push(b'\t');
    out.extend_from_slice(kind);
    out.extend_from_slice(format!("\t{}\n", body.len()).as_bytes());
    out.extend_from_slice(body);
    let mut done = 0;
    while done < out.len() {
        // MSG_NOSIGNAL.
        let n = linux::sendto(conn, &out[done..], 0x4000, None, 0);
        if n == -4 {
            continue;
        }
        if n <= 0 {
            return;
        }
        done += n as usize;
    }
}

fn accept_all(fd: u32, shared: Arc<Mutex<Vec<Asked>>>, wake: u32) {
    loop {
        let mut address = [0u8; 128];
        let mut length = 128u32.to_le_bytes();
        // SOCK_CLOEXEC.
        let conn = linux::accept4(fd, &mut address, &mut length, 0o2000000);
        if conn == -4 || conn == -103 {
            continue;
        }
        if conn < 0 {
            return;
        }
        let theirs = shared.clone();
        let c = conn as u32;
        std::thread::spawn_detached_with_stack(STACK, move || read_all(c, theirs, wake));
    }
}

fn read_all(conn: u32, shared: Arc<Mutex<Vec<Asked>>>, wake: u32) {
    let mut input: Vec<u8> = Vec::new();
    let mut buffer = vec![0u8; 65536];
    loop {
        let n = unix::read(conn, &mut buffer);
        if n <= 0 {
            return;
        }
        input.extend_from_slice(&buffer[..n as usize]);
        let mut came = false;
        loop {
            let mut end = 0;
            while end < input.len() && input[end] != b'\n' {
                end += 1;
            }
            if end == input.len() {
                break;
            }
            let mut f = fields(&input[..end]);
            if f.len() < 3 {
                input.drain(..end + 1);
                continue;
            }
            let length = number(&f[f.len() - 1]) as usize;
            if input.len() - (end + 1) < length {
                break;
            }
            let body = input[end + 1..end + 1 + length].to_vec();
            input.drain(..end + 1 + length);
            f.pop();
            let id = f.remove(0);
            shared.lock().unwrap().push(Asked { conn, id, fields: f, body });
            came = true;
        }
        if came {
            unix::bump(wake);
        }
    }
}
