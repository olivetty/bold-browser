// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The tools that drive lector's windows, `lector --mcp --window-tools` (docs/CONTROL.md): an agent opens, shows
//! and closes tabs, follows links, clicks and types in the page, presses keys, scrolls, reads the page as Markdown,
//! looks at it, runs a script in it, and reads its console, its network, the memory of the window and its helper,
//! and the debug panel. Each request goes to a window's control socket (src/control.rs), which does it through the
//! same calls as the person's keys and clicks; what only the page can do, lector-web does. The names follow the
//! two browser MCP servers best known, Playwright's and Chrome DevTools': a snapshot numbers the elements an agent
//! can act on, and a click or typing names one by its number.
use super::*;
use crate::control::{folder, registered};
use crate::unix;
use crate::web::fields;
use std::os::linux;

/// How long a window may take to answer: a page may take 30 s, and the helper's work after it.
const WAIT_MS: u128 = 90_000;

/// A connection to a window: its PID (0 for the one $LECTOR_CONTROL names), the socket, and what came unread.
pub(crate) struct Link {
    pid: u64,
    fd: u32,
    input: Vec<u8>,
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `data` in Base64 (RFC 4648), as MCP carries an image.
fn base64(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 3 * 4 + 4);
    let mut i = 0;
    while i + 3 <= data.len() {
        let n = (data[i] as u32) << 16 | (data[i + 1] as u32) << 8 | data[i + 2] as u32;
        out.push(BASE64[(n >> 18 & 63) as usize]);
        out.push(BASE64[(n >> 12 & 63) as usize]);
        out.push(BASE64[(n >> 6 & 63) as usize]);
        out.push(BASE64[(n & 63) as usize]);
        i += 3;
    }
    let left = data.len() - i;
    if left > 0 {
        let n = (data[i] as u32) << 16 | if left == 2 { (data[i + 1] as u32) << 8 } else { 0 };
        out.push(BASE64[(n >> 18 & 63) as usize]);
        out.push(BASE64[(n >> 12 & 63) as usize]);
        out.push(if left == 2 { BASE64[(n >> 6 & 63) as usize] } else { b'=' });
        out.push(b'=');
    }
    out
}

fn image_result(png: &[u8]) -> Vec<u8> {
    let mut b = b"{\"content\":[{\"type\":\"image\",\"mimeType\":\"image/png\",\"data\":\"".to_vec();
    b.extend_from_slice(&base64(png));
    b.extend_from_slice(b"\"}],\"isError\":false}");
    b
}

/// A boolean argument, or `default` if it is missing; None if it is no boolean.
fn flag(s: &[u8], object: Option<(usize, usize)>, key: &[u8], default: bool) -> Option<bool> {
    let (a, b) = match object {
        Some(o) => o,
        None => return Some(default),
    };
    match member(s, a, b, key) {
        None => Some(default),
        Some((x, y)) => {
            let v = &s[x..y];
            if v == b"true" {
                Some(true)
            } else if v == b"false" {
                Some(false)
            } else if v == b"null" {
                Some(default)
            } else {
                None
            }
        }
    }
}

/// A page's Markdown apart from its numbered links (`[n]: address` lines at its end), as `read` keeps them.
fn split_links(md: &[u8]) -> (Vec<u8>, Vec<Vec<u8>>) {
    let key = b"\n[1]: ";
    let mut at = None;
    let mut i = 0;
    while i + key.len() <= md.len() {
        if &md[i..i + key.len()] == key {
            at = Some(i);
        }
        i += 1;
    }
    let start = match at {
        Some(a) => a,
        None => return (md.to_vec(), Vec::new()),
    };
    let mut urls = Vec::new();
    for line in md[start + 1..].split(|&c| c == b'\n') {
        if line.is_empty() {
            continue;
        }
        let want = format!("[{}]: ", urls.len() + 1);
        if !line.starts_with(want.as_bytes()) {
            return (md.to_vec(), Vec::new());
        }
        urls.push(line[want.len()..].to_vec());
    }
    (md[..start + 1].to_vec(), urls)
}

/// Whether process `pid` still runs.
fn alive(pid: u64) -> bool {
    std::fs::read(format!("/proc/{}/stat", pid)).is_ok()
}

