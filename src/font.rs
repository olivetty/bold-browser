// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! TrueType fonts with 'glyf' outlines, read from the system's font files, and their letters drawn with smooth
//! edges. A font file is data from outside: every read here is checked, so a broken file gives wrong shapes, never
//! a read outside the file.
//!
//! Sources, read before writing this (docs/WINDOW.md lists what each one settled):
//! - The OpenType specification 1.9.1, tables head, hhea, hmtx, maxp, loca, cmap and glyf:
//!   https://learn.microsoft.com/en-us/typography/opentype/spec/
//! - Apple's TrueType Reference Manual, chapter 1: quadratic curves, implied on-curve points, the non-zero rule.
//! - ttf-parser (src/tables/glyf.rs), for how a careful parser treats implied points, composites and broken fonts.
//! - font-rs by Raph Levien (src/raster.rs, src/accumulate.rs, Apache-2.0): the drawing is its accumulation
//!   rasterizer, ported line by line. Each edge adds the area it covers to a buffer, and a running sum gives each
//!   pixel's coverage.

fn byte(d: &[u8], p: usize) -> u32 {
    if p < d.len() { d[p] as u32 } else { 0 }
}

fn u16_at(d: &[u8], p: usize) -> u32 {
    (byte(d, p) << 8) | byte(d, p + 1)
}

fn i16_at(d: &[u8], p: usize) -> i32 {
    let v = u16_at(d, p) as i32;
    if v >= 32768 { v - 65536 } else { v }
}

fn u32_at(d: &[u8], p: usize) -> u32 {
    (u16_at(d, p) << 16) | u16_at(d, p + 2)
}

/// A 2.14 fixed-point number, as composite glyphs give their scales.
fn f2dot14(d: &[u8], p: usize) -> f32 {
    (i16_at(d, p) as f32) / 16384.0
}

#[derive(Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
    on: bool,
}

/// x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy)]
struct Transform {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Transform {
    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    /// This transform after `inner`.
    fn then(&self, inner: &Transform) -> Transform {
        Transform {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }
}

pub struct Font {
    data: Vec<u8>,
    units_per_em: f32,
    pub ascender: f32,
    pub descender: f32,
    pub line_gap: f32,
    glyph_count: u32,
    metrics_count: u32,
    long_offsets: bool,
    loca: usize,
    glyf: usize,
    glyf_end: usize,
    hmtx: usize,
    cmap: usize,
    cmap_format: u32,
}

/// A letter drawn at one size: how much of each pixel it covers, from 0 to 255.
pub struct Glyph {
    pub width: usize,
    pub height: usize,
    /// Where the bitmap's top left corner is, from the pen's position on the baseline.
    pub left: i32,
    pub top: i32,
    pub coverage: Vec<u8>,
}

impl Font {
    pub fn load(path: &str) -> Result<Font, String> {
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(e) => return Err(format!("cannot read the font {}: {}", path, e)),
        };
        Font::parse(data, path)
    }

