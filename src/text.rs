// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! lector's Markdown laid out as lines of letters, and drawn into a frame of pixels. The sizes, the column's width,
//! where lines break and how letters are cached follow the sources in docs/WINDOW.md.

use crate::font::{Font, Glyph};
use std::collections::HashMap;

pub const REGULAR: u8 = 0;
pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const MONO: u8 = 3;
/// For characters the others lack: DejaVu Sans has more of Greek, Cyrillic and the symbols.
pub const FALLBACK: u8 = 4;

pub const PAPER: [u8; 3] = [250, 248, 243];
const INK: [u8; 3] = [32, 33, 36];
const MUTED: [u8; 3] = [112, 109, 104];
const LINK: [u8; 3] = [26, 88, 190];
const CODE_BACK: [u8; 3] = [238, 235, 227];
const RULE: [u8; 3] = [214, 209, 200];

fn candidates(style: u8) -> [&'static str; 3] {
    match style {
        0 => [
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ],
        1 => [
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ],
        2 => [
            "/usr/share/fonts/truetype/noto/NotoSans-Italic.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
        ],
        3 => [
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        ],
        _ => [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ],
    }
}

/// The five fonts, each the first of its candidates that this computer has.
pub fn load_fonts() -> Result<Vec<Font>, String> {
    let mut fonts = Vec::new();
    let mut style = 0;
    while style <= FALLBACK {
        let paths = candidates(style);
        let mut found = None;
        let mut last = String::new();
        let mut k = 0;
        while k < paths.len() && found.is_none() {
            match Font::load(paths[k]) {
                Ok(f) => found = Some(f),
                Err(e) => last = e,
            }
            k += 1;
        }
        match found {
            Some(f) => fonts.push(f),
            None => return Err(format!("no usable font for style {}: {}", style, last)),
        }
        style += 1;
    }
    Ok(fonts)
}

/// One letter in its place on the page.
#[derive(Clone, Copy)]
struct Placed {
    font: u8,
    gid: u32,
    x: f32,
    size: f32,
    color: [u8; 3],
}

struct Line {
    top: i32,
    bottom: i32,
    baseline: i32,
    glyphs: Vec<Placed>,
}

#[derive(Clone, Copy)]
struct Rect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: [u8; 3],
}

#[derive(Clone, Copy)]
struct LinkBox {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    number: usize,
}

/// A character with its look: the font style, the color and the link (0 for none) it belongs to.
#[derive(Clone, Copy)]
struct Ch {
    cp: u32,
    style: u8,
    color: [u8; 3],
    link: usize,
}

pub struct Page {
    fonts: Vec<Font>,
    source: Vec<u8>,
    pub scale: f32,
    pub width: usize,
    pub height: i32,
    pub title: Vec<u8>,
    /// The address of each numbered link, from the `[n]: URL` lines at the page's end.
    pub urls: Vec<Vec<u8>>,
    lines: Vec<Line>,
    rects: Vec<Rect>,
    links: Vec<LinkBox>,
    cache: HashMap<u64, Glyph>,
    pub glyphs_drawn: usize,
}

/// The state of laying out one page.
struct Writer<'a> {
    fonts: &'a [Font],
    em: f32,
    left: f32,
    right: f32,
    y: f32,
    lines: Vec<Line>,
    rects: Vec<Rect>,
    links: Vec<LinkBox>,
}

impl<'a> Writer<'a> {
    /// The font and glyph that draw a character in a style, falling back to DejaVu Sans for what the font lacks.
    fn resolve(&self, cp: u32, style: u8) -> (u8, u32) {
        let gid = self.fonts[style as usize].glyph_index(cp);
        if gid != 0 || style == MONO {
            return (style, gid);
        }
        let other = self.fonts[FALLBACK as usize].glyph_index(cp);
        if other != 0 { (FALLBACK, other) } else { (style, 0) }
    }

    fn advance(&self, c: &Ch, size: f32) -> f32 {
        if c.cp == 9 {
            let (f, g) = self.resolve(32, c.style);
            return 4.0 * self.fonts[f as usize].advance(g, size);
        }
        let (f, g) = self.resolve(c.cp, c.style);
        self.fonts[f as usize].advance(g, size)
    }

