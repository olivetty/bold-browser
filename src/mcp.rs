// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --mcp`: lector as a tool for AI agents, over the Model Context Protocol on standard input and output.
//!
//! The client (Claude Code, for one) starts lector and sends it JSON-RPC 2.0 messages, one a line; lector answers
//! each request on its own line and writes its log to standard error. It offers one tool, `read`: a web page as
//! Markdown. A long page comes in parts, and each part lists the addresses of the links its own text uses, so that
//! a part stands alone. The pages read last are kept, so the next part of a page is not fetched again.
//!
//! The protocol is the 2025-11-25 revision's (initialize, ping, tools/list, tools/call); a client of the
//! 2026-07-28 revision first asks `server/discover`, gets "method not found", and falls back to `initialize`, as
//! that revision says. docs/MCP.md has the sources.

use std::io::{Read, Write};
use std::time::Instant;

use crate::html::{push_num, push_utf8, utf8};
use crate::{fetch, Fetched};

/// The revision lector speaks, answered to a client that asks for one lector does not know.
const PROTOCOL: &[u8] = b"2025-11-25";

/// Revisions whose initialize, ping and tools messages are the same as far as lector uses them: a client asking
/// for one of them gets it back.
const KNOWN: [&[u8]; 4] = [b"2025-11-25", b"2025-06-18", b"2025-03-26", b"2024-11-05"];

const DEFAULT_LENGTH: usize = 40_000;
const MIN_LENGTH: usize = 1_000;
const MAX_LENGTH: usize = 1_000_000;
/// The pages kept for their next parts.
const KEPT: usize = 8;
/// A message longer than this is refused: no request of this protocol needs a tenth of it.
const LONGEST_LINE: usize = 8 << 20;

// ---------------------------------------------------------------------------------------------------------------
// Reading JSON (RFC 8259): a message is checked whole, then members are found where they are, without building a
// tree.

fn space(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && (s[i] == b' ' || s[i] == b'\t' || s[i] == b'\n' || s[i] == b'\r') {
        i += 1;
    }
    i
}

fn is_hex(c: u8) -> bool {
    (c >= b'0' && c <= b'9') || (c >= b'a' && c <= b'f') || (c >= b'A' && c <= b'F')
}

fn hex(c: u8) -> u32 {
    if c >= b'0' && c <= b'9' {
        (c - b'0') as u32
    } else if c >= b'a' && c <= b'f' {
        (c - b'a' + 10) as u32
    } else {
        (c - b'A' + 10) as u32
    }
}

/// The end of the string that starts with the quote at `i`.
fn string_end(s: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    while j < s.len() {
        let c = s[j];
        if c == b'"' {
            return Some(j + 1);
        }
        if c < 0x20 {
            return None;
        }
        if c == b'\\' {
            if j + 1 >= s.len() {
                return None;
            }
            let e = s[j + 1];
            if e == b'u' {
                if j + 5 >= s.len() || !is_hex(s[j + 2]) || !is_hex(s[j + 3]) || !is_hex(s[j + 4]) || !is_hex(s[j + 5]) {
                    return None;
                }
                j += 6;
                continue;
            }
            if !(e == b'"' || e == b'\\' || e == b'/' || e == b'b' || e == b'f' || e == b'n' || e == b'r' || e == b't') {
                return None;
            }
            j += 2;
            continue;
        }
        j += 1;
    }
    None
}

fn digits_end(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && s[i] >= b'0' && s[i] <= b'9' {
        i += 1;
    }
    i
}

fn number_end(s: &[u8], i: usize) -> Option<usize> {
    let mut j = i;
    if j < s.len() && s[j] == b'-' {
        j += 1;
    }
    if j >= s.len() {
        return None;
    }
    if s[j] == b'0' {
        j += 1;
    } else if s[j] >= b'1' && s[j] <= b'9' {
        j = digits_end(s, j);
    } else {
        return None;
    }
    if j < s.len() && s[j] == b'.' {
        let k = digits_end(s, j + 1);
        if k == j + 1 {
            return None;
        }
        j = k;
    }
    if j < s.len() && (s[j] == b'e' || s[j] == b'E') {
        j += 1;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            j += 1;
        }
        let k = digits_end(s, j);
        if k == j {
            return None;
        }
        j = k;
    }
    Some(j)
}

fn word_end(s: &[u8], i: usize, word: &[u8]) -> Option<usize> {
    if i + word.len() <= s.len() && &s[i..i + word.len()] == word {
        Some(i + word.len())
    } else {
        None
    }
}

