// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! Laying a page out: lector's Markdown, line by line, into placed glyphs, rectangles and link boxes.
use super::*;

/// The state of laying out one page.
pub(crate) struct Writer<'a> {
    pub(crate) fonts: &'a [Font],
    pub(crate) em: f32,
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) y: f32,
    pub(crate) lines: Vec<Line>,
    pub(crate) rects: Vec<Rect>,
    pub(crate) links: Vec<LinkBox>,
}

impl<'a> Writer<'a> {
    /// The font and glyph that draw a character in a style, falling back to DejaVu Sans for what the font lacks.
    pub(crate) fn resolve(&self, cp: u32, style: u8) -> (u8, u32) {
        let gid = self.fonts[style as usize].glyph_index(cp);
        if gid != 0 || style == MONO {
            return (style, gid);
        }
        let other = self.fonts[FALLBACK as usize].glyph_index(cp);
        if other != 0 { (FALLBACK, other) } else { (style, 0) }
    }

    pub(crate) fn advance(&self, c: &Ch, size: f32) -> f32 {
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
    pub(crate) fn block(&mut self, chars: &[Ch], size: f32, spacing: f32, first: f32, rest: f32, code: bool, fill: Option<[u8; 3]>) {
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

    pub(crate) fn finish(&mut self, line: &mut Vec<Placed>, spans: &mut Vec<(f32, f32, usize)>, size: f32, height: f32, fill: Option<[u8; 3]>) {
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

    pub(crate) fn gap(&mut self, ems: f32) {
        self.y += ems * self.em;
    }

    pub(crate) fn rule(&mut self, color: [u8; 3], thickness: f32) {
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

impl Page {
    /// Lays the page out again for a window `width` pixels wide.
    pub fn layout(&mut self, width: usize) {
        let em = 16.0 * self.scale;
        let margin = 1.5 * em;
        // About 66 characters of body text: docs/WINDOW.md.
        let column = if self.raw { 1.0e9 } else { 34.0 * em };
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
            if self.raw {
                if title.is_empty() && starts(line, b"Title: ") {
                    title.extend_from_slice(&line[7..]);
                }
                plain(line, MONO, INK, &mut chars);
                w.block(&chars, 0.875 * em, 1.45, left, left, true, None);
                continue;
            }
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
}
