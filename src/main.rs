// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! lector: reads an HTML page on standard input and writes Markdown for an AI agent.
//!
//! Usage: `lector [-v] [URL] < page.html > page.md`. The URL makes links absolute; `-v` prints counts on
//! standard error. First version: a forgiving tokenizer with no tree. Text that a person would not see is
//! dropped: comments, scripts, styles, elements marked `hidden` or styled `display:none`, `visibility:hidden`,
//! `font-size:0` or `opacity:0` inline, and invisible characters (zero-width, direction overrides, tag
//! characters). Styles from separate CSS files are not read, so text hidden by a class still passes.
//!
//! This file is in Rattle's Rust dialect: memory safety is proved for every input, and an overflow or a bad
//! index aborts instead of running on. No contract yet says what the output means.

use std::collections::HashMap;
use std::io::{Read, Write};

mod aes;
mod chacha;
mod font;
mod http;
mod gzip;
mod mcp;
mod p256;
mod selftest;
mod sha256;
mod text;
mod tls;
mod unix;
mod window;
mod x11;
mod x25519;

// ---------------------------------------------------------------------------------------------------------
// Bytes and names

fn lower(c: u8) -> u8 {
    if c >= b'A' && c <= b'Z' { c + 32 } else { c }
}

fn is_alpha(c: u8) -> bool {
    (c >= b'a' && c <= b'z') || (c >= b'A' && c <= b'Z')
}

fn is_digit(c: u8) -> bool {
    c >= b'0' && c <= b'9'
}

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' || c == 0x0c
}

fn is_name_char(c: u8) -> bool {
    is_alpha(c) || is_digit(c) || c == b'-' || c == b':' || c == b'_'
}

/// The same bytes, compared one by one.
fn is(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut k = 0;
    while k < a.len() {
        if a[k] != b[k] {
            return false;
        }
        k += 1;
    }
    true
}

/// Whether `s[i..]` starts with `p`, ignoring ASCII case. `p` is lowercase.
fn starts_ci(s: &[u8], i: usize, p: &[u8]) -> bool {
    if i > s.len() || s.len() - i < p.len() {
        return false;
    }
    let mut k = 0;
    while k < p.len() {
        if lower(s[i + k]) != p[k] {
            return false;
        }
        k += 1;
    }
    true
}

/// The first place at or after `from` where `p` starts, ignoring case, or `s.len()`.
fn find_ci(s: &[u8], from: usize, p: &[u8]) -> usize {
    let mut i = from;
    while i < s.len() {
        if starts_ci(s, i, p) {
            return i;
        }
        i += 1;
    }
    s.len()
}

fn contains(s: &[u8], p: &[u8]) -> bool {
    find_ci(s, 0, p) < s.len()
}

// ---------------------------------------------------------------------------------------------------------
// Tokens

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Start,
    End,
}

struct Tok {
    kind: Kind,
    /// Lowercase tag name, empty for text.
    name: Vec<u8>,
    /// Text: its span. Start tag: the span of its attributes.
    a: usize,
    b: usize,
    /// Written as `<x/>`.
    closed: bool,
}

/// Elements whose content is raw text up to their end tag.
fn is_raw(n: &[u8]) -> bool {
    is(n, b"script") || is(n, b"style") || is(n, b"textarea") || is(n, b"title") || is(n, b"xmp")
        || is(n, b"noembed") || is(n, b"noframes") || is(n, b"iframe")
}

fn is_void(n: &[u8]) -> bool {
    is(n, b"br") || is(n, b"img") || is(n, b"hr") || is(n, b"input") || is(n, b"meta") || is(n, b"link")
        || is(n, b"area") || is(n, b"base") || is(n, b"col") || is(n, b"embed") || is(n, b"param")
        || is(n, b"source") || is(n, b"track") || is(n, b"wbr")
}

#[derive(Default)]
struct Stats {
    comments: usize,
    hidden: usize,
    skipped: usize,
    invisible: usize,
}

fn tokenize(s: &[u8], stats: &mut Stats) -> Vec<Tok> {
    let n = s.len();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < n {
        if s[i] != b'<' {
            let mut j = i + 1;
            while j < n && s[j] != b'<' {
                j += 1;
            }
            toks.push(Tok { kind: Kind::Text, name: Vec::new(), a: i, b: j, closed: false });
            i = j;
            continue;
        }
        if starts_ci(s, i, b"<!--") {
            let e = find_ci(s, i + 4, b"-->");
            stats.comments += 1;
            i = if e < n { e + 3 } else { n };
            continue;
        }
        let c = if i + 1 < n { s[i + 1] } else { 0 };
        if c == b'!' || c == b'?' {
            let mut j = i + 2;
            while j < n && s[j] != b'>' {
                j += 1;
            }
            i = if j < n { j + 1 } else { n };
            continue;
        }
        if c == b'/' && i + 2 < n && is_alpha(s[i + 2]) {
            let mut j = i + 2;
            let mut name = Vec::new();
            while j < n && is_name_char(s[j]) {
                name.push(lower(s[j]));
                j += 1;
            }
            while j < n && s[j] != b'>' {
                j += 1;
            }
            toks.push(Tok { kind: Kind::End, name, a: 0, b: 0, closed: false });
            i = if j < n { j + 1 } else { n };
            continue;
        }
        if is_alpha(c) {
            let mut j = i + 1;
            let mut name = Vec::new();
            while j < n && is_name_char(s[j]) {
                name.push(lower(s[j]));
                j += 1;
            }
            let a = j;
            while j < n && s[j] != b'>' {
                if s[j] == b'"' || s[j] == b'\'' {
                    let q = s[j];
                    j += 1;
                    while j < n && s[j] != q {
                        j += 1;
                    }
                }
                if j < n {
                    j += 1;
                }
            }
            let b = j;
            let closed = b > a && s[b - 1] == b'/';
            i = if j < n { j + 1 } else { n };
            let raw = is_raw(&name) && !closed;
            let mut end = Vec::new();
            if raw {
                end.push(b'<');
                end.push(b'/');
                end.extend_from_slice(&name);
            }
            toks.push(Tok { kind: Kind::Start, name, a, b, closed });
            if raw {
                let e = find_ci(s, i, &end);
                if e > i {
                    toks.push(Tok { kind: Kind::Text, name: Vec::new(), a: i, b: e, closed: false });
                }
                i = e;
            }
            continue;
        }
        // A lone '<' is text.
        toks.push(Tok { kind: Kind::Text, name: Vec::new(), a: i, b: i + 1, closed: false });
        i += 1;
    }
    toks
}