/// The end of the JSON value that starts at `i` (no space before it), if it is one, nested at most 64 deep.
fn value_end(s: &[u8], i: usize, depth: usize) -> Option<usize> {
    if i >= s.len() || depth > 64 {
        return None;
    }
    let c = s[i];
    if c == b'"' {
        return string_end(s, i);
    }
    if c == b'{' || c == b'[' {
        let close = if c == b'{' { b'}' } else { b']' };
        let mut j = space(s, i + 1);
        if j < s.len() && s[j] == close {
            return Some(j + 1);
        }
        loop {
            if c == b'{' {
                if j >= s.len() || s[j] != b'"' {
                    return None;
                }
                j = space(s, string_end(s, j)?);
                if j >= s.len() || s[j] != b':' {
                    return None;
                }
                j = space(s, j + 1);
            }
            j = space(s, value_end(s, j, depth + 1)?);
            if j >= s.len() {
                return None;
            }
            if s[j] == close {
                return Some(j + 1);
            }
            if s[j] != b',' {
                return None;
            }
            j = space(s, j + 1);
        }
    }
    if c == b't' {
        return word_end(s, i, b"true");
    }
    if c == b'f' {
        return word_end(s, i, b"false");
    }
    if c == b'n' {
        return word_end(s, i, b"null");
    }
    number_end(s, i)
}

/// The text of the string at `s[a..b]`, its escapes undone; None if it is not a string. A lone surrogate becomes
/// U+FFFD.
fn string(s: &[u8], a: usize, b: usize) -> Option<Vec<u8>> {
    if b < a + 2 || s[a] != b'"' || s[b - 1] != b'"' {
        return None;
    }
    let mut out = Vec::with_capacity(b - a);
    let mut i = a + 1;
    let end = b - 1;
    while i < end {
        let c = s[i];
        if c != b'\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let e = s[i + 1];
        i += 2;
        match e {
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'u' => {
                let mut cp = (hex(s[i]) << 12) | (hex(s[i + 1]) << 8) | (hex(s[i + 2]) << 4) | hex(s[i + 3]);
                i += 4;
                if cp >= 0xD800 && cp < 0xDC00 {
                    if i + 6 <= end && s[i] == b'\\' && s[i + 1] == b'u' {
                        let low = (hex(s[i + 2]) << 12) | (hex(s[i + 3]) << 8) | (hex(s[i + 4]) << 4) | hex(s[i + 5]);
                        if low >= 0xDC00 && low < 0xE000 {
                            cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                            i += 6;
                        } else {
                            cp = 0xFFFD;
                        }
                    } else {
                        cp = 0xFFFD;
                    }
                } else if cp >= 0xDC00 && cp < 0xE000 {
                    cp = 0xFFFD;
                }
                push_utf8(&mut out, cp);
            }
            other => out.push(other),
        }
    }
    Some(out)
}

/// The value of the member `key` of the object at `s[a..b]`, as the span of its text.
fn member(s: &[u8], a: usize, b: usize, key: &[u8]) -> Option<(usize, usize)> {
    if a >= b || s[a] != b'{' {
        return None;
    }
    let mut j = space(s, a + 1);
    while j < b && s[j] == b'"' {
        let k = string_end(s, j)?;
        let name = string(s, j, k)?;
        j = space(s, k);
        j = space(s, j + 1); // past the colon, which the whole message was checked to have
        let e = value_end(s, j, 0)?;
        if name.as_slice() == key {
            return Some((j, e));
        }
        j = space(s, e);
        if j < b && s[j] == b',' {
            j = space(s, j + 1);
        } else {
            break;
        }
    }
    None
}

/// What a member holds, for the checks that a tool's arguments need.
enum Arg {
    Missing,
    Number(u64),
    Text(Vec<u8>),
    Other,
}

fn arg(s: &[u8], object: Option<(usize, usize)>, key: &[u8]) -> Arg {
    let (a, b) = match object {
        Some(o) => o,
        None => return Arg::Missing,
    };
    let (x, y) = match member(s, a, b, key) {
        Some(v) => v,
        None => return Arg::Missing,
    };
    if s[x] == b'"' {
        return match string(s, x, y) {
            Some(t) => Arg::Text(t),
            None => Arg::Other,
        };
    }
    if s[x] == b'n' {
        return Arg::Missing;
    }
    // A whole number, written plainly or with a zero fraction (40000 or 40000.0).
    let mut i = x;
    let mut n: u64 = 0;
    while i < y && s[i] >= b'0' && s[i] <= b'9' {
        if n >= 1_000_000_000_000 {
            return Arg::Other;
        }
        n = n * 10 + (s[i] - b'0') as u64;
        i += 1;
    }
    if i == x {
        return Arg::Other;
    }
    if i < y && s[i] == b'.' {
        i += 1;
        while i < y && s[i] == b'0' {
            i += 1;
        }
    }
    if i == y { Arg::Number(n) } else { Arg::Other }
}

