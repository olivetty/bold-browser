// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! HTTP/1.1 GET over TCP or TLS, with redirects followed.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::brotli;
use crate::gzip;
use crate::h2;
use crate::tls;
use crate::zstd;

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
    /// "HTTP/2" or "HTTP/1.1": what the last server spoke.
    pub protocol: &'static str,
    /// The last answer's Content-Encoding, empty if none.
    pub encoding: String,
    pub connect_ms: f64,
    pub handshake_ms: f64,
    pub transfer_ms: f64,
    pub bytes: usize,
    pub suite: u16,
    /// The TLS version, key exchange and cipher, for -v.
    pub tls: String,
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
/// Whether an address belongs to the public internet: not this computer, not a private or shared network, not a
/// link-local, documentation, benchmarking, multicast or reserved range. The ranges are those that IANA's
/// special-purpose registries mark not globally reachable (IPv4 updated 2026-12-08, IPv6 2025-10-09); the IETF
/// blocks 192.0.0.0/24 and 2001::/23 are refused whole, though a few anycast services in them are reachable, since
/// none serves web pages. An agent's tool must not be turned against the machine it runs on or the network around
/// it.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4.octets()),
        IpAddr::V6(v6) => {
            let o = v6.octets();
            let s = v6.segments();
            // IPv4 written as IPv6 (::ffff:a.b.c.d, ::a.b.c.d, 64:ff9b::a.b.c.d) is judged as the IPv4 address.
            let mapped = s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && (s[5] == 0xffff || s[5] == 0);
            let nat64 = s[0] == 0x64 && s[1] == 0xff9b && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0;
            if mapped || nat64 {
                return public_v4([o[12], o[13], o[14], o[15]]);
            }
            if s[0] == 0x2002 {
                return public_v4([o[2], o[3], o[4], o[5]]); // 6to4 carries an IPv4 address
            }
            if s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1 {
                return false; // 64:ff9b:1::/48, NAT64 for local use
            }
            if s[0] == 0x100 && s[1] == 0 && s[2] == 0 && s[3] <= 1 {
                return false; // 100::/64 discard-only, 100:0:0:1::/64 dummy
            }
            if s[0] == 0x3fff && (s[1] & 0xf000) == 0 {
                return false; // 3fff::/20, documentation
            }
            if s[0] == 0x5f00 {
                return false; // 5f00::/16, segment routing
            }
            if (o[0] & 0xfe) == 0xfc {
                return false; // fc00::/7, unique local
            }
            if o[0] == 0xfe && (o[1] & 0xc0) == 0x80 {
                return false; // fe80::/10, link-local
            }
            if o[0] == 0xff {
                return false; // multicast
            }
            if s[0] == 0x2001 && s[1] == 0x0db8 {
                return false; // documentation
            }
            if s[0] == 0x2001 && s[1] < 0x200 {
                return false; // 2001::/23, IETF protocol assignments
            }
            true
        }
    }
}

fn public_v4(o: [u8; 4]) -> bool {
    let (a, b, c) = (o[0], o[1], o[2]);
    !(a == 0
        || a == 10
        || a == 127
        || a >= 224
        || (a == 100 && b >= 64 && b < 128)
        || (a == 169 && b == 254)
        || (a == 172 && b >= 16 && b < 32)
        || (a == 192 && b == 168)
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113))
}

/// The addresses of a host that lector may connect to, in the resolver's order. With `public_only`, only public
/// addresses are kept, and lector connects to those very addresses, so that a second lookup cannot give another (DNS
/// rebinding).
fn addresses_of(url: &Url, public_only: bool) -> Result<Vec<SocketAddr>, String> {
    let all = match (url.host.as_str(), url.port).to_socket_addrs() {
        Ok(a) => a,
        Err(e) => return Err(format!("cannot find the address of {}: {}", url.host, e)),
    };
    let mut usable = Vec::new();
    let mut refused: Option<SocketAddr> = None;
    for address in all {
        if !public_only || is_public(address.ip()) {
            usable.push(address);
        } else if refused.is_none() {
            refused = Some(address);
        }
    }
    if !usable.is_empty() {
        return Ok(usable);
    }
    match refused {
        Some(a) => Err(format!(
            "refused: {} is at {}, which is not a public address (start lector with --allow-private to read it)",
            url.host,
            a.ip()
        )),
        None => Err(format!("cannot find the address of {}", url.host)),
    }
}