/// Sends all of `data` on a socket; MSG_NOSIGNAL keeps a window that went from ending this server.
fn send_all(fd: u32, data: &[u8]) -> bool {
    let mut done = 0;
    while done < data.len() {
        let n = linux::sendto(fd, &data[done..], 0x4000, None, 0);
        if n == -4 {
            continue;
        }
        if n <= 0 {
            return false;
        }
        done += n as usize;
    }
    true
}

impl Server {
    /// The windows that listen, newest last: their PIDs, or 0 for the one $LECTOR_CONTROL names.
    fn listening(&self) -> Vec<u64> {
        if std::env::var("LECTOR_CONTROL").is_ok() {
            return vec![0];
        }
        registered().into_iter().filter(|&p| alive(p)).collect()
    }

    /// The window to act on: the one named, else the one used last, else the newest.
    fn choose(&self, named: Option<u64>) -> Result<u64, String> {
        let open = self.listening();
        if let Some(n) = named {
            if open.contains(&n) {
                return Ok(n);
            }
            return Err(format!("no lector window with process number {} listens: see window_list", n));
        }
        if open.contains(&self.last) {
            return Ok(self.last);
        }
        match open.last() {
            Some(&p) => Ok(p),
            None => Err(String::from(
                "No lector window listens for an agent. Start lector from its icon (or `lector --window`): each window listens unless LECTOR_CONTROL=off.",
            )),
        }
    }

    /// The connection to window `pid`, made if need be: its index in `links`.
    fn link(&mut self, pid: u64) -> Result<usize, String> {
        let mut k = 0;
        while k < self.links.len() {
            if self.links[k].pid == pid {
                return Ok(k);
            }
            k += 1;
        }
        let path = match std::env::var("LECTOR_CONTROL") {
            Ok(p) => p,
            Err(_) => match folder() {
                Some(d) => format!("{}/window-{}.sock", d, pid),
                None => return Err(String::from("XDG_RUNTIME_DIR is not set, so no window can be found")),
            },
        };
        match unix::connect(path.as_bytes()) {
            Ok(fd) => {
                self.links.push(Link { pid, fd, input: Vec::new() });
                Ok(self.links.len() - 1)
            }
            Err(e) => Err(format!("cannot reach the window through {}: {}", path, unix::error_name(e))),
        }
    }

    /// Asks window `pid`: the answer's kind (text, png, error) and body.
    fn ask_window(&mut self, pid: u64, request: &[&[u8]], body: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
        self.asked += 1;
        let id = format!("{}", self.asked);
        let mut out = id.as_bytes().to_vec();
        for f in request {
            out.push(b'\t');
            for &c in *f {
                out.push(if c < b' ' { b' ' } else { c });
            }
        }
        out.extend_from_slice(format!("\t{}\n", body.len()).as_bytes());
        out.extend_from_slice(body);
        let mut k = self.link(pid)?;
        if !send_all(self.links[k].fd, &out) {
            // The window went or was replaced: once more, on a new connection.
            self.links.remove(k);
            k = self.link(pid)?;
            if !send_all(self.links[k].fd, &out) {
                self.links.remove(k);
                return Err(String::from("the window went"));
            }
        }
        self.last = pid;
        let started = Instant::now();
        let mut buffer = vec![0u8; 1 << 16];
        loop {
            // An answer whole in what came: its line, then its body.
            let input = &self.links[k].input;
            if let Some(end) = input.iter().position(|&c| c == b'\n') {
                let f = fields(&input[..end]);
                let length = if f.len() >= 3 { crate::web::number(&f[2]) as usize } else { 0 };
                if input.len() >= end + 1 + length {
                    let body = input[end + 1..end + 1 + length].to_vec();
                    let mine = f.len() >= 3 && f[0] == id.as_bytes();
                    let kind = if f.len() >= 2 { f[1].clone() } else { Vec::new() };
                    self.links[k].input.drain(..end + 1 + length);
                    if mine {
                        return Ok((kind, body));
                    }
                    // The answer to a request that timed out before: passed over.
                    continue;
                }
            }
            let spent = started.elapsed().as_millis();
            if spent >= WAIT_MS {
                return Err(String::from("the window did not answer in 90 s"));
            }
            let fd = self.links[k].fd;
            if !unix::readable(fd, (WAIT_MS - spent) as u32) {
                continue;
            }
            let n = unix::read(fd, &mut buffer);
            if n <= 0 {
                self.links.remove(k);
                return Err(String::from("the window went before it answered"));
            }
            self.links[k].input.extend_from_slice(&buffer[..n as usize]);
        }
    }