// ---------------------------------------------------------------------------------------------------------------
// Writing JSON.

/// A JSON string of `text`. Bytes that are not UTF-8 become U+FFFD, since a message must be UTF-8.
fn put_string(out: &mut Vec<u8>, text: &[u8]) {
    out.push(b'"');
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c >= 0x80 {
            let (cp, len) = utf8(text, i, text.len());
            push_utf8(out, cp);
            i += len;
            continue;
        }
        match c {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            _ => {
                if c < 0x20 {
                    let digits = b"0123456789abcdef";
                    out.extend_from_slice(b"\\u00");
                    out.push(digits[(c >> 4) as usize]);
                    out.push(digits[(c & 15) as usize]);
                } else {
                    out.push(c);
                }
            }
        }
        i += 1;
    }
    out.push(b'"');
}

fn result(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut m = b"{\"jsonrpc\":\"2.0\",\"id\":".to_vec();
    m.extend_from_slice(id);
    m.extend_from_slice(b",\"result\":");
    m.extend_from_slice(body);
    m.push(b'}');
    m
}

fn error(id: &[u8], code: i32, message: &[u8]) -> Vec<u8> {
    let mut m = b"{\"jsonrpc\":\"2.0\",\"id\":".to_vec();
    m.extend_from_slice(id);
    m.extend_from_slice(format!(",\"error\":{{\"code\":{},\"message\":", code).as_bytes());
    put_string(&mut m, message);
    m.extend_from_slice(b"}}");
    m
}

fn tool_result(text: &[u8], failed: bool) -> Vec<u8> {
    let mut b = b"{\"content\":[{\"type\":\"text\",\"text\":".to_vec();
    put_string(&mut b, text);
    b.extend_from_slice(if failed { b"}],\"isError\":true}" } else { b"}],\"isError\":false}" });
    b
}

// ---------------------------------------------------------------------------------------------------------------
// The tool.

fn tool_list(public_only: bool) -> Vec<u8> {
    let mut description = String::from(
        "Read a web page as Markdown: its text, headings, lists, tables and code, with the links numbered and their \
         addresses listed after the text. Menus, scripts, styles and hidden parts are left out, so a page costs far \
         fewer tokens than its HTML. No JavaScript is run. A long page comes in parts: a part that does not reach \
         the end says which start to ask for next, and lists the addresses of its own links.",
    );
    if public_only {
        description.push_str(" Only addresses on the public internet are read.");
    }
    let mut b = b"{\"tools\":[{\"name\":\"read\",\"title\":\"Read a web page\",\"description\":".to_vec();
    put_string(&mut b, description.as_bytes());
    b.extend_from_slice(
        format!(
            ",\"inputSchema\":{{\"type\":\"object\",\"properties\":{{\
             \"url\":{{\"type\":\"string\",\"description\":\"The page's address, starting with http:// or https://.\"}},\
             \"start\":{{\"type\":\"integer\",\"minimum\":0,\"default\":0,\"description\":\"Where to begin, in characters of the page's text: 0 for the beginning, or the start that the previous part named.\"}},\
             \"max_length\":{{\"type\":\"integer\",\"minimum\":{},\"maximum\":{},\"default\":{},\"description\":\"The most characters to return, the listed links included.\"}}}},\
             \"required\":[\"url\"],\"additionalProperties\":false}},\
             \"annotations\":{{\"title\":\"Read a web page\",\"readOnlyHint\":true,\"destructiveHint\":false,\"idempotentHint\":true,\"openWorldHint\":true}}}}]}}",
            MIN_LENGTH, MAX_LENGTH, DEFAULT_LENGTH
        )
        .as_bytes(),
    );
    b
}

/// A number written with thousands apart (174,000), for the notes that a model reads.
fn grouped(n: usize) -> String {
    let digits = format!("{}", n);
    let d = digits.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < d.len() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d[i] as char);
        i += 1;
    }
    out
}