/// The encodings lector can unpack, which it asks for: Chrome's list.
const ACCEPT_ENCODING: &[u8] = b"gzip, deflate, br, zstd";
/// The most a body may unpack to, as gzip.rs allows.
const UNPACKED_LIMIT: usize = 256 << 20;

/// lector's own name, and a preference for Markdown and plain text. Sent with LECTOR_IDENTITY=lector.
const LECTOR_HEADERS: &[u8] = b"\r\nUser-Agent: lector/0.1 (+https://github.com/olivetty/lector)\r\n\
Accept: text/html, text/markdown;q=0.9, text/plain;q=0.8, */*;q=0.5\r\n\
Accept-Encoding: gzip, deflate, br, zstd\r\nConnection: close\r\n\r\n";

/// The headers of Chrome 159 on Linux opening a page, in its order, as captured from Google Chrome 159.0.8154.58 by a
/// local server (docs/CHROME.md). One differs: Connection (Chrome keeps the connection open). Over HTTP/2, which most
/// servers choose, lector sends Chrome's headers exactly (chrome_h2_headers).
const CHROME_HEADERS: &[u8] = b"\r\nConnection: close\r\n\
sec-ch-ua: \"Google Chrome\";v=\"159\", \"Not/A)Brand\";v=\"8\", \"Chromium\";v=\"159\"\r\n\
sec-ch-ua-mobile: ?0\r\n\
sec-ch-ua-platform: \"Linux\"\r\n\
Upgrade-Insecure-Requests: 1\r\n\
User-Agent: Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36\r\n\
Accept: text/html,application/xhtml+xml,application/xml;q=0.9,image/jxl,image/avif,image/webp,image/apng,*/*;q=0.8,\
application/signed-exchange;v=b3;q=0.7\r\n\
Sec-Fetch-Site: none\r\n\
Sec-Fetch-Mode: navigate\r\n\
Sec-Fetch-User: ?1\r\n\
Sec-Fetch-Dest: document\r\n\
Accept-Encoding: gzip, deflate, br, zstd\r\n\
Accept-Language: en-US,en;q=0.9\r\n\r\n";

/// The same headers as CHROME_HEADERS, for HTTP/2: in lower case, without Connection, and with priority (RFC 9218)
/// last, as Chrome 159 sends them (docs/CHROME.md).
fn chrome_h2_headers() -> Vec<(Vec<u8>, Vec<u8>)> {
    let list: [(&[u8], &[u8]); 13] = [
        (b"sec-ch-ua", b"\"Google Chrome\";v=\"159\", \"Not/A)Brand\";v=\"8\", \"Chromium\";v=\"159\""),
        (b"sec-ch-ua-mobile", b"?0"),
        (b"sec-ch-ua-platform", b"\"Linux\""),
        (b"upgrade-insecure-requests", b"1"),
        (
            b"user-agent",
            b"Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",
        ),
        (
            b"accept",
            b"text/html,application/xhtml+xml,application/xml;q=0.9,image/jxl,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7",
        ),
        (b"sec-fetch-site", b"none"),
        (b"sec-fetch-mode", b"navigate"),
        (b"sec-fetch-user", b"?1"),
        (b"sec-fetch-dest", b"document"),
        (b"accept-encoding", ACCEPT_ENCODING),
        (b"accept-language", b"en-US,en;q=0.9"),
        (b"priority", b"u=0, i"),
    ];
    let mut out = Vec::new();
    let mut i = 0;
    while i < list.len() {
        out.push((list[i].0.to_vec(), list[i].1.to_vec()));
        i += 1;
    }
    out
}

