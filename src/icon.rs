// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! lector's icon, drawn here so that the window needs no picture file: a page with a heading and three lines of
//! text on a teal square. `data/lector.svg` is the same drawing, for the desktop's launcher (docs/WINDOW.md).
//!
//! The window gets it as `_NET_WM_ICON` (EWMH, "Application Window Properties"): for each size, its width and
//! height, then its pixels in rows from the top left, each a 32-bit 0xAARRGGBB that is not premultiplied.

/// The shapes, the last on top, in thousandths of the icon's side: left, top, right, bottom, corner radius. Whole
/// numbers, since the proved build evaluates no float constant.
const SHAPES: [[u16; 5]; 6] = [
    [60, 60, 940, 940, 200],
    [240, 180, 760, 820, 50],
    [320, 280, 600, 360, 40],
    [320, 440, 680, 485, 22],
    [320, 530, 680, 575, 22],
    [320, 620, 560, 665, 22],
];

/// Each shape's color: teal, the page, teal, and grey for the lines.
const COLORS: [[u8; 3]; 6] = [[31, 95, 107], [250, 248, 243], [31, 95, 107], [120, 124, 130], [120, 124, 130], [120, 124, 130]];

/// The sizes drawn; the window manager scales the nearest. All of them take 96 KB, under the 256 KB that a
/// request may hold without BIG-REQUESTS.
const SIZES: [usize; 6] = [16, 24, 32, 48, 64, 128];

/// Samples a side of each pixel, for smooth edges.
const SAMPLES: usize = 4;

/// Whether the point (x, y), in thousandths, is inside the rounded rectangle `s`.
fn inside(x: f32, y: f32, s: &[u16; 5]) -> bool {
    let (x0, y0, x1, y1, r) = (s[0] as f32, s[1] as f32, s[2] as f32, s[3] as f32, s[4] as f32);
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let dx = if x < x0 + r { x0 + r - x } else if x > x1 - r { x - (x1 - r) } else { 0.0 };
    let dy = if y < y0 + r { y0 + r - y } else if y > y1 - r { y - (y1 - r) } else { 0.0 };
    dx * dx + dy * dy <= r * r
}

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// One icon of `side` pixels, appended in the property's order.
fn draw(side: usize, out: &mut Vec<u8>) {
    put32(out, side as u32);
    put32(out, side as u32);
    let step = 1.0 / (SAMPLES as f32);
    for py in 0..side {
        for px in 0..side {
            let mut sum = [0u32; 3];
            let mut hits = 0u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = 1000.0 * (px as f32 + (sx as f32 + 0.5) * step) / side as f32;
                    let y = 1000.0 * (py as f32 + (sy as f32 + 0.5) * step) / side as f32;
                    let mut color: Option<[u8; 3]> = None;
                    let mut k = 0;
                    while k < SHAPES.len() {
                        if inside(x, y, &SHAPES[k]) {
                            color = Some(COLORS[k]);
                        }
                        k += 1;
                    }
                    if let Some(c) = color {
                        sum[0] += c[0] as u32;
                        sum[1] += c[1] as u32;
                        sum[2] += c[2] as u32;
                        hits += 1;
                    }
                }
            }
            let pixel = if hits == 0 {
                0
            } else {
                let alpha = (hits * 255 + (SAMPLES * SAMPLES) as u32 / 2) / (SAMPLES * SAMPLES) as u32;
                (alpha << 24) | ((sum[0] / hits) << 16) | ((sum[1] / hits) << 8) | (sum[2] / hits)
            };
            put32(out, pixel);
        }
    }
}

/// The bytes of `_NET_WM_ICON`, every size, for a property of format 32 and type CARDINAL.
pub fn property() -> Vec<u8> {
    let mut out = Vec::new();
    for side in SIZES.iter() {
        draw(*side, &mut out);
    }
    out
}