    /// Lays out a block of text, wrapping it at the column's right edge: the first line starts at `first`, the
    /// others at `rest`. Code keeps its spaces and breaks anywhere; prose breaks after spaces, and inside a word
    /// only when the word alone is wider than the column.
    fn block(&mut self, chars: &[Ch], size: f32, spacing: f32, first: f32, rest: f32, code: bool, fill: Option<[u8; 3]>) {
        let height = size * spacing;
        let mut line: Vec<Placed> = Vec::new();
        let mut spans: Vec<(f32, f32, usize)> = Vec::new();
        let mut start = first;
        let mut x = first;
        let mut i = 0;
        if chars.is_empty() {
            self.finish(&mut line, &mut spans, size, height, fill);
            return;
        }
        while i < chars.len() {
            if chars[i].cp == 32 && !code {
                if x > start {
                    x += self.advance(&chars[i], size);
                }
                i += 1;
                continue;
            }
            // A word, or for code a single character.
            let mut j = i + 1;
            if !code {
                while j < chars.len() && chars[j].cp != 32 {
                    j += 1;
                }
            }
            let mut w = 0.0;
            let mut k = i;
            while k < j {
                w += self.advance(&chars[k], size);
                k += 1;
            }
            if x + w > self.right && x > start {
                self.finish(&mut line, &mut spans, size, height, fill);
                start = rest;
                x = rest;
                if code && chars[i].cp == 32 {
                    x += self.advance(&chars[i], size);
                    i += 1;
                    continue;
                }
            }
            k = i;
            while k < j {
                let c = chars[k];
                let a = self.advance(&c, size);
                if x + a > self.right && x > start {
                    self.finish(&mut line, &mut spans, size, height, fill);
                    start = rest;
                    x = rest;
                }
                if c.cp != 32 && c.cp != 9 {
                    let (f, g) = self.resolve(c.cp, c.style);
                    line.push(Placed { font: f, gid: g, x, size, color: c.color });
                }
                if c.link != 0 {
                    let n = spans.len();
                    if n > 0 && spans[n - 1].2 == c.link && spans[n - 1].1 + 0.5 >= x {
                        spans[n - 1].1 = x + a;
                    } else {
                        spans.push((x, x + a, c.link));
                    }
                }
                x += a;
                k += 1;
            }
            i = j;
        }
        self.finish(&mut line, &mut spans, size, height, fill);
    }

    fn finish(&mut self, line: &mut Vec<Placed>, spans: &mut Vec<(f32, f32, usize)>, size: f32, height: f32, fill: Option<[u8; 3]>) {
        let font = &self.fonts[REGULAR as usize];
        let ascent = font.ascent(size);
        let descent = font.descent(size);
        let top = self.y.round() as i32;
        let bottom = (self.y + height).round() as i32;
        let baseline = (self.y + (height - ascent - descent) / 2.0 + ascent).round() as i32;
        if let Some(color) = fill {
            let pad = 0.5 * self.em;
            self.rects.push(Rect { x0: (self.left - pad) as i32, y0: top, x1: (self.right + pad) as i32, y1: bottom, color });
        }
        let mut k = 0;
        while k < spans.len() {
            let (x0, x1, number) = spans[k];
            self.links.push(LinkBox { x0: x0 as i32, y0: top, x1: x1.ceil() as i32, y1: bottom, number });
            k += 1;
        }
        let mut glyphs = Vec::new();
        std::mem::swap(&mut glyphs, line);
        self.lines.push(Line { top, bottom, baseline, glyphs });
        spans.clear();
        self.y += height;
    }

    fn gap(&mut self, ems: f32) {
        self.y += ems * self.em;
    }

    fn rule(&mut self, color: [u8; 3], thickness: f32) {
        let mid = self.y + 0.6 * self.em;
        self.rects.push(Rect {
            x0: self.left as i32,
            y0: mid as i32,
            x1: self.right as i32,
            y1: (mid + thickness).ceil() as i32,
            color,
        });
        self.y += 1.2 * self.em;
    }
}

fn digits(s: &[u8], i: usize) -> (usize, usize) {
    let mut n = 0usize;
    let mut j = i;
    while j < s.len() && s[j] >= b'0' && s[j] <= b'9' && j < i + 6 {
        n = n * 10 + (s[j] - b'0') as usize;
        j += 1;
    }
    (n, j)
}