/// lector's own headers for HTTP/2 (LECTOR_IDENTITY=lector).
fn lector_h2_headers() -> Vec<(Vec<u8>, Vec<u8>)> {
    vec![
        (b"user-agent".to_vec(), b"lector/0.1 (+https://github.com/olivetty/lector)".to_vec()),
        (b"accept".to_vec(), b"text/html, text/markdown;q=0.9, text/plain;q=0.8, */*;q=0.5".to_vec()),
        (b"accept-encoding".to_vec(), ACCEPT_ENCODING.to_vec()),
    ]
}

/// The largest body lector takes over HTTP/2, before unpacking.
const MAX_BODY: usize = 64 << 20;

/// An answer as it came: its status, the headers lector uses, and its body before unpacking.
struct Reply {
    status: u16,
    location: Vec<u8>,
    content_type: Vec<u8>,
    encoding: Vec<u8>,
    body: Vec<u8>,
}

fn request(url: &Url, timing: &mut Timing, public_only: bool) -> Result<Reply, String> {
    let mut req = Vec::new();
    req.extend_from_slice(b"GET ");
    req.extend_from_slice(url.path.as_bytes());
    req.extend_from_slice(b" HTTP/1.1\r\nHost: ");
    req.extend_from_slice(url.host.as_bytes());
    if (url.https && url.port != 443) || (!url.https && url.port != 80) {
        req.extend_from_slice(format!(":{}", url.port).as_bytes());
    }
    if lector_identity() {
        req.extend_from_slice(LECTOR_HEADERS);
    } else {
        req.extend_from_slice(CHROME_HEADERS);
    }

    let start = Instant::now();
    // Each address in turn, as browsers do: on a machine without an IPv6 route, an IPv6 address fails at once and
    // the next one is tried.
    let mut tcp: Option<TcpStream> = None;
    let mut failure = String::new();
    for address in addresses_of(url, public_only)? {
        match TcpStream::connect_timeout(&address, Duration::from_secs(10)) {
            Ok(t) => {
                tcp = Some(t);
                break;
            }
            Err(e) => failure = format!("{} ({})", e, address.ip()),
        }
    }
    let tcp = match tcp {
        Some(t) => t,
        None => return Err(format!("cannot connect to {}:{}: {}", url.host, url.port, failure)),
    };
    // A server that stops answering ends the read after 30 seconds instead of holding lector forever.
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(30)));
    timing.connect_ms += ms(&start);
    let mut raw = Vec::new();
    timing.protocol = "HTTP/1.1";
    if url.https {
        let start = Instant::now();
        let mut t = tls::connect(&url.host, tcp, true)?;
        timing.handshake_ms += ms(&start);
        timing.suite = t.suite;
        timing.tls = t.describe();
        let start = Instant::now();
        if t.alpn == b"h2" {
            timing.protocol = "HTTP/2";
            let mut authority = url.host.as_bytes().to_vec();
            if url.port != 443 {
                authority.extend_from_slice(format!(":{}", url.port).as_bytes());
            }
            let headers = if lector_identity() { lector_h2_headers() } else { chrome_h2_headers() };
            let mut first = h2::opening();
            first.extend_from_slice(&h2::request(&authority, url.path.as_bytes(), &headers));
            t.write_all(&first)?;
            let a = h2::answer(&mut t, MAX_BODY)?;
            timing.transfer_ms += ms(&start);
            timing.bytes += a.body.len();
            let mut reply = Reply { status: a.status, location: Vec::new(), content_type: Vec::new(), encoding: Vec::new(), body: a.body };
            let mut i = 0;
            while i < a.headers.len() {
                let (name, value) = (&a.headers[i].0, &a.headers[i].1);
                if name == b"location" {
                    reply.location = value.clone();
                } else if name == b"content-type" {
                    reply.content_type = value.clone();
                } else if name == b"content-encoding" {
                    reply.encoding = value.clone();
                }
                i += 1;
            }
            return Ok(reply);
        }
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
            return Err(tls::read_error(&e));
        }
        timing.transfer_ms += ms(&start);
    }
    timing.bytes += raw.len();
    let h = head(&raw)?;
    let body = body(&raw, &h)?;
    Ok(Reply { status: h.status, location: h.location, content_type: h.content_type, encoding: h.encoding, body })
}