fn count_chars(s: &[u8]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < s.len() {
        let (_, len) = utf8(s, i, s.len());
        i += len;
        n += 1;
    }
    n
}

/// The link number `n` if a reference `][n]` closes at `s[i]`, the `]` before the `[`.
fn reference_at(s: &[u8], i: usize) -> Option<(usize, usize)> {
    if i + 3 >= s.len() || s[i] != b']' || s[i + 1] != b'[' {
        return None;
    }
    let mut j = i + 2;
    let mut n = 0usize;
    while j < s.len() && s[j] >= b'0' && s[j] <= b'9' && n < 10_000_000 {
        n = n * 10 + (s[j] - b'0') as usize;
        j += 1;
    }
    if j == i + 2 || j >= s.len() || s[j] != b']' || n == 0 {
        return None;
    }
    Some((n, j + 1))
}

/// The part of a page that begins `start` characters into its text and holds at most `max` characters, its
/// links' addresses and the notes around it included. It ends at a line's end, or a space, when one is near.
fn part(page: &Fetched, start: usize, max: usize) -> Vec<u8> {
    let text = &page.text;
    let total = count_chars(text);
    // The byte where the part begins.
    let mut i = 0;
    let mut k = 0;
    while i < text.len() && k < start {
        let (_, len) = utf8(text, i, text.len());
        i += len;
        k += 1;
    }
    if i >= text.len() {
        return format!(
            "There is nothing at start={}: the text of {} has {} characters.",
            start,
            String::from_utf8_lossy(&page.url),
            grouped(total)
        )
        .into_bytes();
    }
    let begin = i;

    let mut head = Vec::new();
    if start > 0 {
        // The title, kept short, and where this part is.
        if text.starts_with(b"Title: ") {
            let mut e = 7;
            while e < text.len() && text[e] != b'\n' && e < 7 + 400 {
                e += 1;
            }
            head.extend_from_slice(&text[..e]);
            head.push(b'\n');
        }
        head.extend_from_slice(b"URL: ");
        head.extend_from_slice(&page.url);
        head.extend_from_slice(format!("\n(continued from character {})\n\n", grouped(start)).as_bytes());
    }
    // Room for the note at the end.
    let reserve = 200 + count_chars(&page.url);
    let room = if max > count_chars(&head) + reserve { max - count_chars(&head) - reserve } else { 1 };

    // Walk on while the text and the links that it uses fit; remember the last line's end and the last space.
    let mut seen: Vec<bool> = vec![false; page.urls.len() + 1];
    let mut used = 0usize;
    let mut chars = 0usize;
    let mut at_line: Option<(usize, usize, usize)> = None; // (byte, chars, links) after a newline
    let mut at_space: Option<(usize, usize, usize)> = None;
    let mut links: Vec<usize> = Vec::new();
    let mut j = begin;
    while j < text.len() {
        let mut step = 1usize;
        let mut cost = 1usize;
        let mut new_link = 0usize;
        if let Some((n, after)) = reference_at(text, j) {
            step = after - j;
            cost = step;
            if n < seen.len() && !seen[n] {
                new_link = n;
                cost += format!("[{}]: ", n).len() + count_chars(&page.urls[n - 1]) + 1;
            }
        } else if text[j] >= 0x80 {
            let (_, len) = utf8(text, j, text.len());
            step = len;
        }
        if used + cost > room && j > begin {
            break;
        }
        used += cost;
        chars += if step > 1 && text[j] >= 0x80 { 1 } else { step };
        if new_link > 0 {
            seen[new_link] = true;
            links.push(new_link);
        }
        j += step;
        if text[j - 1] == b'\n' {
            at_line = Some((j, chars, links.len()));
        } else if text[j - 1] == b' ' {
            at_space = Some((j, chars, links.len()));
        }
    }
    let mut end = j;
    let mut shown = chars;
    let mut kept = links.len();
    if end < text.len() {
        // Cut at a line's end in the last quarter of the part, else at a space in its last tenth.
        if let Some((b, c, l)) = at_line {
            if c * 4 >= chars * 3 {
                end = b;
                shown = c;
                kept = l;
            }
        }
        if end == j {
            if let Some((b, c, l)) = at_space {
                if c * 10 >= chars * 9 {
                    end = b;
                    shown = c;
                    kept = l;
                }
            }
        }
    }
    let mut chosen: Vec<usize> = links[..kept].to_vec();
    chosen.sort();

    let mut out = head;
    out.extend_from_slice(&text[begin..end]);
    if !chosen.is_empty() {
        if out.last() != Some(&b'\n') {
            out.push(b'\n');
        }
        out.push(b'\n');
        let mut m = 0;
        while m < chosen.len() {
            let n = chosen[m];
            out.push(b'[');
            push_num(&mut out, n);
            out.extend_from_slice(b"]: ");
            out.extend_from_slice(&page.urls[n - 1]);
            out.push(b'\n');
            m += 1;
        }
    }
    if end < text.len() {
        let next = start + shown;
        out.extend_from_slice(
            format!(
                "\n(lector: characters {} to {} of {}. For the rest, call read again with start={}.)",
                grouped(start),
                grouped(next),
                grouped(total),
                next
            )
            .as_bytes(),
        );
    }
    out
}