    fn parse(data: Vec<u8>, name: &str) -> Result<Font, String> {
        let version = u32_at(&data, 0);
        if version != 0x00010000 && version != 0x74727565 {
            return Err(format!("{} is not a TrueType font", name));
        }
        let tables = u16_at(&data, 4) as usize;
        let mut head = 0;
        let mut hhea = 0;
        let mut hmtx = 0;
        let mut maxp = 0;
        let mut cmap = 0;
        let mut loca = 0;
        let mut glyf = 0;
        let mut glyf_end = 0;
        let mut i = 0;
        while i < tables {
            let r = 12 + 16 * i;
            let tag = [byte(&data, r) as u8, byte(&data, r + 1) as u8, byte(&data, r + 2) as u8, byte(&data, r + 3) as u8];
            let offset = u32_at(&data, r + 8) as usize;
            let length = u32_at(&data, r + 12) as usize;
            if &tag == b"head" {
                head = offset;
            } else if &tag == b"hhea" {
                hhea = offset;
            } else if &tag == b"hmtx" {
                hmtx = offset;
            } else if &tag == b"maxp" {
                maxp = offset;
            } else if &tag == b"cmap" {
                cmap = offset;
            } else if &tag == b"loca" {
                loca = offset;
            } else if &tag == b"glyf" {
                glyf = offset;
                glyf_end = offset + length;
            }
            i += 1;
        }
        if head == 0 || hhea == 0 || hmtx == 0 || maxp == 0 || cmap == 0 || loca == 0 || glyf == 0 {
            return Err(format!("{} has no TrueType outlines (it may be CFF)", name));
        }
        let units = u16_at(&data, head + 18);
        if units == 0 {
            return Err(format!("{} gives 0 units to the em", name));
        }

        // The best Unicode table: full Unicode (format 12) before the basic plane (format 4).
        let mut best = 0;
        let mut best_score = 0;
        let subtables = u16_at(&data, cmap + 2) as usize;
        let mut k = 0;
        while k < subtables {
            let r = cmap + 4 + 8 * k;
            let platform = u16_at(&data, r);
            let encoding = u16_at(&data, r + 2);
            let at = cmap + u32_at(&data, r + 4) as usize;
            let format = u16_at(&data, at);
            let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
            let score = if !unicode { 0 } else if format == 12 { 2 } else if format == 4 { 1 } else { 0 };
            if score > best_score {
                best_score = score;
                best = at;
            }
            k += 1;
        }
        if best_score == 0 {
            return Err(format!("{} has no Unicode character map", name));
        }
        let cmap_format = u16_at(&data, best);
        let long_offsets = i16_at(&data, head + 50) != 0;
        Ok(Font {
            units_per_em: units as f32,
            ascender: i16_at(&data, hhea + 4) as f32,
            descender: i16_at(&data, hhea + 6) as f32,
            line_gap: i16_at(&data, hhea + 8) as f32,
            glyph_count: u16_at(&data, maxp + 4),
            metrics_count: u16_at(&data, hhea + 34),
            long_offsets,
            loca,
            glyf,
            glyf_end,
            hmtx,
            cmap: best,
            cmap_format,
            data,
        })
    }

