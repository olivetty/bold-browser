// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! HTTP/1.1 GET over TCP or TLS, with redirects followed.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Instant;

use crate::tls;

pub struct Url {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

fn lower(c: u8) -> u8 {
    if c >= b'A' && c <= b'Z' { c + 32 } else { c }
}

fn starts_ci(s: &[u8], p: &[u8]) -> bool {
    if s.len() < p.len() {
        return false;
    }
    let mut i = 0;
    while i < p.len() {
        if lower(s[i]) != p[i] {
            return false;
        }
        i += 1;
    }
    true
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

pub fn parse_url(url: &[u8]) -> Result<Url, String> {
    let (https, rest) = if starts_ci(url, b"https://") {
        (true, &url[8..])
    } else if starts_ci(url, b"http://") {
        (false, &url[7..])
    } else {
        return Err(format!("not an http or https address: {}", text(url)));
    };
    let mut end = 0;
    while end < rest.len() && rest[end] != b'/' && rest[end] != b'?' && rest[end] != b'#' {
        end += 1;
    }
    let mut authority = &rest[..end];
    let mut path = Vec::new();
    let mut k = end;
    while k < rest.len() && rest[k] != b'#' {
        path.push(rest[k]);
        k += 1;
    }
    if path.is_empty() || path[0] != b'/' {
        path.insert(0, b'/');
    }
    let mut at = 0;
    while at < authority.len() {
        if authority[at] == b'@' {
            authority = &authority[at + 1..];
            at = 0;
            continue;
        }
        at += 1;
    }
    let mut port: u16 = if https { 443 } else { 80 };
    let mut host_end = authority.len();
    let mut c = 0;
    while c < authority.len() {
        if authority[c] == b':' {
            host_end = c;
            let mut v: u32 = 0;
            let mut d = c + 1;
            while d < authority.len() && authority[d] >= b'0' && authority[d] <= b'9' && v < 65536 {
                v = v * 10 + (authority[d] - b'0') as u32;
                d += 1;
            }
            if v == 0 || v > 65535 {
                return Err(format!("not a valid port in {}", text(url)));
            }
            port = v as u16;
            break;
        }
        c += 1;
    }
    let mut host = Vec::new();
    let mut h = 0;
    while h < host_end {
        host.push(lower(authority[h]));
        h += 1;
    }
    if host.is_empty() {
        return Err(format!("no host in {}", text(url)));
    }
    Ok(Url { https, host: text(&host), port, path: text(&path) })
}

pub struct Timing {
    pub connect_ms: f64,
    pub handshake_ms: f64,
    pub transfer_ms: f64,
    pub bytes: usize,
    pub suite: u16,
    pub redirects: usize,
}

pub struct Response {
    pub url: Vec<u8>,
    pub status: u16,
    pub content_type: Vec<u8>,
    pub body: Vec<u8>,
}

fn find(s: &[u8], p: &[u8]) -> Option<usize> {
    if s.len() < p.len() {
        return None;
    }
    let mut i = 0;
    while i + p.len() <= s.len() {
        let mut k = 0;
        while k < p.len() && s[i + k] == p[k] {
            k += 1;
        }
        if k == p.len() {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn trim(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && (s[a] == b' ' || s[a] == b'\t') {
        a += 1;
    }
    while b > a && (s[b - 1] == b' ' || s[b - 1] == b'\t' || s[b - 1] == b'\r') {
        b -= 1;
    }
    &s[a..b]
}

fn dechunk(body: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut p = 0;
    loop {
        let line_end = match find(&body[p..], b"\r\n") {
            Some(e) => p + e,
            None => return Err(String::from("the response's chunked body is cut short")),
        };
        let mut size: usize = 0;
        let mut k = p;
        while k < line_end {
            let c = lower(body[k]);
            let d = if c >= b'0' && c <= b'9' {
                (c - b'0') as usize
            } else if c >= b'a' && c <= b'f' {
                (c - b'a' + 10) as usize
            } else {
                break;
            };
            if size > (1 << 40) {
                return Err(String::from("the response has a chunk that is too large"));
            }
            size = size * 16 + d;
            k += 1;
        }
        p = line_end + 2;
        if size == 0 {
            return Ok(out);
        }
        if body.len() - p < size {
            return Err(String::from("the response's chunked body is cut short"));
        }
        out.extend_from_slice(&body[p..p + size]);
        p += size;
        if body.len() - p >= 2 && body[p] == b'\r' {
            p += 2;
        }
    }
}

fn ms(since: &Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// One request, no redirects. The raw status, headers and body.
fn request(url: &Url, timing: &mut Timing) -> Result<Vec<u8>, String> {
    let mut req = Vec::new();
    req.extend_from_slice(b"GET ");
    req.extend_from_slice(url.path.as_bytes());
    req.extend_from_slice(b" HTTP/1.1\r\nHost: ");
    req.extend_from_slice(url.host.as_bytes());
    if (url.https && url.port != 443) || (!url.https && url.port != 80) {
        req.extend_from_slice(format!(":{}", url.port).as_bytes());
    }
    req.extend_from_slice(
        b"\r\nUser-Agent: lector/0.1 (+https://github.com/olivetty/lector)\r\n\
Accept: text/html, text/markdown;q=0.9, text/plain;q=0.8, */*;q=0.5\r\n\
Accept-Encoding: identity\r\nConnection: close\r\n\r\n",
    );

    let start = Instant::now();
    let tcp = match TcpStream::connect((url.host.as_str(), url.port)) {
        Ok(t) => t,
        Err(e) => return Err(format!("cannot connect to {}:{}: {}", url.host, url.port, e)),
    };
    timing.connect_ms += ms(&start);
    let mut raw = Vec::new();
    if url.https {
        let start = Instant::now();
        let mut t = tls::connect(&url.host, tcp)?;
        timing.handshake_ms += ms(&start);
        timing.suite = t.suite;
        let start = Instant::now();
        t.write_all(&req)?;
        t.read_to_end(&mut raw)?;
        timing.transfer_ms += ms(&start);
    } else {
        let mut tcp = tcp;
        let start = Instant::now();
        if let Err(e) = tcp.write_all(&req) {
            return Err(format!("writing to the server failed: {}", e));
        }
        if let Err(e) = tcp.read_to_end(&mut raw) {
            return Err(format!("reading from the server failed: {}", e));
        }
        timing.transfer_ms += ms(&start);
    }
    timing.bytes += raw.len();
    Ok(raw)
}

/// Resolves `location` against `base`, both absolute or root-relative.
fn join(base: &[u8], location: &[u8]) -> Vec<u8> {
    crate::resolve(base, location)
}

pub fn get(address: &[u8], timing: &mut Timing) -> Result<Response, String> {
    let mut current = address.to_vec();
    loop {
        let url = parse_url(&current)?;
        let raw = request(&url, timing)?;
        let head_end = match find(&raw, b"\r\n\r\n") {
            Some(e) => e,
            None => return Err(String::from("the server's answer has no complete header")),
        };
        let head = &raw[..head_end];
        let rest = &raw[head_end + 4..];
        if head.len() < 12 || !starts_ci(head, b"http/1.") {
            return Err(String::from("the server's answer is not HTTP/1.x"));
        }
        let mut status: u16 = 0;
        let mut k = 9;
        while k < 12 && head[k] >= b'0' && head[k] <= b'9' {
            status = status * 10 + (head[k] - b'0') as u16;
            k += 1;
        }
        let mut chunked = false;
        let mut length: Option<usize> = None;
        let mut location: Vec<u8> = Vec::new();
        let mut content_type: Vec<u8> = Vec::new();
        let mut encoding: Vec<u8> = Vec::new();
        let mut line_start = match find(head, b"\r\n") {
            Some(e) => e + 2,
            None => head.len(),
        };
        while line_start < head.len() {
            let line_end = match find(&head[line_start..], b"\r\n") {
                Some(e) => line_start + e,
                None => head.len(),
            };
            let line = &head[line_start..line_end];
            if let Some(colon) = find(line, b":") {
                let name = trim(&line[..colon]);
                let value = trim(&line[colon + 1..]);
                if starts_ci(name, b"transfer-encoding") && name.len() == 17 {
                    let mut lowered = Vec::new();
                    let mut i = 0;
                    while i < value.len() {
                        lowered.push(lower(value[i]));
                        i += 1;
                    }
                    chunked = find(&lowered, b"chunked").is_some();
                } else if starts_ci(name, b"content-length") && name.len() == 14 {
                    let mut v: usize = 0;
                    let mut i = 0;
                    while i < value.len() && value[i] >= b'0' && value[i] <= b'9' && v < (1 << 40) {
                        v = v * 10 + (value[i] - b'0') as usize;
                        i += 1;
                    }
                    length = Some(v);
                } else if starts_ci(name, b"location") && name.len() == 8 {
                    location = value.to_vec();
                } else if starts_ci(name, b"content-type") && name.len() == 12 {
                    content_type = value.to_vec();
                } else if starts_ci(name, b"content-encoding") && name.len() == 16 {
                    encoding = value.to_vec();
                }
            }
            line_start = line_end + 2;
        }
        if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308) && !location.is_empty() {
            if timing.redirects >= 5 {
                return Err(String::from("too many redirects"));
            }
            timing.redirects += 1;
            current = join(&current, &location);
            continue;
        }
        if !encoding.is_empty() && !starts_ci(&encoding, b"identity") {
            return Err(format!("the server sent a compressed body ({}), which lector cannot read yet", text(&encoding)));
        }
        let body = if chunked {
            dechunk(rest)?
        } else {
            match length {
                Some(n) => {
                    if rest.len() < n {
                        return Err(String::from("the server's answer is shorter than it said"));
                    }
                    rest[..n].to_vec()
                }
                None => rest.to_vec(),
            }
        };
        return Ok(Response { url: current, status, content_type, body });
    }
}