struct Server {
    public_only: bool,
    /// The pages read last, newest last: the address asked for, and the page.
    kept: Vec<(Vec<u8>, Fetched)>,
}

impl Server {
    fn read(&mut self, line: &[u8], arguments: Option<(usize, usize)>) -> (Vec<u8>, bool) {
        if let Some((a, _)) = arguments {
            if line[a] != b'{' {
                return (b"The arguments must be an object, such as {\"url\": \"https://example.com/\"}.".to_vec(), true);
            }
        }
        let url = match arg(line, arguments, b"url") {
            Arg::Text(t) => t,
            Arg::Missing => return (b"Missing url: give the page's address, such as https://example.com/.".to_vec(), true),
            _ => return (b"url must be a string, such as \"https://example.com/\".".to_vec(), true),
        };
        let start = match arg(line, arguments, b"start") {
            Arg::Number(n) => n as usize,
            Arg::Missing => 0,
            _ => return (b"start must be a whole number of characters, 0 or more.".to_vec(), true),
        };
        let max = match arg(line, arguments, b"max_length") {
            Arg::Number(n) if n as usize >= MIN_LENGTH && n as usize <= MAX_LENGTH => n as usize,
            Arg::Missing => DEFAULT_LENGTH,
            _ => {
                return (format!("max_length must be a whole number from {} to {}.", MIN_LENGTH, MAX_LENGTH).into_bytes(), true);
            }
        };
        if !(url.starts_with(b"http://") || url.starts_with(b"https://")) {
            let mut m = b"lector reads only http:// and https:// addresses, not ".to_vec();
            m.extend_from_slice(&url);
            return (m, true);
        }

        let t = Instant::now();
        // A later part comes from the page kept, so that it matches the parts before it.
        let mut found: Option<usize> = None;
        if start > 0 {
            let mut k = 0;
            while k < self.kept.len() {
                if self.kept[k].0 == url || self.kept[k].1.url == url {
                    found = Some(k);
                }
                k += 1;
            }
        }
        let fetched_now = found.is_none();
        let k = match found {
            Some(k) => k,
            None => {
                let page = match fetch(&url, self.public_only) {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("lector: read {} failed: {}", String::from_utf8_lossy(&url), e);
                        return (format!("Could not read {}: {}", String::from_utf8_lossy(&url), e).into_bytes(), true);
                    }
                };
                if self.kept.len() >= KEPT {
                    self.kept.remove(0);
                }
                self.kept.push((url.clone(), page));
                self.kept.len() - 1
            }
        };
        let text = part(&self.kept[k].1, start, max);
        let page = &self.kept[k].1;
        eprintln!(
            "lector: read {} from character {}: {} characters back, {} in {:.0} ms",
            String::from_utf8_lossy(&page.url),
            start,
            count_chars(&text),
            if fetched_now { format!("status {}, {} bytes fetched", page.status, page.bytes) } else { String::from("kept from before") },
            t.elapsed().as_secs_f64() * 1000.0
        );
        (text, false)
    }

    /// The answer to one message, if it is a request.
    fn answer(&mut self, line: &[u8]) -> Option<Vec<u8>> {
        let a = space(line, 0);
        if a >= line.len() {
            return None;
        }
        let b = match value_end(line, a, 0) {
            Some(e) if space(line, e) == line.len() => e,
            _ => return Some(error(b"null", -32700, b"Parse error: a message must be one JSON value on one line")),
        };
        if line[a] != b'{' {
            return Some(error(b"null", -32600, b"Invalid Request: a message must be a JSON object (batches are not part of MCP since 2025-06-18)"));
        }
        let id: Option<&[u8]> = match member(line, a, b, b"id") {
            Some((x, y)) if line[x] == b'"' || line[x] == b'-' || (line[x] >= b'0' && line[x] <= b'9') => Some(&line[x..y]),
            Some(_) => return Some(error(b"null", -32600, b"Invalid Request: an id must be a string or a number")),
            None => None,
        };
        let method = match member(line, a, b, b"method") {
            Some((x, y)) => match string(line, x, y) {
                Some(m) => m,
                None => return id.map(|i| error(i, -32600, b"Invalid Request: method must be a string")),
            },
            // A response to a request of ours: lector sends none.
            None => return None,
        };
        let id = match id {
            Some(i) => i,
            // A notification (initialized, cancelled, ...): nothing to answer.
            None => return None,
        };
        let params = member(line, a, b, b"params");
        match method.as_slice() {
            b"initialize" => {
                let asked = match arg(line, params, b"protocolVersion") {
                    Arg::Text(t) => t,
                    _ => Vec::new(),
                };
                let mut version: &[u8] = PROTOCOL;
                let mut k = 0;
                while k < KNOWN.len() {
                    if asked.as_slice() == KNOWN[k] {
                        version = KNOWN[k];
                    }
                    k += 1;
                }
                eprintln!(
                    "lector: a client asked for MCP {} and gets {}",
                    String::from_utf8_lossy(&asked),
                    String::from_utf8_lossy(version)
                );
                let mut body = b"{\"protocolVersion\":".to_vec();
                put_string(&mut body, version);
                body.extend_from_slice(
                    b",\"capabilities\":{\"tools\":{\"listChanged\":false}},\
                      \"serverInfo\":{\"name\":\"lector\",\"title\":\"lector\",\"version\":\"0.1.0\",\
                      \"description\":\"A web reader for AI agents, written in Rattle: pages as Markdown\",\
                      \"websiteUrl\":\"https://github.com/olivetty/lector\"},\
                      \"instructions\":\"lector reads web pages as Markdown for you. Call read with a page's address; \
                      to follow a link, read the address listed for it. A long page comes in parts.\"}",
                );
                Some(result(id, &body))
            }
            b"ping" => Some(result(id, b"{}")),
            b"tools/list" => Some(result(id, &tool_list(self.public_only))),
            b"tools/call" => {
                let name = match params.and_then(|(x, y)| member(line, x, y, b"name")) {
                    Some((x, y)) => string(line, x, y).unwrap_or_default(),
                    None => Vec::new(),
                };
                if name.as_slice() != b"read" {
                    let mut m = b"Unknown tool: ".to_vec();
                    m.extend_from_slice(&name);
                    return Some(error(id, -32602, &m));
                }
                let arguments = params.and_then(|(x, y)| member(line, x, y, b"arguments"));
                let (text, failed) = self.read(line, arguments);
                Some(result(id, &tool_result(&text, failed)))
            }
            _ => {
                let mut m = b"Method not found: ".to_vec();
                m.extend_from_slice(&method);
                Some(error(id, -32601, &m))
            }
        }
    }
}

