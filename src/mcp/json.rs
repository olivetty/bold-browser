// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! JSON for MCP's messages (RFC 8259): reading a message's members where they are, and writing answers.
use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Reading JSON (RFC 8259): a message is checked whole, then members are found where they are, without building a
// tree.

pub(crate) fn space(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && (s[i] == b' ' || s[i] == b'\t' || s[i] == b'\n' || s[i] == b'\r') {
        i += 1;
    }
    i
}

pub(crate) fn is_hex(c: u8) -> bool {
    (c >= b'0' && c <= b'9') || (c >= b'a' && c <= b'f') || (c >= b'A' && c <= b'F')
}

pub(crate) fn hex(c: u8) -> u32 {
    if c >= b'0' && c <= b'9' {
        (c - b'0') as u32
    } else if c >= b'a' && c <= b'f' {
        (c - b'a' + 10) as u32
    } else {
        (c - b'A' + 10) as u32
    }
}

/// The end of the string that starts with the quote at `i`.
pub(crate) fn string_end(s: &[u8], i: usize) -> Option<usize> {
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

pub(crate) fn digits_end(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && s[i] >= b'0' && s[i] <= b'9' {
        i += 1;
    }
    i
}

pub(crate) fn number_end(s: &[u8], i: usize) -> Option<usize> {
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

pub(crate) fn word_end(s: &[u8], i: usize, word: &[u8]) -> Option<usize> {
    if i + word.len() <= s.len() && &s[i..i + word.len()] == word {
        Some(i + word.len())
    } else {
        None
    }
}

/// The end of the JSON value that starts at `i` (no space before it), if it is one, nested at most 64 deep.
pub(crate) fn value_end(s: &[u8], i: usize, depth: usize) -> Option<usize> {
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
pub(crate) fn string(s: &[u8], a: usize, b: usize) -> Option<Vec<u8>> {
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
pub(crate) fn member(s: &[u8], a: usize, b: usize, key: &[u8]) -> Option<(usize, usize)> {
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
pub(crate) enum Arg {
    Missing,
    Number(u64),
    Text(Vec<u8>),
    Other,
}

pub(crate) fn arg(s: &[u8], object: Option<(usize, usize)>, key: &[u8]) -> Arg {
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
pub(crate) fn put_string(out: &mut Vec<u8>, text: &[u8]) {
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

pub(crate) fn result(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut m = b"{\"jsonrpc\":\"2.0\",\"id\":".to_vec();
    m.extend_from_slice(id);
    m.extend_from_slice(b",\"result\":");
    m.extend_from_slice(body);
    m.push(b'}');
    m
}

pub(crate) fn error(id: &[u8], code: i32, message: &[u8]) -> Vec<u8> {
    let mut m = b"{\"jsonrpc\":\"2.0\",\"id\":".to_vec();
    m.extend_from_slice(id);
    m.extend_from_slice(format!(",\"error\":{{\"code\":{},\"message\":", code).as_bytes());
    put_string(&mut m, message);
    m.extend_from_slice(b"}}");
    m
}

pub(crate) fn tool_result(text: &[u8], failed: bool) -> Vec<u8> {
    let mut b = b"{\"content\":[{\"type\":\"text\",\"text\":".to_vec();
    put_string(&mut b, text);
    b.extend_from_slice(if failed { b"}],\"isError\":true}" } else { b"}],\"isError\":false}" });
    b
}
