// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --serve`: a page on this computer with an address bar that shows only the text lector makes of a site,
//! what an agent would read. Links in that text go through lector again, so one can browse from page to page.
//!
//! It listens on 127.0.0.1 only, and answers only requests addressed to 127.0.0.1 or localhost, so that a site open
//! in another tab cannot read through it by pointing its own name at this address.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::html::{convert, Converted, Stats};
use crate::{http, tls};

fn begins(s: &[u8], p: &[u8]) -> bool {
    if s.len() < p.len() {
        return false;
    }
    let mut i = 0;
    while i < p.len() {
        if s[i] != p[i] {
            return false;
        }
        i += 1;
    }
    true
}

fn lower(c: u8) -> u8 {
    if c >= b'A' && c <= b'Z' { c + 32 } else { c }
}

fn find(s: &[u8], p: &[u8]) -> Option<usize> {
    if p.is_empty() || s.len() < p.len() {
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

fn push_escaped(out: &mut Vec<u8>, s: &[u8]) {
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'&' {
            out.extend_from_slice(b"&amp;");
        } else if c == b'<' {
            out.extend_from_slice(b"&lt;");
        } else if c == b'>' {
            out.extend_from_slice(b"&gt;");
        } else if c == b'"' {
            out.extend_from_slice(b"&quot;");
        } else {
            out.push(c);
        }
        i += 1;
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Percent-encodes everything but letters, digits and `-._~`, so the result is safe in a query and an attribute.
fn push_encoded(out: &mut Vec<u8>, s: &[u8]) {
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let keep = (c >= b'a' && c <= b'z')
            || (c >= b'A' && c <= b'Z')
            || (c >= b'0' && c <= b'9')
            || c == b'-'
            || c == b'.'
            || c == b'_'
            || c == b'~';
        if keep {
            out.push(c);
        } else {
            out.push(b'%');
            out.push(HEX[(c >> 4) as usize]);
            out.push(HEX[(c & 15) as usize]);
        }
        i += 1;
    }
}

fn hex_value(c: u8) -> Option<u8> {
    let l = lower(c);
    if l >= b'0' && l <= b'9' {
        Some(l - b'0')
    } else if l >= b'a' && l <= b'f' {
        Some(l - b'a' + 10)
    } else {
        None
    }
}

fn decode_query(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'+' {
            out.push(b' ');
        } else if c == b'%' && i + 2 < s.len() + 0 && i + 2 <= s.len() - 1 {
            match (hex_value(s[i + 1]), hex_value(s[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h * 16 + l);
                    i += 2;
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

/// The value of `name` in the query part of a request target.
fn query_value(target: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    let q = find(target, b"?")?;
    let query = &target[q + 1..];
    let mut start = 0;
    while start <= query.len() {
        let mut end = start;
        while end < query.len() && query[end] != b'&' {
            end += 1;
        }
        let pair = &query[start..end];
        if pair.len() > name.len() && begins(pair, name) && pair[name.len()] == b'=' {
            return Some(decode_query(&pair[name.len() + 1..]));
        }
        start = end + 1;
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

/// Whether the request's Host header names this server, and not some other name that points here.
fn host_ok(request: &[u8], port: u16) -> bool {
    let a = format!("127.0.0.1:{}", port);
    let b = format!("localhost:{}", port);
    let mut start = match find(request, b"\r\n") {
        Some(e) => e + 2,
        None => return false,
    };
    while start < request.len() {
        let end = match find(&request[start..], b"\r\n") {
            Some(e) => start + e,
            None => request.len(),
        };
        let line = &request[start..end];
        if line.len() > 5 && lower(line[0]) == b'h' && lower(line[1]) == b'o' && lower(line[2]) == b's' && lower(line[3]) == b't' && line[4] == b':' {
            let value = trim(&line[5..]);
            return value == a.as_bytes() || value == b.as_bytes();
        }
        start = end + 2;
    }
    false
}

fn read_request(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut request = Vec::new();
    let mut chunk = [0u8; 4096];
    while request.len() < 16384 {
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(_) => return None,
        };
        if n == 0 {
            return None;
        }
        request.extend_from_slice(&chunk[..n]);
        if find(&request, b"\r\n\r\n").is_some() {
            return Some(request);
        }
    }
    None
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\
Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'\r\n\
Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        status,
        content_type,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

/// Where the opening `[` of a link's text is, for the `]` at `close`; nothing before `from` is looked at.
fn opening(line: &[u8], from: usize, close: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut k = close;
    while k > from {
        k -= 1;
        if line[k] == b']' {
            depth += 1;
        } else if line[k] == b'[' {
            if depth == 0 {
                return Some(k);
            }
            depth -= 1;
        }
    }
    None
}

fn push_link(out: &mut Vec<u8>, url: &[u8]) {
    out.extend_from_slice(b"<a href=\"/?url=");
    push_encoded(out, url);
    out.extend_from_slice(b"\">");
}

/// One line of lector's Markdown, with each `[text][n]` made a link that opens the page through lector.
fn render_inline(line: &[u8], urls: &[Vec<u8>], out: &mut Vec<u8>) {
    let mut done = 0;
    let mut i = 0;
    while i + 1 < line.len() {
        if line[i] == b']' && line[i + 1] == b'[' {
            let mut j = i + 2;
            let mut n: usize = 0;
            let mut digits = 0;
            while j < line.len() && line[j] >= b'0' && line[j] <= b'9' && digits < 7 {
                n = n * 10 + (line[j] - b'0') as usize;
                j += 1;
                digits += 1;
            }
            if digits > 0 && j < line.len() && line[j] == b']' && n >= 1 && n <= urls.len() {
                if let Some(open) = opening(line, done, i) {
                    push_escaped(out, &line[done..open]);
                    push_link(out, &urls[n - 1]);
                    push_escaped(out, &line[open + 1..i]);
                    out.extend_from_slice(b"</a>");
                    done = j + 1;
                    i = j + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    push_escaped(out, &line[done..]);
}

fn render(md: &[u8], urls: &[Vec<u8>], out: &mut Vec<u8>) {
    let mut start = 0;
    let mut header = true;
    while start < md.len() {
        let mut end = start;
        while end < md.len() && md[end] != b'\n' {
            end += 1;
        }
        let line = &md[start..end];
        if line.is_empty() {
            header = false;
        }
        let mut level = 0;
        while level < line.len() && level < 7 && line[level] == b'#' {
            level += 1;
        }
        let mut digits = 1;
        while digits < line.len() && line[digits] >= b'0' && line[digits] <= b'9' {
            digits += 1;
        }
        let is_reference =
            line.len() > digits + 2 && line[0] == b'[' && digits > 1 && line[digits] == b']' && line[digits + 1] == b':';
        if header && (begins(line, b"Title: ") || begins(line, b"URL: ")) {
            out.extend_from_slice(b"<span class=\"meta\">");
            push_escaped(out, line);
            out.extend_from_slice(b"</span>");
        } else if level >= 1 && level <= 6 && level < line.len() && line[level] == b' ' {
            let class: &[u8] = if level == 1 { b"h1" } else if level == 2 { b"h2" } else { b"h3" };
            out.extend_from_slice(b"<span class=\"");
            out.extend_from_slice(class);
            out.extend_from_slice(b"\">");
            render_inline(line, urls, out);
            out.extend_from_slice(b"</span>");
        } else if is_reference {
            let url = trim(&line[digits + 2..]);
            out.extend_from_slice(b"<span class=\"ref\">");
            push_escaped(out, &line[..digits + 2]);
            out.push(b' ');
            push_link(out, url);
            push_escaped(out, url);
            out.extend_from_slice(b"</a></span>");
        } else {
            render_inline(line, urls, out);
        }
        out.push(b'\n');
        start = end + 1;
    }
}

const STYLE: &str = "
:root{--bg:#fbfaf7;--fg:#1d1d1b;--dim:#6b6a66;--line:#e4e1da;--link:#1f5fbf;--bar:#ffffff;--warn:#9a5b00}
@media (prefers-color-scheme:dark){:root{--bg:#161614;--fg:#e8e6e1;--dim:#9a988f;--line:#2e2d2a;--link:#7fb0ff;--bar:#1f1f1c;--warn:#e0a54a}}
*{box-sizing:border-box}html,body{margin:0;background:var(--bg);color:var(--fg)}
form{position:sticky;top:0;display:flex;gap:10px;align-items:center;padding:10px 16px;background:var(--bar);border-bottom:1px solid var(--line)}
.logo{font:600 15px system-ui,sans-serif;letter-spacing:.02em}
input{flex:1;font:15px system-ui,sans-serif;padding:8px 12px;border:1px solid var(--line);border-radius:8px;background:var(--bg);color:var(--fg)}
button{font:600 14px system-ui,sans-serif;padding:8px 16px;border:0;border-radius:8px;background:var(--fg);color:var(--bg);cursor:pointer}
.stats{font:12.5px/1.6 system-ui,sans-serif;color:var(--dim);padding:8px 16px;border-bottom:1px solid var(--line)}
.stats b{color:var(--fg);font-weight:600}.stats .warn{color:var(--warn)}
main{white-space:pre-wrap;overflow-wrap:anywhere;font:14.5px/1.6 ui-monospace,'JetBrains Mono','DejaVu Sans Mono',monospace;max-width:100ch;margin:0 auto;padding:20px 16px 80px}
a{color:var(--link);text-decoration:none}a:hover{text-decoration:underline}
.h1{font-size:1.6em;font-weight:700}.h2{font-size:1.3em;font-weight:700}.h3{font-weight:700}
.meta,.ref{color:var(--dim)}.ref{font-size:.85em}
.error{color:var(--warn)}
";

fn page_start(out: &mut Vec<u8>, title: &[u8], address: &[u8]) {
    out.extend_from_slice(b"<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">");
    out.extend_from_slice(b"<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>");
    push_escaped(out, title);
    out.extend_from_slice(b"</title><style>");
    out.extend_from_slice(STYLE.as_bytes());
    out.extend_from_slice(b"</style></head><body><form action=\"/\" method=\"get\"><span class=\"logo\">lector</span>");
    out.extend_from_slice(b"<input name=\"url\" spellcheck=\"false\" autocomplete=\"off\" autofocus ");
    out.extend_from_slice(b"placeholder=\"Type an address, for example en.wikipedia.org/wiki/Romania\" value=\"");
    push_escaped(out, address);
    out.extend_from_slice(b"\"><button>Read</button></form>");
}

fn home() -> Vec<u8> {
    let mut out = Vec::new();
    page_start(&mut out, b"lector", b"");
    out.extend_from_slice(b"<div class=\"stats\">Type an address above. You will see only the text that lector gives an \
agent: no pictures, no scripts, no hidden text. Its links open through lector too.</div><main>");
    out.extend_from_slice(b"<span class=\"h2\">Try</span>\n\n");
    let examples: [&[u8]; 6] = [
        b"https://en.wikipedia.org/wiki/Romania",
        b"https://news.ycombinator.com/",
        b"https://developer.mozilla.org/en-US/docs/Web/API/WebGPU_API",
        b"https://www.digi24.ro/",
        b"https://github.com/anthropics/rattle",
        b"https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html",
    ];
    let mut i = 0;
    while i < examples.len() {
        out.extend_from_slice(b"- ");
        push_link(&mut out, examples[i]);
        push_escaped(&mut out, examples[i]);
        out.extend_from_slice(b"</a>\n");
        i += 1;
    }
    out.extend_from_slice(b"</main></body></html>");
    out
}

/// The address as typed, with `https://` added when it names no scheme.
fn full_address(typed: &[u8]) -> Vec<u8> {
    let t = trim(typed);
    if find(t, b"://").is_some() {
        return t.to_vec();
    }
    let mut a = b"https://".to_vec();
    a.extend_from_slice(t);
    a
}

struct Fetched {
    url: Vec<u8>,
    status: u16,
    html_bytes: usize,
    converted: Converted,
    timing: http::Timing,
    convert_ms: f64,
    total_ms: f64,
}

fn fetch(address: &[u8]) -> Result<Fetched, String> {
    let started = Instant::now();
    let mut timing = http::Timing { connect_ms: 0.0, handshake_ms: 0.0, transfer_ms: 0.0, bytes: 0, suite: 0, redirects: 0 };
    let response = http::get(address, &mut timing)?;
    let ct = response.content_type.as_slice();
    let mut lowered = Vec::new();
    let mut i = 0;
    while i < ct.len() {
        lowered.push(lower(ct[i]));
        i += 1;
    }
    let plain = begins(&lowered, b"text/plain") || begins(&lowered, b"text/markdown");
    let convert_start = Instant::now();
    let converted = if plain {
        Converted { page: response.body.clone(), tokens: 0, links: 0, urls: Vec::new(), stats: Stats::default() }
    } else {
        convert(&response.body, &response.url)
    };
    let convert_ms = convert_start.elapsed().as_secs_f64() * 1000.0;
    Ok(Fetched {
        url: response.url,
        status: response.status,
        html_bytes: response.body.len(),
        converted,
        timing,
        convert_ms,
        total_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

fn kilobytes(n: usize) -> String {
    if n < 10240 {
        format!("{:.1} KB", (n as f64) / 1024.0)
    } else {
        format!("{:.0} KB", (n as f64) / 1024.0)
    }
}

fn reading(address: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let f = match fetch(address) {
        Ok(f) => f,
        Err(e) => {
            page_start(&mut out, b"lector: error", address);
            out.extend_from_slice(b"<main><span class=\"error\">");
            push_escaped(&mut out, e.as_bytes());
            out.extend_from_slice(b"</span></main></body></html>");
            return out;
        }
    };
    let page = &f.converted.page;
    let mut title: Vec<u8> = Vec::new();
    if begins(page, b"Title: ") {
        let mut e = 7;
        while e < page.len() && page[e] != b'\n' {
            e += 1;
        }
        title.extend_from_slice(&page[7..e]);
    } else {
        title.extend_from_slice(&f.url);
    }
    page_start(&mut out, &title, &f.url);

    let t = &f.timing;
    let suite = if t.suite == tls::CHACHA20_POLY1305 {
        "TLS 1.3 ChaCha20-Poly1305"
    } else if t.suite == tls::AES_128_GCM {
        "TLS 1.3 AES-128-GCM"
    } else {
        "plain HTTP, not encrypted"
    };
    let text_bytes = page.len();
    let change = if text_bytes <= f.html_bytes && f.html_bytes > 0 {
        format!("{}% smaller", 100 - text_bytes * 100 / f.html_bytes)
    } else {
        String::from("no smaller")
    };
    let s = &f.converted.stats;
    let line = format!(
        "<b>{:.0} ms</b> in all: connect {:.0} ms, handshake {:.0} ms, download {:.0} ms, convert <b>{:.1} ms</b> \
&middot; {} of HTML &rarr; <b>{}</b> of text ({}) &middot; {} &middot; dropped {} hidden elements, {} invisible \
characters, {} comments, {} script/style/nav",
        f.total_ms,
        t.connect_ms,
        t.handshake_ms,
        t.transfer_ms,
        f.convert_ms,
        kilobytes(f.html_bytes),
        kilobytes(text_bytes),
        change,
        suite,
        s.hidden,
        s.invisible,
        s.comments,
        s.skipped
    );
    out.extend_from_slice(b"<div class=\"stats\">");
    out.extend_from_slice(line.as_bytes());
    if f.status != 200 {
        out.extend_from_slice(format!(" &middot; <span class=\"warn\">the site answered {}</span>", f.status).as_bytes());
    }
    if t.suite != 0 {
        out.extend_from_slice(b" &middot; <span class=\"warn\">certificate not checked yet</span>");
    }
    out.extend_from_slice(b" &middot; <a href=\"/raw?url=");
    push_encoded(&mut out, &f.url);
    out.extend_from_slice(b"\">plain text</a> &middot; <a rel=\"noreferrer\" target=\"_blank\" href=\"");
    push_escaped(&mut out, &f.url);
    out.extend_from_slice(b"\">original</a></div><main>");
    render(page, &f.converted.urls, &mut out);
    out.extend_from_slice(b"</main></body></html>");
    out
}

fn handle(stream: &mut TcpStream, port: u16) {
    let request = match read_request(stream) {
        Some(r) => r,
        None => return,
    };
    let line_end = match find(&request, b"\r\n") {
        Some(e) => e,
        None => return,
    };
    let line = &request[..line_end];
    if !begins(line, b"GET ") {
        respond(stream, "405 Method Not Allowed", "text/plain; charset=utf-8", b"lector answers GET only\n");
        return;
    }
    let rest = &line[4..];
    let target = match find(rest, b" ") {
        Some(sp) => &rest[..sp],
        None => rest,
    };
    if !host_ok(&request, port) {
        respond(stream, "403 Forbidden", "text/plain; charset=utf-8", b"lector answers only requests to 127.0.0.1 or localhost\n");
        return;
    }
    let path_end = match find(target, b"?") {
        Some(q) => q,
        None => target.len(),
    };
    let path = &target[..path_end];
    let address = match query_value(target, b"url") {
        Some(u) => {
            if trim(&u).is_empty() {
                None
            } else {
                Some(full_address(&u))
            }
        }
        None => None,
    };
    if path == b"/" {
        let body = match address {
            Some(a) => reading(&a),
            None => home(),
        };
        respond(stream, "200 OK", "text/html; charset=utf-8", &body);
    } else if path == b"/raw" {
        match address {
            Some(a) => match fetch(&a) {
                Ok(f) => respond(stream, "200 OK", "text/plain; charset=utf-8", &f.converted.page),
                Err(e) => respond(stream, "502 Bad Gateway", "text/plain; charset=utf-8", e.as_bytes()),
            },
            None => respond(stream, "400 Bad Request", "text/plain; charset=utf-8", b"give an address: /raw?url=...\n"),
        }
    } else {
        respond(stream, "404 Not Found", "text/plain; charset=utf-8", b"not found\n");
    }
}

pub fn run(port: u16) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!("lector: open http://127.0.0.1:{}/ in your browser (Ctrl-C stops it)", port);
    std::io::stdout().flush()?;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                handle(&mut stream, port);
            }
            Err(e) => eprintln!("lector: {}", e),
        }
    }
}