/// The span of the value of attribute `want` (lowercase) among `s[a..b]`, if the tag has it.
fn attr(s: &[u8], a: usize, b: usize, want: &[u8]) -> Option<(usize, usize)> {
    let mut i = a;
    while i < b {
        while i < b && (is_space(s[i]) || s[i] == b'/') {
            i += 1;
        }
        let n0 = i;
        while i < b && !is_space(s[i]) && s[i] != b'=' && s[i] != b'/' {
            i += 1;
        }
        let n1 = i;
        while i < b && is_space(s[i]) {
            i += 1;
        }
        let mut v0 = i;
        let mut v1 = i;
        if i < b && s[i] == b'=' {
            i += 1;
            while i < b && is_space(s[i]) {
                i += 1;
            }
            if i < b && (s[i] == b'"' || s[i] == b'\'') {
                let q = s[i];
                i += 1;
                v0 = i;
                while i < b && s[i] != q {
                    i += 1;
                }
                v1 = i;
                if i < b {
                    i += 1;
                }
            } else {
                v0 = i;
                while i < b && !is_space(s[i]) {
                    i += 1;
                }
                v1 = i;
            }
        }
        if n1 > n0 && n1 - n0 == want.len() && starts_ci(s, n0, want) {
            return Some((v0, v1));
        }
        if i == n0 {
            i += 1;
        }
    }
    None
}

/// `decl` appears in the squeezed style text and is not the start of a longer number (`opacity:0.5`).
fn has_decl(style: &[u8], decl: &[u8]) -> bool {
    let mut from = 0;
    while from < style.len() {
        let k = find_ci(style, from, decl);
        if k >= style.len() {
            return false;
        }
        let after = k + decl.len();
        if after >= style.len() || !(style[after] == b'.' || is_digit(style[after])) {
            return true;
        }
        from = k + 1;
    }
    false
}

/// Hidden from a person by the tag itself.
fn hidden(s: &[u8], t: &Tok) -> bool {
    if attr(s, t.a, t.b, b"hidden").is_some() {
        return true;
    }
    if let Some((x, y)) = attr(s, t.a, t.b, b"style") {
        let mut st = Vec::new();
        let mut k = x;
        while k < y {
            if !is_space(s[k]) {
                st.push(lower(s[k]));
            }
            k += 1;
        }
        if has_decl(&st, b"display:none") || has_decl(&st, b"visibility:hidden") || has_decl(&st, b"font-size:0")
            || has_decl(&st, b"opacity:0")
        {
            return true;
        }
    }
    false
}

/// Never shown as text: dropped with all they hold.
fn is_dropped(n: &[u8]) -> bool {
    is(n, b"head") || is(n, b"script") || is(n, b"style") || is(n, b"template") || is(n, b"svg")
        || is(n, b"math") || is(n, b"iframe") || is(n, b"canvas") || is(n, b"object") || is(n, b"select")
        || is(n, b"button") || is(n, b"nav") || is(n, b"footer") || is(n, b"textarea") || is(n, b"noembed")
        || is(n, b"noframes") || is(n, b"title")
}

// ---------------------------------------------------------------------------------------------------------
// Characters

fn utf8(s: &[u8], i: usize, b: usize) -> (u32, usize) {
    let c = s[i] as u32;
    if c < 0x80 {
        return (c, 1);
    }
    let len;
    let mut v;
    if c >= 0xF0 && c < 0xF5 {
        len = 4;
        v = c & 0x07;
    } else if c >= 0xE0 && c < 0xF0 {
        len = 3;
        v = c & 0x0F;
    } else if c >= 0xC2 && c < 0xE0 {
        len = 2;
        v = c & 0x1F;
    } else {
        return (0xFFFD, 1);
    }
    if b - i < len {
        return (0xFFFD, 1);
    }
    let mut k = 1;
    while k < len {
        let d = s[i + k] as u32;
        if d & 0xC0 != 0x80 {
            return (0xFFFD, 1);
        }
        v = (v << 6) | (d & 0x3F);
        k += 1;
    }
    if (len == 3 && v < 0x800) || (len == 4 && (v < 0x10000 || v > 0x10FFFF)) || (v >= 0xD800 && v <= 0xDFFF) {
        return (0xFFFD, 1);
    }
    (v, len)
}