    /// The glyph for a character, or 0 (the font's "missing" glyph).
    pub fn glyph_index(&self, c: u32) -> u32 {
        let d = &self.data;
        let t = self.cmap;
        if self.cmap_format == 12 {
            let groups = u32_at(d, t + 12) as usize;
            let mut low = 0;
            let mut high = groups;
            while low < high {
                let mid = low + (high - low) / 2;
                let g = t + 16 + 12 * mid;
                let start = u32_at(d, g);
                let end = u32_at(d, g + 4);
                if c < start {
                    high = mid;
                } else if c > end {
                    low = mid + 1;
                } else {
                    let gid = u32_at(d, g + 8) + (c - start);
                    return if gid < self.glyph_count { gid } else { 0 };
                }
            }
            return 0;
        }
        if c > 0xffff {
            return 0;
        }
        let segments = (u16_at(d, t + 6) / 2) as usize;
        let ends = t + 14;
        let starts = ends + 2 * segments + 2;
        let deltas = starts + 2 * segments;
        let ranges = deltas + 2 * segments;
        let mut low = 0;
        let mut high = segments;
        while low < high {
            let mid = low + (high - low) / 2;
            if u16_at(d, ends + 2 * mid) < c {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        if low >= segments {
            return 0;
        }
        let start = u16_at(d, starts + 2 * low);
        if c < start {
            return 0;
        }
        let delta = u16_at(d, deltas + 2 * low);
        let range = u16_at(d, ranges + 2 * low) as usize;
        let gid = if range == 0 {
            (c + delta) & 0xffff
        } else {
            let at = ranges + 2 * low + range + 2 * ((c - start) as usize);
            let g = u16_at(d, at);
            if g == 0 { 0 } else { (g + delta) & 0xffff }
        };
        if gid < self.glyph_count { gid } else { 0 }
    }

    /// How far the pen moves after a glyph, in pixels at `size` pixels to the em.
    pub fn advance(&self, gid: u32, size: f32) -> f32 {
        let n = if self.metrics_count == 0 { 1 } else { self.metrics_count };
        let i = if gid < n { gid } else { n - 1 };
        (u16_at(&self.data, self.hmtx + 4 * (i as usize)) as f32) * size / self.units_per_em
    }

    pub fn ascent(&self, size: f32) -> f32 {
        self.ascender * size / self.units_per_em
    }

    pub fn descent(&self, size: f32) -> f32 {
        -self.descender * size / self.units_per_em
    }

    /// The distance from one baseline to the next: hhea's ascender, descender and line gap (a negative gap counts
    /// as 0, as some platforms do).
    pub fn line_height(&self, size: f32) -> f32 {
        let gap = if self.line_gap > 0.0 { self.line_gap } else { 0.0 };
        (self.ascender - self.descender + gap) * size / self.units_per_em
    }

    fn glyph_range(&self, gid: u32) -> (usize, usize) {
        if gid >= self.glyph_count {
            return (0, 0);
        }
        let g = gid as usize;
        let (a, b) = if self.long_offsets {
            (u32_at(&self.data, self.loca + 4 * g) as usize, u32_at(&self.data, self.loca + 4 * g + 4) as usize)
        } else {
            (2 * u16_at(&self.data, self.loca + 2 * g) as usize, 2 * u16_at(&self.data, self.loca + 2 * g + 2) as usize)
        };
        let start = self.glyf + a;
        let end = self.glyf + b;
        if b <= a || end > self.glyf_end {
            (0, 0)
        } else {
            (start, end)
        }
    }

    /// The glyph's contours, through `to`. A composite glyph may name others, so a broken or hostile font could
    /// nest them deeply or name them many times: as ttf-parser does, the nesting stops at 32 levels and the whole
    /// glyph at 100,000 visits. Since this one keeps the points, it also stops at 2^20 of them.
    fn outline(&self, gid: u32, to: &Transform, depth: u32, budget: &mut u32, contours: &mut Vec<Vec<Point>>) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let (start, end) = self.glyph_range(gid);
        if end <= start {
            return;
        }
        let d = &self.data;
        let count = i16_at(d, start);
        if count >= 0 {
            let n = count as usize;
            let mut ends = Vec::with_capacity(n);
            let mut i = 0;
            while i < n {
                ends.push(u16_at(d, start + 10 + 2 * i) as usize);
                i += 1;
            }
            let points = if n == 0 { 0 } else { ends[n - 1] + 1 };
            let mut held = 0;
            let mut h = 0;
            while h < contours.len() {
                held += contours[h].len();
                h += 1;
            }
            if held + points > (1 << 20) {
                *budget = 0;
                return;
            }
            let mut p = start + 10 + 2 * n;
            let instructions = u16_at(d, p) as usize;
            p += 2 + instructions;
            let mut flags: Vec<u8> = Vec::with_capacity(points);
            while flags.len() < points && p < end {
                let f = byte(d, p) as u8;
                p += 1;
                flags.push(f);
                if f & 8 != 0 {
                    let mut repeat = byte(d, p);
                    p += 1;
                    while repeat > 0 && flags.len() < points {
                        flags.push(f);
                        repeat -= 1;
                    }
                }
            }
            if flags.len() < points {
                return;
            }
            let mut xs = Vec::with_capacity(points);
            let mut x: i32 = 0;
            i = 0;
            while i < points {
                let f = flags[i];
                if f & 2 != 0 {
                    let dx = byte(d, p) as i32;
                    p += 1;
                    x += if f & 16 != 0 { dx } else { -dx };
                } else if f & 16 == 0 {
                    x += i16_at(d, p);
                    p += 2;
                }
                xs.push(x);
                i += 1;
            }
            let mut y: i32 = 0;
            let mut first = 0;
            let mut c = 0;
            while c < n {
                let last = ends[c];
                if last < first || last >= points {
                    return;
                }
                let mut contour = Vec::with_capacity(last + 1 - first);
                let mut j = first;
                while j <= last {
                    let f = flags[j];
                    if f & 4 != 0 {
                        let dy = byte(d, p) as i32;
                        p += 1;
                        y += if f & 32 != 0 { dy } else { -dy };
                    } else if f & 32 == 0 {
                        y += i16_at(d, p);
                        p += 2;
                    }
                    let (tx, ty) = to.apply(xs[j] as f32, y as f32);
                    contour.push(Point { x: tx, y: ty, on: f & 1 != 0 });
                    j += 1;
                }
                contours.push(contour);
                first = last + 1;
                c += 1;
            }
            return;
        }
        // A composite glyph: other glyphs, each moved and perhaps scaled.
        if depth >= 32 {
            return;
        }
        let mut p = start + 10;
        loop {
            if p + 4 > end {
                return;
            }
            let flags = u16_at(d, p);
            let component = u16_at(d, p + 2);
            p += 4;
            let (dx, dy) = if flags & 1 != 0 {
                let v = (i16_at(d, p), i16_at(d, p + 2));
                p += 4;
                v
            } else {
                let a = byte(d, p) as i32;
                let b = byte(d, p + 1) as i32;
                p += 2;
                (if a >= 128 { a - 256 } else { a }, if b >= 128 { b - 256 } else { b })
            };
            // Without ARGS_ARE_XY_VALUES the arguments name points to match, which ttf-parser does not do either.
            let (ox, oy) = if flags & 2 != 0 { (dx as f32, dy as f32) } else { (0.0, 0.0) };
            let mut inner = Transform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: ox, f: oy };
            if flags & 8 != 0 {
                inner.a = f2dot14(d, p);
                inner.d = inner.a;
                p += 2;
            } else if flags & 0x40 != 0 {
                inner.a = f2dot14(d, p);
                inner.d = f2dot14(d, p + 2);
                p += 4;
            } else if flags & 0x80 != 0 {
                inner.a = f2dot14(d, p);
                inner.b = f2dot14(d, p + 2);
                inner.c = f2dot14(d, p + 4);
                inner.d = f2dot14(d, p + 6);
                p += 8;
            }
            // The offset is in the parent's units unless SCALED_COMPONENT_OFFSET says it is in the component's: the
            // spec recommends the first as the default, as Microsoft and Apple do.
            if flags & 0x0800 != 0 && flags & 0x1000 == 0 {
                inner.e = inner.a * ox + inner.c * oy;
                inner.f = inner.b * ox + inner.d * oy;
            }
            let whole = to.then(&inner);
            self.outline(component, &whole, depth + 1, budget, contours);
            if flags & 0x20 == 0 {
                return;
            }
        }
    }