    /// The answer to window tool `name`, as a tools/call result.
    pub(crate) fn drive(&mut self, name: &[u8], line: &[u8], args: Option<(usize, usize)>) -> Vec<u8> {
        if let Some((a, _)) = args {
            if line[a] != b'{' {
                return tool_result(b"The arguments must be an object.", true);
            }
        }
        let named = match arg(line, args, b"window") {
            Arg::Number(n) => Some(n),
            Arg::Missing => None,
            _ => return tool_result(b"window must be a process number from window_list.", true),
        };
        if name == b"window_list" {
            return self.list();
        }
        let pid = match self.choose(named) {
            Ok(p) => p,
            Err(e) => return tool_result(e.as_bytes(), true),
        };
        let number = |key: &[u8]| -> Option<u64> {
            match arg(line, args, key) {
                Arg::Number(n) => Some(n),
                _ => None,
            }
        };
        let text = |key: &[u8]| -> Option<Vec<u8>> {
            match arg(line, args, key) {
                Arg::Text(t) => Some(t),
                _ => None,
            }
        };
        let t = Instant::now();
        let mut body: Vec<u8> = Vec::new();
        let request: Vec<Vec<u8>> = match name {
            b"window_tabs" => vec![b"tabs".to_vec()],
            b"window_open" => {
                let url = match text(b"url") {
                    Some(u) => u,
                    None => return tool_result(b"Missing url: give the page's address, such as https://example.com/.", true),
                };
                let (new_tab, behind) = match (flag(line, args, b"new_tab", true), flag(line, args, b"background", false)) {
                    (Some(a), Some(b)) => (a, b),
                    _ => return tool_result(b"new_tab and background must be true or false.", true),
                };
                vec![b"open".to_vec(), url, if new_tab { b"1".to_vec() } else { b"0".to_vec() }, if behind { b"1".to_vec() } else { b"0".to_vec() }]
            }
            b"window_select" | b"window_close" => match number(b"tab") {
                Some(n) => vec![if name == b"window_select" { b"select".to_vec() } else { b"close".to_vec() }, format!("{}", n).into_bytes()],
                None => return tool_result(b"tab must be a tab's number from window_tabs, from 1.", true),
            },
            b"window_navigate" => match text(b"action") {
                Some(a) => vec![b"navigate".to_vec(), a],
                None => return tool_result(b"action must be back, forward, reload or stop.", true),
            },
            b"window_read" => vec![b"read".to_vec()],
            b"window_snapshot" => vec![b"snapshot".to_vec()],
            b"window_click" => match (number(b"element"), number(b"link")) {
                (Some(e), None) => {
                    let button = text(b"button").unwrap_or(b"left".to_vec());
                    if button != b"left" && button != b"middle" && button != b"right" {
                        return tool_result(b"button is left, middle or right.", true);
                    }
                    vec![b"click".to_vec(), format!("{}", e).into_bytes(), button]
                }
                (None, Some(l)) => vec![b"follow".to_vec(), format!("{}", l).into_bytes()],
                _ => return tool_result(b"Give either element (from window_snapshot) or link (from window_read).", true),
            },
            b"window_hover" => match number(b"element") {
                Some(e) => vec![b"hover".to_vec(), format!("{}", e).into_bytes()],
                None => return tool_result(b"element must be a number from window_snapshot.", true),
            },
            b"window_type" => {
                body = match text(b"text") {
                    Some(t) => t,
                    None => return tool_result(b"Missing text: what to type.", true),
                };
                let submit = match flag(line, args, b"submit", false) {
                    Some(s) => s,
                    None => return tool_result(b"submit must be true or false.", true),
                };
                let element = number(b"element").unwrap_or(0);
                vec![b"type".to_vec(), format!("{}", element).into_bytes(), if submit { b"1".to_vec() } else { b"0".to_vec() }]
            }
            b"window_press" => match text(b"key") {
                Some(k) => vec![b"press".to_vec(), k],
                None => return tool_result(b"Missing key, such as Enter or Control+a.", true),
            },
            b"window_scroll" => {
                let pixels = number(b"pixels").unwrap_or(600);
                let to = match text(b"direction") {
                    None => format!("{}", pixels).into_bytes(),
                    Some(d) => match d.as_slice() {
                        b"down" => format!("{}", pixels).into_bytes(),
                        b"up" => format!("-{}", pixels).into_bytes(),
                        b"top" => b"top".to_vec(),
                        b"bottom" => b"bottom".to_vec(),
                        _ => return tool_result(b"direction must be down, up, top or bottom.", true),
                    },
                };
                vec![b"scroll".to_vec(), to]
            }
            b"window_screenshot" => vec![b"screenshot".to_vec()],
            b"window_eval" => {
                body = match text(b"script") {
                    Some(s) => s,
                    None => return tool_result(b"Missing script: a function's body, such as `return document.title`.", true),
                };
                vec![b"eval".to_vec()]
            }
            b"window_console" => vec![b"console".to_vec()],
            b"window_network" => vec![b"network".to_vec()],
            b"window_resources" => vec![b"resources".to_vec()],
            b"window_debug" => vec![b"debug".to_vec(), text(b"section").unwrap_or_default()],
            _ => {
                let mut m = b"Unknown tool: ".to_vec();
                m.extend_from_slice(name);
                return tool_result(&m, true);
            }
        };
        let fields: Vec<&[u8]> = request.iter().map(|f| f.as_slice()).collect();
        let answer = self.ask_window(pid, &fields, &body);
        eprintln!(
            "lector: {} on window {}: {} in {:.0} ms",
            String::from_utf8_lossy(name),
            pid,
            match &answer {
                Ok((kind, b)) => format!("{} {} bytes", String::from_utf8_lossy(kind), b.len()),
                Err(e) => e.clone(),
            },
            t.elapsed().as_secs_f64() * 1000.0
        );
        match answer {
            Err(e) => tool_result(e.as_bytes(), true),
            Ok((kind, b)) => {
                if kind == b"png" {
                    image_result(&b)
                } else if kind == b"error" {
                    tool_result(&b, true)
                } else if name == b"window_read" {
                    tool_result(&self.read_part(line, args, &b), false)
                } else {
                    tool_result(&b, false)
                }
            }
        }
    }