fn push_utf8(out: &mut Vec<u8>, cp: u32) {
    if cp < 0x80 {
        out.push(cp as u8);
    } else if cp < 0x800 {
        out.push((0xC0 | (cp >> 6)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    } else if cp < 0x10000 {
        out.push((0xE0 | (cp >> 12)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    } else {
        out.push((0xF0 | (cp >> 18)) as u8);
        out.push((0x80 | ((cp >> 12) & 0x3F)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    }
}

fn push_num(out: &mut Vec<u8>, n: usize) {
    let mut digits = [0u8; 20];
    let mut k = 0;
    let mut v = n;
    loop {
        digits[k] = b'0' + (v % 10) as u8;
        k += 1;
        v /= 10;
        if v == 0 || k == 20 {
            break;
        }
    }
    while k > 0 {
        k -= 1;
        out.push(digits[k]);
    }
}

/// Characters that a person does not see, and that can carry hidden instructions.
fn invisible(cp: u32) -> bool {
    (cp < 0x20 && cp != 0x09 && cp != 0x0A && cp != 0x0D)
        || (cp >= 0x7F && cp < 0xA0)
        || cp == 0xAD
        || cp == 0x180E
        || (cp >= 0x200B && cp <= 0x200F)
        || (cp >= 0x202A && cp <= 0x202E)
        || (cp >= 0x2060 && cp <= 0x2064)
        || (cp >= 0x2066 && cp <= 0x2069)
        || cp == 0xFEFF
        || (cp >= 0xE0000 && cp <= 0xE007F)
}

fn white(cp: u32) -> bool {
    cp == 0x20 || cp == 0x09 || cp == 0x0A || cp == 0x0D || cp == 0x0C || cp == 0xA0
}

fn named(n: &[u8]) -> u32 {
    if is(n, b"amp") { return 38; }
    if is(n, b"lt") { return 60; }
    if is(n, b"gt") { return 62; }
    if is(n, b"quot") { return 34; }
    if is(n, b"apos") { return 39; }
    if is(n, b"nbsp") { return 0xA0; }
    if is(n, b"copy") { return 0xA9; }
    if is(n, b"reg") { return 0xAE; }
    if is(n, b"trade") { return 0x2122; }
    if is(n, b"mdash") { return 0x2014; }
    if is(n, b"ndash") { return 0x2013; }
    if is(n, b"hellip") { return 0x2026; }
    if is(n, b"lsquo") { return 0x2018; }
    if is(n, b"rsquo") { return 0x2019; }
    if is(n, b"sbquo") { return 0x201A; }
    if is(n, b"ldquo") { return 0x201C; }
    if is(n, b"rdquo") { return 0x201D; }
    if is(n, b"bdquo") { return 0x201E; }
    if is(n, b"laquo") { return 0xAB; }
    if is(n, b"raquo") { return 0xBB; }
    if is(n, b"middot") { return 0xB7; }
    if is(n, b"bull") { return 0x2022; }
    if is(n, b"times") { return 0xD7; }
    if is(n, b"divide") { return 0xF7; }
    if is(n, b"deg") { return 0xB0; }
    if is(n, b"plusmn") { return 0xB1; }
    if is(n, b"para") { return 0xB6; }
    if is(n, b"sect") { return 0xA7; }
    if is(n, b"euro") { return 0x20AC; }
    if is(n, b"pound") { return 0xA3; }
    if is(n, b"cent") { return 0xA2; }
    if is(n, b"yen") { return 0xA5; }
    if is(n, b"larr") { return 0x2190; }
    if is(n, b"rarr") { return 0x2192; }
    if is(n, b"uarr") { return 0x2191; }
    if is(n, b"darr") { return 0x2193; }
    if is(n, b"le") { return 0x2264; }
    if is(n, b"ge") { return 0x2265; }
    if is(n, b"ne") { return 0x2260; }
    if is(n, b"minus") { return 0x2212; }
    if is(n, b"shy") { return 0xAD; }
    if is(n, b"zwj") { return 0x200D; }
    if is(n, b"zwnj") { return 0x200C; }
    if is(n, b"lrm") { return 0x200E; }
    if is(n, b"rlm") { return 0x200F; }
    if is(n, b"thinsp") { return 0x2009; }
    if is(n, b"ensp") { return 0x2002; }
    if is(n, b"emsp") { return 0x2003; }
    if is(n, b"hairsp") { return 0x200A; }
    if is(n, b"frac12") { return 0xBD; }
    if is(n, b"frac14") { return 0xBC; }
    if is(n, b"frac34") { return 0xBE; }
    if is(n, b"sup2") { return 0xB2; }
    if is(n, b"sup3") { return 0xB3; }
    if is(n, b"micro") { return 0xB5; }
    if is(n, b"pi") { return 0x3C0; }
    if is(n, b"acirc") { return 0xE2; }
    if is(n, b"Acirc") { return 0xC2; }
    if is(n, b"icirc") { return 0xEE; }
    if is(n, b"Icirc") { return 0xCE; }
    if is(n, b"abreve") { return 0x103; }
    if is(n, b"Abreve") { return 0x102; }
    if is(n, b"aacute") { return 0xE1; }
    if is(n, b"eacute") { return 0xE9; }
    if is(n, b"iacute") { return 0xED; }
    if is(n, b"oacute") { return 0xF3; }
    if is(n, b"uacute") { return 0xFA; }
    if is(n, b"agrave") { return 0xE0; }
    if is(n, b"egrave") { return 0xE8; }
    if is(n, b"auml") { return 0xE4; }
    if is(n, b"ouml") { return 0xF6; }
    if is(n, b"uuml") { return 0xFC; }
    if is(n, b"szlig") { return 0xDF; }
    if is(n, b"ccedil") { return 0xE7; }
    if is(n, b"ntilde") { return 0xF1; }
    0
}

/// Decodes the character reference at `s[i] == '&'`: the code point and how many bytes it used.
fn entity(s: &[u8], i: usize, b: usize) -> (u32, usize) {
    let mut j = i + 1;
    if j < b && s[j] == b'#' {
        j += 1;
        let hex = j < b && (s[j] == b'x' || s[j] == b'X');
        if hex {
            j += 1;
        }
        let d0 = j;
        let mut v: u32 = 0;
        while j < b && j - d0 < 8 {
            let c = s[j];
            let d = if is_digit(c) {
                (c - b'0') as u32
            } else if hex && lower(c) >= b'a' && lower(c) <= b'f' {
                (lower(c) - b'a' + 10) as u32
            } else {
                break;
            };
            v = if hex { v * 16 + d } else { v * 10 + d };
            j += 1;
        }
        if j == d0 {
            return (38, 1);
        }
        if j < b && s[j] == b';' {
            j += 1;
        }
        if v == 0 || v > 0x10FFFF || (v >= 0xD800 && v <= 0xDFFF) {
            v = 0xFFFD;
        }
        return (v, j - i);
    }
    let n0 = j;
    while j < b && (is_alpha(s[j]) || is_digit(s[j])) && j - n0 < 10 {
        j += 1;
    }
    if j > n0 {
        let cp = named(&s[n0..j]);
        if cp != 0 {
            if j < b && s[j] == b';' {
                return (cp, j + 1 - i);
            }
            // A few old names work without the semicolon.
            let name = &s[n0..j];
            if is(name, b"amp") || is(name, b"lt") || is(name, b"gt") || is(name, b"quot") || is(name, b"nbsp")
                || is(name, b"copy")
            {
                return (cp, j - i);
            }
        }
    }
    (38, 1)
}

/// The text of `s[a..b]` with references decoded and outer white space trimmed.
fn decoded(s: &[u8], a: usize, b: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = a;
    while i < b {
        let (cp, len) = if s[i] == b'&' { entity(s, i, b) } else { utf8(s, i, b) };
        if !invisible(cp) {
            push_utf8(&mut out, cp);
        }
        i += len;
    }
    let mut x = 0;
    while x < out.len() && is_space(out[x]) {
        x += 1;
    }
    let mut y = out.len();
    while y > x && is_space(out[y - 1]) {
        y -= 1;
    }
    out[x..y].to_vec()
}

// ---------------------------------------------------------------------------------------------------------
// Links

fn index_of(s: &[u8], c: u8, from: usize) -> usize {
    let mut i = from;
    while i < s.len() && s[i] != c {
        i += 1;
    }
    i
}

/// `href` made absolute against `base` (an absolute URL, or empty to keep `href` as it is).
fn resolve(base: &[u8], href: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let colon = index_of(href, b':', 0);
    let slash = index_of(href, b'/', 0);
    let has_scheme = colon < href.len() && colon < slash && colon > 0;
    if has_scheme || base.is_empty() {
        out.extend_from_slice(href);
        return out;
    }
    let sep = find_ci(base, 0, b"://");
    if sep >= base.len() {
        out.extend_from_slice(href);
        return out;
    }
    let origin_end = index_of(base, b'/', sep + 3);
    if starts_ci(href, 0, b"//") {
        out.extend_from_slice(&base[..sep + 1]);
        out.extend_from_slice(href);
        return out;
    }
    out.extend_from_slice(&base[..origin_end]);
    if starts_ci(href, 0, b"/") {
        out.extend_from_slice(href);
        return out;
    }
    // The base's path, without its query, fragment or last segment.
    let mut path_end = origin_end;
    while path_end < base.len() && base[path_end] != b'?' && base[path_end] != b'#' {
        path_end += 1;
    }
    if starts_ci(href, 0, b"?") || starts_ci(href, 0, b"#") {
        out.extend_from_slice(&base[origin_end..path_end]);
        out.extend_from_slice(href);
        return out;
    }
    let mut segments: Vec<Vec<u8>> = Vec::new();
    let mut k = origin_end;
    while k < path_end {
        let e = index_of(&base[..path_end], b'/', k + 1);
        segments.push(base[k + 1..e].to_vec());
        k = e;
    }
    if !segments.is_empty() {
        segments.pop();
    }
    let mut h = 0;
    while h < href.len() {
        let e = index_of(href, b'/', h);
        let part = &href[h..e];
        let last = e >= href.len();
        if is(part, b"..") {
            if !segments.is_empty() {
                segments.pop();
            }
            if last {
                segments.push(Vec::new());
            }
        } else if is(part, b".") {
            if last {
                segments.push(Vec::new());
            }
        } else {
            segments.push(part.to_vec());
        }
        h = if last { href.len() } else { e + 1 };
    }
    let mut n = 0;
    while n < segments.len() {
        out.push(b'/');
        out.extend_from_slice(&segments[n]);
        n += 1;
    }
    if segments.is_empty() {
        out.push(b'/');
    }
    out
}

// ---------------------------------------------------------------------------------------------------------
// Markdown

#[derive(Clone, Copy, PartialEq)]
enum Tag {
    P,
    Br,
    Hr,
    H(u8),
    Ul,
    Ol,
    Li,
    Quote,
    Pre,
    Code,
    Strong,
    Em,
    A,
    Img,
    Table,
    Tr,
    Cell,
    Block,
    Other,
}

fn tag(n: &[u8]) -> Tag {
    if is(n, b"p") { return Tag::P; }
    if is(n, b"a") { return Tag::A; }
    if is(n, b"br") { return Tag::Br; }
    if is(n, b"li") { return Tag::Li; }
    if is(n, b"td") || is(n, b"th") { return Tag::Cell; }
    if is(n, b"tr") { return Tag::Tr; }
    if is(n, b"b") || is(n, b"strong") { return Tag::Strong; }
    if is(n, b"i") || is(n, b"em") { return Tag::Em; }
    if is(n, b"code") || is(n, b"kbd") || is(n, b"samp") || is(n, b"tt") { return Tag::Code; }
    if n.len() == 2 && n[0] == b'h' && n[1] >= b'1' && n[1] <= b'6' { return Tag::H(n[1] - b'0'); }
    if is(n, b"ul") || is(n, b"menu") { return Tag::Ul; }
    if is(n, b"ol") { return Tag::Ol; }
    if is(n, b"img") { return Tag::Img; }
    if is(n, b"hr") { return Tag::Hr; }
    if is(n, b"pre") { return Tag::Pre; }
    if is(n, b"blockquote") { return Tag::Quote; }
    if is(n, b"table") { return Tag::Table; }
    if is(n, b"div") || is(n, b"section") || is(n, b"article") || is(n, b"main") || is(n, b"header")
        || is(n, b"aside") || is(n, b"figure") || is(n, b"figcaption") || is(n, b"address") || is(n, b"details")
        || is(n, b"summary") || is(n, b"center") || is(n, b"fieldset") || is(n, b"legend") || is(n, b"caption")
        || is(n, b"dl") || is(n, b"dt") || is(n, b"dd") || is(n, b"form") || is(n, b"body") || is(n, b"noscript")
        || is(n, b"hgroup") || is(n, b"search")
    {
        return Tag::Block;
    }
    Tag::Other
}

struct Inline {
    tag: Tag,
    /// Its opening mark is written, not still pending.
    flushed: bool,
    open: Vec<u8>,
    url: Vec<u8>,
}

struct Table {
    data: bool,
    rows: usize,
    cells: usize,
    in_row: bool,
    in_cell: bool,
}

struct Conv<'a> {
    s: &'a [u8],
    base: Vec<u8>,
    out: Vec<u8>,
    /// Line breaks wanted before the next visible character.
    breaks: usize,
    space: bool,
    line_start: bool,
    /// Line prefixes: b'q' a quote, b'l' a list, b'n' nothing.
    ctx: Vec<u8>,
    lists: Vec<(bool, usize)>,
    marker: Vec<u8>,
    pending: Vec<u8>,
    inline: Vec<Inline>,
    tables: Vec<Table>,
    pre: usize,
    pre_first: bool,
    heading: usize,
    urls: Vec<Vec<u8>>,
    numbers: HashMap<Vec<u8>, usize>,
    stats: Stats,
}

impl<'a> Conv<'a> {
    fn in_cell(&self) -> bool {
        match self.tables.last() {
            Some(t) => t.data && t.in_cell,
            None => false,
        }
    }

    fn in_list(&self) -> bool {
        match self.ctx.last() {
            Some(c) => *c == b'l',
            None => false,
        }
    }

    fn block(&mut self, n: usize) {
        if self.pre > 0 {
            return;
        }
        if self.heading > 0 || self.in_cell() {
            self.space = true;
            return;
        }
        let n = if self.in_list() && n > 1 { 1 } else { n };
        if n > self.breaks {
            self.breaks = n;
        }
    }

    /// Everything that has to come before a visible character: breaks, the line's prefix, a space and the
    /// opening marks of elements that now have content.
    fn begin(&mut self) {
        if self.out.is_empty() {
            self.breaks = 0;
        }
        if self.breaks > 0 {
            let mut have = 0;
            while have < self.out.len() && have < 2 && self.out[self.out.len() - 1 - have] == b'\n' {
                have += 1;
            }
            while have < self.breaks {
                self.out.push(b'\n');
                have += 1;
            }
            self.breaks = 0;
            self.line_start = true;
            self.space = false;
        }
        if self.line_start {
            let mut last_list = self.ctx.len();
            let mut k = 0;
            while k < self.ctx.len() {
                if self.ctx[k] == b'l' {
                    last_list = k;
                }
                k += 1;
            }
            k = 0;
            while k < self.ctx.len() {
                let c = self.ctx[k];
                if c == b'q' {
                    self.out.extend_from_slice(b"> ");
                } else if c == b'l' {
                    if k == last_list && !self.marker.is_empty() {
                        self.out.extend_from_slice(&self.marker);
                    } else {
                        self.out.extend_from_slice(b"  ");
                    }
                }
                k += 1;
            }
            self.marker.clear();
            self.line_start = false;
            self.space = false;
        }
        if self.space {
            self.out.push(b' ');
            self.space = false;
        }
        if !self.pending.is_empty() {
            self.out.extend_from_slice(&self.pending);
            self.pending.clear();
            let mut k = 0;
            while k < self.inline.len() {
                self.inline[k].flushed = true;
                k += 1;
            }
        }
    }

    fn raw(&mut self, text: &[u8]) {
        self.begin();
        self.out.extend_from_slice(text);
    }

    fn put(&mut self, cp: u32) {
        if self.pre > 0 {
            if cp == 0x0D {
                return;
            }
            if cp == 0x0A {
                if !self.pre_first {
                    self.out.push(b'\n');
                    self.line_start = true;
                }
                self.pre_first = false;
                return;
            }
            self.pre_first = false;
            if invisible(cp) && cp != 0x09 {
                self.stats.invisible += 1;
                return;
            }
            self.begin();
            push_utf8(&mut self.out, cp);
            return;
        }
        if white(cp) {
            self.space = true;
            return;
        }
        if invisible(cp) {
            self.stats.invisible += 1;
            return;
        }
        self.begin();
        if cp == b'|' as u32 && self.in_cell() {
            self.out.push(b'\\');
        }
        push_utf8(&mut self.out, cp);
    }

    fn text(&mut self, a: usize, b: usize) {
        let s = self.s;
        let mut i = a;
        while i < b {
            let (cp, len) = if s[i] == b'&' { entity(s, i, b) } else { utf8(s, i, b) };
            self.put(cp);
            i += len;
        }
    }

    fn open(&mut self, tag: Tag, mark: &[u8], url: Vec<u8>) {
        self.pending.extend_from_slice(mark);
        self.inline.push(Inline { tag, flushed: false, open: mark.to_vec(), url });
    }

    fn close(&mut self, tag: Tag) {
        let mut k = self.inline.len();
        let mut found = false;
        while k > 0 {
            k -= 1;
            if self.inline[k].tag == tag {
                found = true;
                break;
            }
        }
        if !found {
            return;
        }
        while self.inline.len() > k {
            let e = match self.inline.pop() {
                Some(e) => e,
                None => return,
            };
            if !e.flushed {
                let keep = self.pending.len().saturating_sub(e.open.len());
                self.pending.truncate(keep);
                continue;
            }
            match e.tag {
                Tag::Strong => self.out.extend_from_slice(b"**"),
                Tag::Em => self.out.push(b'*'),
                Tag::Code => self.out.push(b'`'),
                Tag::A => {
                    let known = match self.numbers.get(&e.url) {
                        Some(n) => Some(*n),
                        None => None,
                    };
                    let n = match known {
                        Some(n) => n,
                        None => {
                            self.urls.push(e.url.clone());
                            let n = self.urls.len();
                            self.numbers.insert(e.url, n);
                            n
                        }
                    };
                    self.out.extend_from_slice(b"][");
                    push_num(&mut self.out, n);
                    self.out.push(b']');
                }
                _ => {}
            }
        }
    }

    fn has_inline(&self, tag: Tag) -> bool {
        let mut k = 0;
        while k < self.inline.len() {
            if self.inline[k].tag == tag {
                return true;
            }
            k += 1;
        }
        false
    }

    fn end_row(&mut self) {
        let mut sep = 0;
        match self.tables.last_mut() {
            Some(t) => {
                if !t.in_row {
                    return;
                }
                t.in_row = false;
                t.in_cell = false;
                if t.data && t.cells > 0 {
                    if t.rows == 0 {
                        sep = t.cells;
                    }
                    t.rows += 1;
                }
            }
            None => return,
        }
        let data = match self.tables.last() {
            Some(t) => t.data,
            None => false,
        };
        if data {
            self.out.extend_from_slice(b" |");
        }
        if sep > 0 {
            self.block(1);
            self.raw(b"|");
            let mut k = 0;
            while k < sep {
                self.out.extend_from_slice(b"---|");
                k += 1;
            }
        }
        self.block(1);
    }

    fn start(&mut self, toks: &[Tok], i: usize) {
        let s = self.s;
        let t = &toks[i];
        match tag(&t.name) {
            Tag::P => self.block(2),
            Tag::Block => self.block(1),
            Tag::Br => {
                if self.pre > 0 {
                    self.out.push(b'\n');
                    self.line_start = true;
                } else {
                    self.block(1);
                }
            }
            Tag::Hr => {
                self.block(2);
                self.raw(b"---");
                self.block(2);
            }
            Tag::H(level) => {
                self.block(2);
                let mut mark = Vec::new();
                let mut k = 0;
                while k < level {
                    mark.push(b'#');
                    k += 1;
                }
                mark.push(b' ');
                if self.heading == 0 && !self.in_cell() {
                    self.open(Tag::H(level), &mark, Vec::new());
                }
                self.heading += 1;
            }
            Tag::Ul | Tag::Ol => {
                let ordered = tag(&t.name) == Tag::Ol;
                let mut first = 1;
                if ordered {
                    if let Some((x, y)) = attr(s, t.a, t.b, b"start") {
                        let mut v: usize = 0;
                        let mut k = x;
                        while k < y && is_digit(s[k]) && v < 100_000 {
                            v = v * 10 + (s[k] - b'0') as usize;
                            k += 1;
                        }
                        if k > x {
                            first = v;
                        }
                    }
                }
                self.block(1);
                self.ctx.push(if self.in_cell() || self.heading > 0 { b'n' } else { b'l' });
                self.lists.push((ordered, first));
            }
            Tag::Li => {
                self.block(1);
                if self.in_cell() || self.heading > 0 {
                    return;
                }
                let mut marker = Vec::new();
                match self.lists.last_mut() {
                    Some(l) => {
                        if l.0 {
                            push_num(&mut marker, l.1);
                            marker.extend_from_slice(b". ");
                            l.1 = l.1.saturating_add(1);
                        } else {
                            marker.extend_from_slice(b"- ");
                        }
                    }
                    None => marker.extend_from_slice(b"- "),
                }
                if self.in_list() {
                    self.marker = marker;
                } else {
                    // An item with no list around it.
                    self.raw(&marker);
                }
            }
            Tag::Quote => {
                self.block(2);
                self.ctx.push(if self.in_cell() { b'n' } else { b'q' });
            }
            Tag::Pre => {
                self.block(2);
                if self.pre == 0 {
                    self.raw(b"```");
                    self.out.push(b'\n');
                    self.line_start = true;
                    self.pre_first = true;
                }
                self.pre += 1;
            }
            Tag::Code => {
                if self.pre == 0 {
                    self.open(Tag::Code, b"`", Vec::new());
                }
            }
            Tag::Strong => {
                if self.pre == 0 && self.heading == 0 {
                    self.open(Tag::Strong, b"**", Vec::new());
                }
            }
            Tag::Em => {
                if self.pre == 0 && self.heading == 0 {
                    self.open(Tag::Em, b"*", Vec::new());
                }
            }
            Tag::A => {
                if self.has_inline(Tag::A) {
                    return;
                }
                if let Some((x, y)) = attr(s, t.a, t.b, b"href") {
                    let href = decoded(s, x, y);
                    if href.is_empty() || href[0] == b'#' || starts_ci(&href, 0, b"javascript:") {
                        return;
                    }
                    let url = resolve(&self.base, &href);
                    self.open(Tag::A, b"[", url);
                }
            }
            Tag::Img => {
                if let Some((x, y)) = attr(s, t.a, t.b, b"alt") {
                    let alt = decoded(s, x, y);
                    if !alt.is_empty() {
                        self.raw(b"[image: ");
                        let mut k = 0;
                        while k < alt.len() {
                            let (cp, len) = utf8(&alt, k, alt.len());
                            self.put(cp);
                            k += len;
                        }
                        self.out.push(b']');
                    }
                }
            }
            Tag::Table => {
                // A data table has header cells and no table inside it; any other is for layout.
                let mut depth = 1;
                let mut th = false;
                let mut nested = false;
                let mut j = i + 1;
                while j < toks.len() {
                    let u = &toks[j];
                    if is(&u.name, b"table") {
                        if u.kind == Kind::Start {
                            depth += 1;
                            nested = true;
                        } else if u.kind == Kind::End {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                    } else if u.kind == Kind::Start && depth == 1 && is(&u.name, b"th") {
                        th = true;
                    }
                    j += 1;
                }
                self.block(2);
                self.tables.push(Table { data: th && !nested, rows: 0, cells: 0, in_row: false, in_cell: false });
            }
            Tag::Tr => {
                self.end_row();
                if let Some(t) = self.tables.last_mut() {
                    t.in_row = true;
                    t.in_cell = false;
                    t.cells = 0;
                }
                self.block(1);
            }
            Tag::Cell => {
                let mut data = false;
                let mut first = false;
                if let Some(t) = self.tables.last_mut() {
                    if !t.in_row {
                        t.in_row = true;
                        t.cells = 0;
                    }
                    data = t.data;
                    first = t.cells == 0;
                    t.cells += 1;
                    t.in_cell = false;
                }
                if data {
                    let mark: &[u8] = if first { b"| " } else { b" | " };
                    self.raw(mark);
                    if let Some(t) = self.tables.last_mut() {
                        t.in_cell = true;
                    }
                } else {
                    self.space = true;
                }
            }
            Tag::Other => {}
        }
    }

    fn end(&mut self, name: &[u8]) {
        match tag(name) {
            Tag::P => self.block(2),
            Tag::Block => self.block(1),
            Tag::H(_) => {
                if self.heading > 0 {
                    self.heading -= 1;
                }
                if self.heading == 0 {
                    let mut k = self.inline.len();
                    while k > 0 {
                        k -= 1;
                        if let Tag::H(_) = self.inline[k].tag {
                            let t = self.inline[k].tag;
                            self.close(t);
                            break;
                        }
                    }
                }
                self.block(2);
            }
            Tag::Ul | Tag::Ol => {
                let mut k = self.ctx.len();
                while k > 0 {
                    k -= 1;
                    if self.ctx[k] == b'l' || self.ctx[k] == b'n' {
                        self.ctx.truncate(k);
                        break;
                    }
                }
                self.lists.pop();
                self.marker.clear();
                self.block(2);
            }
            Tag::Li => self.block(1),
            Tag::Quote => {
                let mut k = self.ctx.len();
                while k > 0 {
                    k -= 1;
                    if self.ctx[k] == b'q' || self.ctx[k] == b'n' {
                        self.ctx.truncate(k);
                        break;
                    }
                }
                self.block(2);
            }
            Tag::Pre => {
                if self.pre == 1 {
                    if !self.out.is_empty() && self.out[self.out.len() - 1] != b'\n' {
                        self.out.push(b'\n');
                    }
                    self.line_start = true;
                    self.pre = 0;
                    self.raw(b"```");
                    self.block(2);
                } else if self.pre > 1 {
                    self.pre -= 1;
                }
            }
            Tag::Code => self.close(Tag::Code),
            Tag::Strong => self.close(Tag::Strong),
            Tag::Em => self.close(Tag::Em),
            Tag::A => self.close(Tag::A),
            Tag::Table => {
                self.end_row();
                self.tables.pop();
                self.block(2);
            }
            Tag::Tr => self.end_row(),
            Tag::Cell => {
                if let Some(t) = self.tables.last_mut() {
                    t.in_cell = false;
                }
            }
            _ => {}
        }
    }
}

/// The token after the end of the element that starts at `i`, matching names only.
fn element_end(toks: &[Tok], i: usize) -> usize {
    let mut depth = 0usize;
    let mut j = i;
    while j < toks.len() {
        let u = &toks[j];
        if is(&u.name, &toks[i].name) {
            if u.kind == Kind::Start && !u.closed {
                depth += 1;
            } else if u.kind == Kind::End {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return j;
                }
            }
        }
        j += 1;
    }
    toks.len()
}

struct Converted {
    page: Vec<u8>,
    tokens: usize,
    links: usize,
    stats: Stats,
    /// Where the list of numbered links begins in `page`: before it are the header and the text.
    text_end: usize,
    /// The numbered links: `[n]` in the text is `urls[n - 1]`.
    urls: Vec<Vec<u8>>,
}

/// The Markdown for the page `s`, whose address is `base` (empty if unknown).
fn convert(s: &[u8], base_in: &[u8]) -> Converted {
    let mut base = base_in.to_vec();
    let mut stats = Stats::default();
    let toks = tokenize(s, &mut stats);

    // The title, a <base> that changes where links point, and the page's main part if it has exactly one.
    let mut title = Vec::new();
    let mut mains = Vec::new();
    let mut articles = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if t.kind == Kind::Start {
            if title.is_empty() && is(&t.name, b"title") && i + 1 < toks.len() && toks[i + 1].kind == Kind::Text {
                title = decoded(s, toks[i + 1].a, toks[i + 1].b);
            } else if is(&t.name, b"base") {
                if let Some((x, y)) = attr(s, t.a, t.b, b"href") {
                    let href = decoded(s, x, y);
                    base = resolve(&base, &href);
                }
            } else if is(&t.name, b"main") {
                mains.push(i);
            } else if is(&t.name, b"article") {
                articles.push(i);
            } else if let Some((x, y)) = attr(s, t.a, t.b, b"role") {
                if is(&s[x..y], b"main") {
                    mains.push(i);
                }
            }
        }
        i += 1;
    }
    let mut from = 0;
    let mut to = toks.len();
    if mains.len() == 1 {
        from = mains[0];
        to = element_end(&toks, from);
    } else if mains.is_empty() && articles.len() == 1 {
        from = articles[0];
        to = element_end(&toks, from);
    }

    let mut c = Conv {
        s,
        base: base.clone(),
        out: Vec::new(),
        breaks: 0,
        space: false,
        line_start: true,
        ctx: Vec::new(),
        lists: Vec::new(),
        marker: Vec::new(),
        pending: Vec::new(),
        inline: Vec::new(),
        tables: Vec::new(),
        pre: 0,
        pre_first: false,
        heading: 0,
        urls: Vec::new(),
        numbers: HashMap::new(),
        stats,
    };

    // Elements that are dropped with everything inside them.
    let mut skip_name: Vec<u8> = Vec::new();
    let mut skip_depth = 0usize;
    let mut i = from;
    while i < to {
        let t = &toks[i];
        i += 1;
        if skip_depth > 0 {
            if is(&t.name, &skip_name) {
                if t.kind == Kind::Start && !t.closed {
                    skip_depth += 1;
                } else if t.kind == Kind::End {
                    skip_depth -= 1;
                }
            } else if t.kind == Kind::Start && is(&skip_name, b"head") && is(&t.name, b"body") {
                // A page that never closes its head.
                skip_depth = 0;
                c.start(&toks, i - 1);
            }
            continue;
        }
        match t.kind {
            Kind::Text => c.text(t.a, t.b),
            Kind::End => c.end(&t.name),
            Kind::Start => {
                let is_hidden = hidden(s, t);
                let dialog_closed = is(&t.name, b"dialog") && attr(s, t.a, t.b, b"open").is_none();
                // A link to the page in another language, such as Wikipedia's list of 300.
                let other_language = is(&t.name, b"a") && attr(s, t.a, t.b, b"hreflang").is_some();
                if is_hidden || dialog_closed || other_language || is_dropped(&t.name) {
                    if is_hidden || dialog_closed {
                        c.stats.hidden += 1;
                    } else {
                        c.stats.skipped += 1;
                    }
                    if !is_void(&t.name) && !t.closed {
                        skip_name = t.name.clone();
                        skip_depth = 1;
                    }
                    continue;
                }
                c.start(&toks, i - 1);
            }
        }
    }
    c.close_all();

    // The page: a header, the text, then the numbered links.
    let mut page = Vec::new();
    if !title.is_empty() {
        page.extend_from_slice(b"Title: ");
        page.extend_from_slice(&title);
        page.push(b'\n');
    }
    if !base.is_empty() {
        page.extend_from_slice(b"URL: ");
        page.extend_from_slice(&base);
        page.push(b'\n');
    }
    if !page.is_empty() {
        page.push(b'\n');
    }
    let mut end = c.out.len();
    while end > 0 && is_space(c.out[end - 1]) {
        end -= 1;
    }
    page.extend_from_slice(&c.out[..end]);
    page.push(b'\n');
    let text_end = page.len();
    if !c.urls.is_empty() {
        page.push(b'\n');
        let mut k = 0;
        while k < c.urls.len() {
            page.push(b'[');
            push_num(&mut page, k + 1);
            page.extend_from_slice(b"]: ");
            page.extend_from_slice(&c.urls[k]);
            page.push(b'\n');
            k += 1;
        }
    }
    let links = c.urls.len();
    let urls = std::mem::replace(&mut c.urls, Vec::new());
    Converted { page, tokens: toks.len(), links, stats: c.stats, text_end, urls }
}

/// A page as lector shows it: fetched, and turned into Markdown unless it is already text. Also the address it
/// ended at, after redirects.
fn load(address: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let p = fetch(address, false)?;
    let mut page = p.text;
    if !p.urls.is_empty() {
        page.push(b'\n');
        let mut k = 0;
        while k < p.urls.len() {
            page.push(b'[');
            push_num(&mut page, k + 1);
            page.extend_from_slice(b"]: ");
            page.extend_from_slice(&p.urls[k]);
            page.push(b'\n');
            k += 1;
        }
    }
    Ok((page, p.url))
}

/// A page as an agent gets it: the header and the text, apart from the numbered links they point to.
struct Fetched {
    text: Vec<u8>,
    urls: Vec<Vec<u8>>,
    url: Vec<u8>,
    status: u16,
    bytes: usize,
}

/// Fetches a page and turns it into Markdown unless it is already text. With `public_only`, addresses that are not
/// on the public internet are refused.
fn fetch(address: &[u8], public_only: bool) -> Result<Fetched, String> {
    let mut timing = http::Timing { connect_ms: 0.0, handshake_ms: 0.0, transfer_ms: 0.0, bytes: 0, suite: 0, tls: String::new(), redirects: 0 };
    let response = http::get(address, &mut timing, public_only)?;
    let ct = response.content_type.as_slice();
    let plain = starts_ci(ct, 0, b"text/plain") || starts_ci(ct, 0, b"text/markdown");
    let (mut text, urls) = if plain {
        (response.body, Vec::new())
    } else {
        let mut c = convert(&response.body, &response.url);
        c.page.truncate(c.text_end);
        (c.page, c.urls)
    };
    if response.status != 200 {
        let mut note = format!("> The server answered with status {}.\n\n", response.status).into_bytes();
        note.extend_from_slice(&text);
        text = note;
    }
    Ok(Fetched { text, urls, url: response.url, status: response.status, bytes: timing.bytes })
}

const USAGE: &str = "usage: lector [-v] URL                 fetch a page and print it as Markdown
       lector [-v] --stdin [URL] < page.html   convert a saved page (URL makes links absolute)
       lector --mcp [--allow-private]          serve the tool `read` to AI agents over MCP (stdin and stdout)
       lector --selftest                       check the cryptography against published test vectors
       lector --window [URL]                   read pages in a window that lector draws itself (X11)
       lector --snapshot OUT.ppm [--stdin] [URL]   draw the page's first screen to a picture, with no window
       tools/dev.sh [URL]                      develop: one window that each new build takes over";

fn main() -> std::io::Result<()> {
    let mut verbose = false;
    let mut from_stdin = false;
    let mut selftest = false;
    let mut open_window = false;
    let mut snapshot: Option<String> = None;
    let mut want_snapshot = false;
    let mut hold: Option<String> = None;
    let mut want_hold = false;
    let mut into: Option<String> = None;
    let mut want_into = false;
    let mut mcp = false;
    let mut allow_private = false;
    let mut address = Vec::new();
    let mut args = std::env::args();
    args.next();
    for arg in args {
        let a = arg.as_bytes();
        if is(a, b"-v") {
            verbose = true;
        } else if is(a, b"--stdin") {
            from_stdin = true;
        } else if is(a, b"--selftest") {
            selftest = true;
        } else if is(a, b"--window") {
            open_window = true;
        } else if is(a, b"--snapshot") {
            want_snapshot = true;
        } else if is(a, b"--mcp") {
            mcp = true;
        } else if is(a, b"--allow-private") {
            allow_private = true;
        } else if is(a, b"--hold") {
            want_hold = true;
        } else if is(a, b"--into") {
            want_into = true;
            open_window = true;
        } else if want_snapshot && snapshot.is_none() {
            snapshot = Some(arg);
        } else if want_hold && hold.is_none() {
            hold = Some(arg);
        } else if want_into && into.is_none() {
            into = Some(arg);
        } else if is(a, b"-h") || is(a, b"--help") {
            println!("{}", USAGE);
            return Ok(());
        } else {
            address = arg.into_bytes();
        }
    }
    if selftest {
        if selftest::run() {
            return Ok(());
        }
        std::process::exit(1);
    }
    if mcp {
        return mcp::serve(!allow_private);
    }
    if let Some(dir) = hold {
        if let Err(e) = window::hold(&dir) {
            eprintln!("lector: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }
    if open_window && !from_stdin {
        if let Err(e) = window::run(address, None, into) {
            eprintln!("lector: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }
    if !from_stdin && address.is_empty() {
        eprintln!("{}", USAGE);
        std::process::exit(2);
    }

    let started = std::time::Instant::now();
    let mut input = Vec::new();
    let mut base = address.clone();
    let mut timing = http::Timing { connect_ms: 0.0, handshake_ms: 0.0, transfer_ms: 0.0, bytes: 0, suite: 0, tls: String::new(), redirects: 0 };
    let mut plain_text = false;
    if from_stdin {
        std::io::stdin().read_to_end(&mut input)?;
    } else {
        let response = match http::get(&address, &mut timing, false) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("lector: {}", e);
                std::process::exit(1);
            }
        };
        if response.status != 200 {
            eprintln!("lector: the server answered with status {}", response.status);
        }
        let ct = response.content_type.as_slice();
        plain_text = starts_ci(ct, 0, b"text/plain") || starts_ci(ct, 0, b"text/markdown");
        base = response.url;
        input = response.body;
    }

    let convert_start = std::time::Instant::now();
    let converted = if plain_text {
        Converted { page: input.clone(), tokens: 0, links: 0, stats: Stats::default(), text_end: input.len(), urls: Vec::new() }
    } else {
        convert(&input, &base)
    };
    let convert_ms = convert_start.elapsed().as_secs_f64() * 1000.0;

    if open_window {
        if let Err(e) = window::run(base, Some(converted.page), into) {
            eprintln!("lector: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }

    if let Some(path) = snapshot {
        let fonts_start = std::time::Instant::now();
        let fonts = match text::load_fonts() {
            Ok(f) => f,
            Err(e) => {
                eprintln!("lector: {}", e);
                std::process::exit(1);
            }
        };
        let fonts_ms = fonts_start.elapsed().as_secs_f64() * 1000.0;
        let scale = match std::env::var("LECTOR_SCALE") {
            Ok(v) => v.parse::<f32>().unwrap_or(2.0),
            Err(_) => 2.0,
        };
        let layout_start = std::time::Instant::now();
        let mut page = text::Page::new(fonts, converted.page, 1152, scale);
        let layout_ms = layout_start.elapsed().as_secs_f64() * 1000.0;
        let paint_start = std::time::Instant::now();
        let picture = text::snapshot(&mut page, 1152, 2400);
        let paint_ms = paint_start.elapsed().as_secs_f64() * 1000.0;
        let again_start = std::time::Instant::now();
        let _ = text::snapshot(&mut page, 1152, 2400);
        let again_ms = again_start.elapsed().as_secs_f64() * 1000.0;
        std::fs::write(&path, &picture)?;
        eprintln!(
            "lector: fonts {:.1} ms, layout {:.1} ms ({} px tall, {} links), first paint {:.1} ms ({} different letters drawn), cached paint {:.1} ms",
            fonts_ms, layout_ms, page.height, page.urls.len(), paint_ms, page.cached_glyphs(), again_ms
        );
        return Ok(());
    }

    let mut stdout = std::io::stdout();
    stdout.write_all(&converted.page)?;
    stdout.flush()?;

    if verbose {
        if !from_stdin {
            let suite = if timing.suite != 0 { timing.tls.clone() } else { String::from("plain HTTP") };
            eprintln!(
                "lector: {} | connect {:.1} ms, handshake {:.1} ms, download {:.1} ms ({} bytes), {} redirects",
                suite, timing.connect_ms, timing.handshake_ms, timing.transfer_ms, timing.bytes, timing.redirects
            );
            if timing.suite != 0 {
                eprintln!("lector: warning: the server's certificate is not checked yet (see README.md)");
            }
        }
        eprintln!(
            "lector: converted {} bytes to {} in {:.1} ms; {} tokens, {} links; dropped {} comments, {} hidden elements, {} invisible characters, {} script/style/nav and similar",
            input.len(),
            converted.page.len(),
            convert_ms,
            converted.tokens,
            converted.links,
            converted.stats.comments,
            converted.stats.hidden,
            converted.stats.invisible,
            converted.stats.skipped
        );
        eprintln!("lector: total {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(())
}

impl<'a> Conv<'a> {
    /// Closes the inline elements still open at the end of the page.
    fn close_all(&mut self) {
        if let Some(e) = self.inline.first() {
            let t = e.tag;
            self.close(t);
        }
        if self.pre > 0 {
            self.pre = 1;
            self.end(b"pre");
        }
    }
}