    /// Draws a glyph at `size` pixels to the em, with the pen `shift` pixels (0 to 1) right of a pixel's edge.
    pub fn rasterize(&self, gid: u32, size: f32, shift: f32) -> Glyph {
        let scale = size / self.units_per_em;
        let to = Transform { a: scale, b: 0.0, c: 0.0, d: -scale, e: shift, f: 0.0 };
        let mut contours = Vec::new();
        let mut budget: u32 = 100_000;
        self.outline(gid, &to, 0, &mut budget, &mut contours);
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        let mut any = false;
        let mut c = 0;
        while c < contours.len() {
            let mut i = 0;
            while i < contours[c].len() {
                let p = contours[c][i];
                if p.x < min_x {
                    min_x = p.x;
                }
                if p.x > max_x {
                    max_x = p.x;
                }
                if p.y < min_y {
                    min_y = p.y;
                }
                if p.y > max_y {
                    max_y = p.y;
                }
                any = true;
                i += 1;
            }
            c += 1;
        }
        // A glyph larger than this is a broken font, not a letter.
        if !any || max_x - min_x > 4096.0 || max_y - min_y > 4096.0 {
            return Glyph { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new() };
        }
        let left = min_x.floor() as i32 - 1;
        let top = min_y.floor() as i32 - 1;
        let width = (max_x.ceil() as i32 - left + 2) as usize;
        let height = (max_y.ceil() as i32 - top + 2) as usize;
        let mut canvas = Accumulator { width, height, cells: vec![0.0f32; width * height + width + 4] };
        let ox = -(left as f32);
        let oy = -(top as f32);
        c = 0;
        while c < contours.len() {
            draw_contour(&mut canvas, &contours[c], ox, oy);
            c += 1;
        }
        // font-rs's accumulate, which truncates; this one rounds to the nearest of the 256 levels.
        let mut coverage = vec![0u8; width * height];
        let mut sum = 0.0f32;
        let mut i = 0;
        while i < width * height {
            sum += canvas.cells[i];
            let a = if sum < 0.0 { -sum } else { sum };
            let v = if a > 1.0 { 1.0 } else { a };
            coverage[i] = (v * 255.0 + 0.5) as u8;
            i += 1;
        }
        Glyph { width, height, left, top, coverage }
    }
}

struct Accumulator {
    width: usize,
    height: usize,
    cells: Vec<f32>,
}

impl Accumulator {
    fn add(&mut self, row: usize, x: i32, v: f32) {
        let column = if x < 0 { 0 } else if x as usize >= self.width { self.width - 1 } else { x as usize };
        let i = row * self.width + column;
        if i < self.cells.len() {
            self.cells[i] += v;
        }
    }

