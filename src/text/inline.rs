// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The inline markup of one line (bold, italic, code, links) and the small readers that the layout shares.
use super::*;

pub(crate) fn digits(s: &[u8], i: usize) -> (usize, usize) {
    let mut n = 0usize;
    let mut j = i;
    while j < s.len() && s[j] >= b'0' && s[j] <= b'9' && j < i + 6 {
        n = n * 10 + (s[j] - b'0') as usize;
        j += 1;
    }
    (n, j)
}

/// Where the `]` that closes the `[` at `i` is, counting nested brackets.
pub(crate) fn closing(s: &[u8], i: usize) -> Option<usize> {
    let mut depth = 0;
    let mut j = i;
    while j < s.len() {
        if s[j] == b'\\' {
            j += 2;
            continue;
        }
        if s[j] == b'[' {
            depth += 1;
        } else if s[j] == b']' {
            depth -= 1;
            if depth == 0 {
                return Some(j);
            }
        }
        j += 1;
    }
    None
}

pub(crate) fn find(s: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    let mut j = from;
    while j + what.len() <= s.len() {
        if &s[j..j + what.len()] == what {
            return Some(j);
        }
        j += 1;
    }
    None
}

pub(crate) fn space(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// The characters of one line of lector's Markdown, with `**bold**`, `*italic*`, `` `code` `` and `[text][n]`
/// links read as looks rather than shown. lector escapes only `|` in table cells, so a `*` is markup only where
/// it touches a word on the inside, as CommonMark's flanking rule says.
pub(crate) fn inline(s: &[u8], base: u8, color: [u8; 3], out: &mut Vec<Ch>) {
    let mut bold = false;
    let mut italic = false;
    let mut code_end = 0usize;
    let mut code = false;
    let mut links: Vec<(usize, usize, usize)> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        if code {
            if i == code_end {
                code = false;
                i += 1;
                continue;
            }
        } else {
            if b == b'\\' && i + 1 < s.len() && s[i + 1] == b'|' {
                i += 1;
            } else if b == b'`' {
                if let Some(e) = find(s, i + 1, b"`") {
                    code = true;
                    code_end = e;
                    i += 1;
                    continue;
                }
            } else if b == b'*' && i + 1 < s.len() && s[i + 1] == b'*' {
                if bold {
                    bold = false;
                    i += 2;
                    continue;
                }
                if i + 2 < s.len() && !space(s[i + 2]) && find(s, i + 2, b"**").is_some() {
                    bold = true;
                    i += 2;
                    continue;
                }
            } else if b == b'*' {
                let before = if i > 0 { !space(s[i - 1]) } else { false };
                let after = i + 1 < s.len() && !space(s[i + 1]);
                if italic && before {
                    italic = false;
                    i += 1;
                    continue;
                }
                if !italic && after && find(s, i + 1, b"*").is_some() {
                    italic = true;
                    i += 1;
                    continue;
                }
            } else if b == b'[' {
                if let Some(e) = closing(s, i) {
                    if e + 2 < s.len() && s[e + 1] == b'[' {
                        let (n, j) = digits(s, e + 2);
                        if j > e + 2 && j < s.len() && s[j] == b']' && n > 0 {
                            links.push((e, j, n));
                            i += 1;
                            continue;
                        }
                    }
                }
            } else if b == b']' {
                let n = links.len();
                if n > 0 && links[n - 1].0 == i {
                    i = links[n - 1].1 + 1;
                    links.pop();
                    continue;
                }
            }
        }
        let (cp, len) = crate::html::utf8(s, i, s.len());
        let style = if code {
            MONO
        } else if bold {
            BOLD
        } else if italic {
            ITALIC
        } else {
            base
        };
        let link = if links.is_empty() { 0 } else { links[links.len() - 1].2 };
        let c = if link != 0 { LINK } else if b == b'|' && !code { MUTED } else { color };
        out.push(Ch { cp, style, color: c, link });
        i += if len == 0 { 1 } else { len };
    }
}

pub(crate) fn plain(s: &[u8], style: u8, color: [u8; 3], out: &mut Vec<Ch>) {
    let mut i = 0;
    while i < s.len() {
        let (cp, len) = crate::html::utf8(s, i, s.len());
        out.push(Ch { cp, style, color, link: 0 });
        i += if len == 0 { 1 } else { len };
    }
}

pub(crate) fn starts(s: &[u8], p: &[u8]) -> bool {
    s.len() >= p.len() && &s[..p.len()] == p
}

/// A `[n]: URL` line: the number and where the address starts.
pub(crate) fn reference(s: &[u8]) -> Option<(usize, usize)> {
    if s.is_empty() || s[0] != b'[' {
        return None;
    }
    let (n, j) = digits(s, 1);
    if j > 1 && j + 2 < s.len() && s[j] == b']' && s[j + 1] == b':' && s[j + 2] == b' ' && n > 0 {
        Some((n, j + 3))
    } else {
        None
    }
}
