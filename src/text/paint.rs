// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! Painting a laid-out page into a frame of pixels, and the picture that `--snapshot` takes.
use super::*;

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
pub(crate) fn draw(frame: &mut [u8], width: usize, y0: usize, y1: usize, g: &Glyph, pen_x: i32, baseline: i32, color: [u8; 3]) {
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

impl Page {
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
}