    /// font-rs's draw_line.
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let flat = if y0 > y1 { y0 - y1 } else { y1 - y0 };
        if flat <= f32::EPSILON {
            return;
        }
        let (direction, ax, ay, bx, by) = if y0 < y1 { (1.0f32, x0, y0, x1, y1) } else { (-1.0f32, x1, y1, x0, y0) };
        let slope = (bx - ax) / (by - ay);
        let mut x = ax;
        let first = if ay < 0.0 { 0 } else { ay as usize };
        if ay < 0.0 {
            x -= ay * slope;
        }
        let last = {
            let e = by.ceil();
            if e < 0.0 { 0 } else if e as usize > self.height { self.height } else { e as usize }
        };
        let mut row = first;
        while row < last {
            let top = row as f32;
            let lower = if top + 1.0 < by { top + 1.0 } else { by };
            let upper = if top > ay { top } else { ay };
            let dy = lower - upper;
            let next = x + slope * dy;
            let d = dy * direction;
            let (l, r) = if x < next { (x, next) } else { (next, x) };
            let lf = l.floor();
            let li = lf as i32;
            let rc = r.ceil();
            let ri = rc as i32;
            if ri <= li + 1 {
                let middle = 0.5 * (x + next) - lf;
                self.add(row, li, d - d * middle);
                self.add(row, li + 1, d * middle);
            } else {
                let s = 1.0 / (r - l);
                let lfrac = l - lf;
                let a0 = 0.5 * s * (1.0 - lfrac) * (1.0 - lfrac);
                let rfrac = r - rc + 1.0;
                let am = 0.5 * s * rfrac * rfrac;
                self.add(row, li, d * a0);
                if ri == li + 2 {
                    self.add(row, li + 1, d * (1.0 - a0 - am));
                } else {
                    let a1 = s * (1.5 - lfrac);
                    self.add(row, li + 1, d * (a1 - a0));
                    let mut xi = li + 2;
                    while xi < ri - 1 {
                        self.add(row, xi, d * s);
                        xi += 1;
                    }
                    let a2 = a1 + ((ri - li - 3) as f32) * s;
                    self.add(row, ri - 1, d * (1.0 - a2 - am));
                }
                self.add(row, ri, d * am);
            }
            x = next;
            row += 1;
        }
    }

    /// font-rs's draw_quad: a curve that bends less than about half a pixel is one line, and the others are cut
    /// into 1 + (3 d)^(1/4) lines, where d is the square of how far the curve bends. The cap of 64 is ours: no
    /// letter at a readable size comes near it.
    fn quad(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        let ddx = x0 - 2.0 * x1 + x2;
        let ddy = y0 - 2.0 * y1 + y2;
        let bend = ddx * ddx + ddy * ddy;
        if bend < 0.333 {
            self.line(x0, y0, x2, y2);
            return;
        }
        let mut n = 1 + (3.0 * bend).sqrt().sqrt() as usize;
        if n > 64 {
            n = 64;
        }
        let mut px = x0;
        let mut py = y0;
        let mut i = 1;
        while i <= n {
            let t = (i as f32) / (n as f32);
            let u = 1.0 - t;
            let qx = u * u * x0 + 2.0 * t * u * x1 + t * t * x2;
            let qy = u * u * y0 + 2.0 * t * u * y1 + t * t * y2;
            self.line(px, py, qx, qy);
            px = qx;
            py = qy;
            i += 1;
        }
    }
}

/// One closed contour: on-curve points joined by lines, and off-curve points as the controls of quadratic curves,
/// with the on-curve point that TrueType leaves out between two off-curve points put back.
fn draw_contour(a: &mut Accumulator, points: &[Point], ox: f32, oy: f32) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let mut seq: Vec<Point> = Vec::with_capacity(2 * n);
    let mut i = 0;
    while i < n {
        let p = points[i];
        let q = points[(i + 1) % n];
        seq.push(Point { x: p.x + ox, y: p.y + oy, on: p.on });
        if !p.on && !q.on {
            seq.push(Point { x: (p.x + q.x) / 2.0 + ox, y: (p.y + q.y) / 2.0 + oy, on: true });
        }
        i += 1;
    }
    let len = seq.len();
    let mut k = 0;
    while k < len && !seq[k].on {
        k += 1;
    }
    if k == len {
        return;
    }
    let mut cur = seq[k];
    let mut j = 1;
    while j <= len {
        let p = seq[(k + j) % len];
        if p.on {
            a.line(cur.x, cur.y, p.x, p.y);
            cur = p;
            j += 1;
        } else {
            let q = seq[(k + j + 1) % len];
            a.quad(cur.x, cur.y, p.x, p.y, q.x, q.y);
            cur = q;
            j += 2;
        }
    }
}