/// Serves MCP until standard input ends.
pub fn serve(public_only: bool) -> std::io::Result<()> {
    eprintln!(
        "lector: serving MCP on standard input and output{}",
        if public_only { "" } else { "; private addresses allowed" }
    );
    let mut server = Server { public_only, kept: Vec::new() };
    let mut input = std::io::stdin();
    let mut output = std::io::stdout();
    let mut pending: Vec<u8> = Vec::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut skipping = false;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        pending.extend_from_slice(&buffer[..n]);
        let mut from = 0;
        let mut i = 0;
        while i < pending.len() {
            if pending[i] == b'\n' {
                if !skipping {
                    let mut end = i;
                    if end > from && pending[end - 1] == b'\r' {
                        end -= 1;
                    }
                    if let Some(reply) = server.answer(&pending[from..end]) {
                        output.write_all(&reply)?;
                        output.write_all(b"\n")?;
                        output.flush()?;
                    }
                }
                skipping = false;
                from = i + 1;
            }
            i += 1;
        }
        pending.drain(..from);
        if pending.len() > LONGEST_LINE {
            output.write_all(&error(b"null", -32700, b"Parse error: the message is longer than 8 MB"))?;
            output.write_all(b"\n")?;
            output.flush()?;
            pending.clear();
            skipping = true;
        }
    }
    if !skipping {
        if let Some(reply) = server.answer(&pending) {
            output.write_all(&reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    eprintln!("lector: standard input ended; done");
    Ok(())
}