    /// The part of the front tab's Markdown that window_read asked for, as `read` gives a page's parts.
    fn read_part(&self, line: &[u8], args: Option<(usize, usize)>, answer: &[u8]) -> Vec<u8> {
        let start = match arg(line, args, b"start") {
            Arg::Number(n) => n as usize,
            _ => 0,
        };
        let max = match arg(line, args, b"max_length") {
            Arg::Number(n) if n as usize >= MIN_LENGTH && n as usize <= MAX_LENGTH => n as usize,
            _ => DEFAULT_LENGTH,
        };
        // The window's answer: its state, a blank line, then the Markdown with its numbered links.
        let mut cut = 0;
        while cut + 1 < answer.len() && !(answer[cut] == b'\n' && answer[cut + 1] == b'\n') {
            cut += 1;
        }
        let head = &answer[..cut + 1];
        let md = if cut + 2 <= answer.len() { &answer[cut + 2..] } else { &answer[answer.len()..] };
        let mut url = Vec::new();
        for l in head.split(|&c| c == b'\n') {
            if l.starts_with(b"address: ") {
                url = l[9..].to_vec();
            }
        }
        let (text, urls) = split_links(md);
        let mut all = head.to_vec();
        all.push(b'\n');
        all.extend_from_slice(&text);
        let page = Fetched { text: all, urls, url, status: 200, bytes: md.len() };
        part(&page, start, max)
    }

    /// window_list: each window that listens, with its front tab.
    fn list(&mut self) -> Vec<u8> {
        let open = self.listening();
        let last = self.last;
        if open.is_empty() {
            return tool_result(b"No lector window listens for an agent. Start lector from its icon (or `lector --window`).", false);
        }
        let mut out = format!("{} lector windows listen\n", open.len()).into_bytes();
        for pid in open {
            let state = match self.ask_window(pid, &[b"state"], b"") {
                Ok((_, b)) => b,
                Err(e) => e.into_bytes(),
            };
            out.extend_from_slice(format!("\nwindow {}:\n", pid).as_bytes());
            out.extend_from_slice(&state);
        }
        self.last = last;
        tool_result(&out, false)
    }
}