/// Where the `]` that closes the `[` at `i` is, counting nested brackets.
fn closing(s: &[u8], i: usize) -> Option<usize> {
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

fn find(s: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    let mut j = from;
    while j + what.len() <= s.len() {
        if &s[j..j + what.len()] == what {
            return Some(j);
        }
        j += 1;
    }
    None
}

fn space(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// The characters of one line of lector's Markdown, with `**bold**`, `*italic*`, `` `code` `` and `[text][n]`
/// links read as looks rather than shown. lector escapes only `|` in table cells, so a `*` is markup only where
/// it touches a word on the inside, as CommonMark's flanking rule says.
fn inline(s: &[u8], base: u8, color: [u8; 3], out: &mut Vec<Ch>) {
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

fn plain(s: &[u8], style: u8, color: [u8; 3], out: &mut Vec<Ch>) {
    let mut i = 0;
    while i < s.len() {
        let (cp, len) = crate::html::utf8(s, i, s.len());
        out.push(Ch { cp, style, color, link: 0 });
        i += if len == 0 { 1 } else { len };
    }
}

fn starts(s: &[u8], p: &[u8]) -> bool {
    s.len() >= p.len() && &s[..p.len()] == p
}

/// A `[n]: URL` line: the number and where the address starts.
fn reference(s: &[u8]) -> Option<(usize, usize)> {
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

impl Page {
    pub fn new(fonts: Vec<Font>, source: Vec<u8>, width: usize, scale: f32) -> Page {
        let mut page = Page {
            fonts,
            source,
            scale,
            width: 0,
            height: 0,
            title: Vec::new(),
            urls: Vec::new(),
            lines: Vec::new(),
            rects: Vec::new(),
            links: Vec::new(),
            cache: HashMap::new(),
            glyphs_drawn: 0,
        };
        page.layout(width);
        page
    }

    /// Shows another page, keeping the fonts and the letters already drawn.
    pub fn set_source(&mut self, source: Vec<u8>, width: usize) {
        self.source = source;
        self.layout(width);
    }

    pub fn source(&self) -> &[u8] {
        &self.source
    }

    /// The distance one notch of the wheel or one arrow key moves the page: three lines of body text.
    pub fn step(&self) -> i32 {
        (3.0 * 1.5 * 16.0 * self.scale) as i32
    }

    /// Lays the page out again for a window `width` pixels wide.
    pub fn layout(&mut self, width: usize) {
        let em = 16.0 * self.scale;
        let margin = 1.5 * em;
        // About 66 characters of body text: docs/WINDOW.md.
        let column = 34.0 * em;
        let room = width as f32 - 2.0 * margin;
        let used = if room < column { if room > 8.0 * em { room } else { 8.0 * em } } else { column };
        let left = if room > column { (width as f32 - used) / 2.0 } else { margin };
        let mut w = Writer { fonts: &self.fonts, em, left, right: left + used, y: em, lines: Vec::new(), rects: Vec::new(), links: Vec::new() };
        let mut title = Vec::new();
        let mut urls: Vec<Vec<u8>> = Vec::new();
        let s = &self.source;
        let mut in_code = false;
        let mut blank = true;
        let mut first_text = true;
        let mut chars: Vec<Ch> = Vec::new();
        let mut p = 0;
        while p < s.len() {
            let mut e = p;
            while e < s.len() && s[e] != b'\n' {
                e += 1;
            }
            let mut line = &s[p..e];
            if !line.is_empty() && line[line.len() - 1] == b'\r' {
                line = &line[..line.len() - 1];
            }
            p = e + 1;
            chars.clear();
            if starts(line, b"```") {
                if !in_code {
                    w.gap(0.3);
                }
                in_code = !in_code;
                if !in_code {
                    w.gap(0.6);
                }
                blank = false;
                continue;
            }
            if in_code {
                plain(line, MONO, INK, &mut chars);
                w.block(&chars, 0.875 * em, 1.45, left, left, true, Some(CODE_BACK));
                continue;
            }
            if line.is_empty() {
                if !blank {
                    w.gap(0.55);
                }
                blank = true;
                continue;
            }
            blank = false;
            if first_text && (starts(line, b"Title: ") || starts(line, b"URL: ")) {
                if starts(line, b"Title: ") {
                    title.extend_from_slice(&line[7..]);
                }
                plain(line, REGULAR, MUTED, &mut chars);
                w.block(&chars, 0.8 * em, 1.4, left, left, false, None);
                continue;
            }
            first_text = false;
            if let Some((n, at)) = reference(line) {
                while urls.len() < n {
                    urls.push(Vec::new());
                }
                urls[n - 1] = line[at..].to_vec();
                plain(line, REGULAR, MUTED, &mut chars);
                w.block(&chars, 0.75 * em, 1.35, left, left + 2.0 * em, true, None);
                continue;
            }
            let mut hashes = 0;
            while hashes < line.len() && line[hashes] == b'#' {
                hashes += 1;
            }
            if hashes >= 1 && hashes <= 6 && hashes < line.len() && line[hashes] == b' ' {
                let size = match hashes {
                    1 => 2.0,
                    2 => 1.6,
                    3 => 1.3,
                    4 => 1.15,
                    5 => 1.0,
                    _ => 0.9,
                } * em;
                w.gap(if hashes <= 2 { 0.7 } else { 0.4 });
                inline(&line[hashes + 1..], BOLD, INK, &mut chars);
                w.block(&chars, size, 1.25, left, left, false, None);
                w.gap(0.2);
                continue;
            }
            let mut only_rule = line.len() >= 3;
            let mut k = 0;
            while k < line.len() {
                if line[k] != b'-' && line[k] != b'*' && line[k] != b'_' {
                    only_rule = false;
                }
                k += 1;
            }
            if only_rule {
                w.rule(RULE, (0.12 * em).ceil());
                continue;
            }
            if line[0] == b'|' {
                let mut separator = true;
                k = 0;
                while k < line.len() {
                    let c = line[k];
                    if c != b'|' && c != b'-' && c != b':' && c != b' ' {
                        separator = false;
                    }
                    k += 1;
                }
                if separator {
                    w.rects.push(Rect { x0: left as i32, y0: w.y as i32, x1: (left + used) as i32, y1: (w.y + (0.08 * em).ceil()) as i32, color: RULE });
                    w.gap(0.2);
                    continue;
                }
                inline(line, REGULAR, INK, &mut chars);
                w.block(&chars, 0.9 * em, 1.45, left, left + em, false, None);
                continue;
            }
            if line[0] == b'>' {
                let mut body = &line[1..];
                if !body.is_empty() && body[0] == b' ' {
                    body = &body[1..];
                }
                let top = w.y as i32;
                inline(body, REGULAR, MUTED, &mut chars);
                w.block(&chars, em, 1.5, left + 1.2 * em, left + 1.2 * em, false, None);
                w.rects.push(Rect { x0: (left + 0.2 * em) as i32, y0: top, x1: (left + 0.2 * em + (0.2 * em).ceil()) as i32, y1: w.y as i32, color: RULE });
                continue;
            }
            // A list item: two spaces of indent per level, then "- " or "1. ".
            let mut indent = 0;
            while indent < line.len() && line[indent] == b' ' {
                indent += 1;
            }
            let rest = &line[indent..];
            let mut marker = 0;
            let mut bullet: Vec<u8> = Vec::new();
            if rest.len() > 2 && (rest[0] == b'-' || rest[0] == b'*' || rest[0] == b'+') && rest[1] == b' ' {
                marker = 2;
                bullet.extend_from_slice("•".as_bytes());
            } else {
                let (_, j) = digits(rest, 0);
                if j > 0 && j + 1 < rest.len() && (rest[j] == b'.' || rest[j] == b')') && rest[j + 1] == b' ' {
                    marker = j + 2;
                    bullet.extend_from_slice(&rest[..j + 1]);
                }
            }
            if marker > 0 {
                let x = left + (indent as f32 / 2.0) * 1.5 * em;
                plain(&bullet, REGULAR, MUTED, &mut chars);
                chars.push(Ch { cp: 32, style: REGULAR, color: INK, link: 0 });
                let mut hang = 0.0;
                let mut k2 = 0;
                while k2 < chars.len() {
                    hang += w.advance(&chars[k2], em);
                    k2 += 1;
                }
                let hang = if hang < 1.2 * em { 1.2 * em } else { hang };
                chars.clear();
                plain(&bullet, REGULAR, MUTED, &mut chars);
                let at = chars.len();
                inline(&rest[marker..], REGULAR, INK, &mut chars);
                // The bullet sits at x, the text at x + hang: a space wide enough to reach it.
                let mut pad = hang;
                k = 0;
                while k < at {
                    pad -= w.advance(&chars[k], em);
                    k += 1;
                }
                let lead = w.advance(&Ch { cp: 32, style: REGULAR, color: INK, link: 0 }, em);
                let mut spaces = (pad / lead).round() as usize;
                if spaces == 0 {
                    spaces = 1;
                }
                let mut with: Vec<Ch> = Vec::with_capacity(chars.len() + spaces);
                with.extend_from_slice(&chars[..at]);
                let mut q = 0;
                while q < spaces {
                    with.push(Ch { cp: 0xA0, style: REGULAR, color: INK, link: 0 });
                    q += 1;
                }
                with.extend_from_slice(&chars[at..]);
                w.block(&with, em, 1.5, x, x + hang, false, None);
                continue;
            }
            inline(line, REGULAR, INK, &mut chars);
            w.block(&chars, em, 1.5, left, left, false, None);
        }
        let height = (w.y + 2.0 * em) as i32;
        self.lines = w.lines;
        self.rects = w.rects;
        self.links = w.links;
        self.height = height;
        self.width = width;
        self.title = title;
        self.urls = urls;
    }

    /// The link under a point of the page, by its number.
    pub fn link_at(&self, x: i32, y: i32) -> usize {
        let mut k = 0;
        while k < self.links.len() {
            let l = self.links[k];
            if x >= l.x0 && x < l.x1 && y >= l.y0 && y < l.y1 {
                return l.number;
            }
            k += 1;
        }
        0
    }

    /// Draws rows `y0` to `y1` of a `width`-pixel-wide window whose top shows the page at `scroll`, into `frame`
    /// (4 bytes a pixel: blue, green, red, unused).
    pub fn paint(&mut self, frame: &mut [u8], width: usize, scroll: i32, y0: usize, y1: usize) {
        let mut r = y0;
        while r < y1 {
            let mut c = 0;
            let row = r * width * 4;
            while c < width {
                let o = row + c * 4;
                frame[o] = PAPER[2];
                frame[o + 1] = PAPER[1];
                frame[o + 2] = PAPER[0];
                frame[o + 3] = 0;
                c += 1;
            }
            r += 1;
        }
        let top = scroll + y0 as i32;
        let bottom = scroll + y1 as i32;
        let mut k = 0;
        while k < self.rects.len() {
            let t = self.rects[k];
            if t.y1 > top && t.y0 < bottom {
                let ya = if t.y0 > top { t.y0 } else { top };
                let yb = if t.y1 < bottom { t.y1 } else { bottom };
                let xa = if t.x0 > 0 { t.x0 as usize } else { 0 };
                let xb = if t.x1 < width as i32 { if t.x1 > 0 { t.x1 as usize } else { 0 } } else { width };
                let mut y = ya;
                while y < yb {
                    let row = ((y - scroll) as usize) * width * 4;
                    let mut x = xa;
                    while x < xb {
                        let o = row + x * 4;
                        frame[o] = t.color[2];
                        frame[o + 1] = t.color[1];
                        frame[o + 2] = t.color[0];
                        x += 1;
                    }
                    y += 1;
                }
            }
            k += 1;
        }
        // The first line that reaches into the rows: lines are in order and do not overlap.
        let mut low = 0;
        let mut high = self.lines.len();
        while low < high {
            let mid = low + (high - low) / 2;
            if self.lines[mid].bottom <= top {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        // A letter may reach a little above or below its line.
        let mut first = low;
        let mut back = 0;
        while first > 0 && back < 2 {
            first -= 1;
            back += 1;
        }
        let mut li = first;
        while li < self.lines.len() && self.lines[li].top < bottom + 64 {
            let baseline = self.lines[li].baseline;
            let mut g = 0;
            while g < self.lines[li].glyphs.len() {
                let p = self.lines[li].glyphs[g];
                let whole = p.x.floor();
                let quarter = ((p.x - whole) * 4.0) as u64 & 3;
                let size_key = (p.size * 4.0).round() as u64 & 0xffff;
                let key = ((p.gid as u64) << 32) | (size_key << 16) | ((p.font as u64) << 8) | quarter;
                if !self.cache.contains_key(&key) {
                    let made = self.fonts[p.font as usize].rasterize(p.gid, p.size, quarter as f32 / 4.0);
                    self.cache.insert(key, made);
                }
                if let Some(glyph) = self.cache.get(&key) {
                    draw(frame, width, y0, y1, glyph, whole as i32, baseline - scroll, p.color);
                    self.glyphs_drawn += 1;
                }
                g += 1;
            }
            li += 1;
        }
    }

    /// The middle of the first link that shows between `top` and `bottom` of the page, for the self-test.
    pub fn first_link_between(&self, top: i32, bottom: i32) -> Option<(i32, i32)> {
        let mut k = 0;
        while k < self.links.len() {
            let l = self.links[k];
            if l.y0 >= top && l.y1 <= bottom {
                return Some(((l.x0 + l.x1) / 2, (l.y0 + l.y1) / 2));
            }
            k += 1;
        }
        None
    }

    /// Draws one line of text in the monospaced font at `x`, `baseline` (window pixels), within rows `y0` to `y1`:
    /// for the bar of measurements. Gives where the text ends.
    pub fn label(&mut self, frame: &mut [u8], width: usize, y0: usize, y1: usize, x: f32, baseline: i32, text: &[u8], size: f32, color: [u8; 3]) -> f32 {
        let mut pen = x;
        let mut i = 0;
        while i < text.len() {
            let (cp, len) = crate::html::utf8(text, i, text.len());
            i += if len == 0 { 1 } else { len };
            let mut font = MONO;
            let mut gid = self.fonts[MONO as usize].glyph_index(cp);
            if gid == 0 {
                let other = self.fonts[FALLBACK as usize].glyph_index(cp);
                if other != 0 {
                    font = FALLBACK;
                    gid = other;
                }
            }
            let whole = pen.floor();
            let quarter = ((pen - whole) * 4.0) as u64 & 3;
            let size_key = (size * 4.0).round() as u64 & 0xffff;
            let key = ((gid as u64) << 32) | (size_key << 16) | ((font as u64) << 8) | quarter;
            if !self.cache.contains_key(&key) {
                let made = self.fonts[font as usize].rasterize(gid, size, quarter as f32 / 4.0);
                self.cache.insert(key, made);
            }
            if let Some(glyph) = self.cache.get(&key) {
                draw(frame, width, y0, y1, glyph, whole as i32, baseline, color);
            }
            pen += self.fonts[font as usize].advance(gid, size);
        }
        pen
    }

    pub fn cached_glyphs(&self) -> usize {
        self.cache.len()
    }
}

/// Fills rows `y0` to `y1` of the frame with one color.
pub fn fill(frame: &mut [u8], width: usize, y0: usize, y1: usize, color: [u8; 3]) {
    let mut o = y0 * width * 4;
    let end = y1 * width * 4;
    while o < end {
        frame[o] = color[2];
        frame[o + 1] = color[1];
        frame[o + 2] = color[0];
        frame[o + 3] = 0;
        o += 4;
    }
}

/// Blends a letter's coverage onto the frame in its color, within rows `y0` to `y1`. The blend is straight in sRGB
/// values, as Qt and Skia do on X11 (docs/WINDOW.md).
fn draw(frame: &mut [u8], width: usize, y0: usize, y1: usize, g: &Glyph, pen_x: i32, baseline: i32, color: [u8; 3]) {
    let gx = pen_x + g.left;
    let gy = baseline + g.top;
    let mut r = 0;
    while r < g.height {
        let y = gy + r as i32;
        if y >= y0 as i32 && y < y1 as i32 {
            let row = (y as usize) * width * 4;
            let mut c = 0;
            while c < g.width {
                let a = g.coverage[r * g.width + c] as u32;
                let x = gx + c as i32;
                if a != 0 && x >= 0 && (x as usize) < width {
                    let o = row + (x as usize) * 4;
                    if a == 255 {
                        frame[o] = color[2];
                        frame[o + 1] = color[1];
                        frame[o + 2] = color[0];
                    } else {
                        let na = 255 - a;
                        frame[o] = ((frame[o] as u32 * na + color[2] as u32 * a + 127) / 255) as u8;
                        frame[o + 1] = ((frame[o + 1] as u32 * na + color[1] as u32 * a + 127) / 255) as u8;
                        frame[o + 2] = ((frame[o + 2] as u32 * na + color[0] as u32 * a + 127) / 255) as u8;
                    }
                }
                c += 1;
            }
        }
        r += 1;
    }
}

/// The page's first `height` rows at `width` pixels, as a PPM picture: a way to look at the drawing without a
/// window, and to time it.
pub fn snapshot(page: &mut Page, width: usize, height: usize) -> Vec<u8> {
    let mut frame = vec![0u8; width * height * 4];
    page.paint(&mut frame, width, 0, 0, height);
    let mut out = format!("P6\n{} {}\n255\n", width, height).into_bytes();
    out.reserve(width * height * 3);
    let mut i = 0;
    while i < width * height {
        out.push(frame[i * 4 + 2]);
        out.push(frame[i * 4 + 1]);
        out.push(frame[i * 4]);
        i += 1;
    }
    out
}