/// LECTOR_IDENTITY=lector: send lector's own name instead of Chrome's headers.
fn lector_identity() -> bool {
    std::env::var("LECTOR_IDENTITY").map(|v| v == "lector").unwrap_or(false)
}

/// Resolves `location` against `base`, both absolute or root-relative.
fn join(base: &[u8], location: &[u8]) -> Vec<u8> {
    crate::html::resolve(base, location)
}

/// What the head of an HTTP/1.x answer says, and where its body starts.
struct Head {
    status: u16,
    chunked: bool,
    length: Option<usize>,
    location: Vec<u8>,
    content_type: Vec<u8>,
    encoding: Vec<u8>,
    body_start: usize,
}

/// Reads the status line and the headers lector uses.
fn head(raw: &[u8]) -> Result<Head, String> {
    let head_end = match find(raw, b"\r\n\r\n") {
        Some(e) => e,
        None => return Err(String::from("the server's answer has no complete header")),
    };
    let head = &raw[..head_end];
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
    Ok(Head { status, chunked, length, location, content_type, encoding, body_start: head_end + 4 })
}

/// The body of an HTTP/1.1 answer: unchunked and cut to its stated length.
fn body(raw: &[u8], h: &Head) -> Result<Vec<u8>, String> {
    let rest = &raw[h.body_start..];
    let body = if h.chunked {
        dechunk(rest)?
    } else {
        match h.length {
            Some(n) => {
                if rest.len() < n {
                    return Err(String::from("the server's answer is shorter than it said"));
                }
                rest[..n].to_vec()
            }
            None => rest.to_vec(),
        }
    };
    Ok(body)
}

/// A body unpacked by its Content-Encoding.
fn unpack(body: Vec<u8>, encoding: &[u8]) -> Result<Vec<u8>, String> {
    let body = if encoding.is_empty() || starts_ci(encoding, b"identity") {
        body
    } else if starts_ci(encoding, b"gzip") || starts_ci(encoding, b"x-gzip") {
        gzip::gunzip(&body)?
    } else if starts_ci(encoding, b"deflate") {
        gzip::undeflate(&body)?
    } else if starts_ci(encoding, b"br") && encoding.len() == 2 {
        brotli::decompress(&body, UNPACKED_LIMIT)?
    } else if starts_ci(encoding, b"zstd") && encoding.len() == 4 {
        zstd::decompress(&body, UNPACKED_LIMIT)?
    } else {
        return Err(format!("the server sent a body compressed as {}, which lector did not ask for", text(encoding)));
    };
    Ok(body)
}

/// For `lector --fuzz http FILE`: runs the parsers of this file on any bytes.
pub fn exercise(raw: &[u8]) {
    if let Ok(h) = head(raw) {
        if let Ok(b) = body(raw, &h) {
            let _ = unpack(b, &h.encoding);
        }
    }
    let _ = parse_url(raw);
    let _ = join(b"https://example.com/a/b?c", raw);
    let _ = dechunk(raw);
}

/// Fetches `address`, following redirects. With `public_only`, every address it would connect to, the first and
/// each redirect's, must be public (`is_public`).
pub fn get(address: &[u8], timing: &mut Timing, public_only: bool) -> Result<Response, String> {
    let mut current = address.to_vec();
    loop {
        let url = parse_url(&current)?;
        let h = request(&url, timing, public_only)?;
        let status = h.status;
        if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308) && !h.location.is_empty() {
            if timing.redirects >= 5 {
                return Err(String::from("too many redirects"));
            }
            timing.redirects += 1;
            current = join(&current, &h.location);
            continue;
        }
        timing.encoding = text(&h.encoding);
        let body = unpack(h.body, &h.encoding)?;
        return Ok(Response { url: current, status, content_type: h.content_type, body });
    }
}
