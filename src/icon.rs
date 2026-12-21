// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! lector's icon, as the window gives it to the window manager, so that the window needs no picture file: the pixels
//! are in `icon_data.rs`, made by `tools/icon.py` from the master picture `data/icon/lector.webp`; the same tool
//! writes `data/icon/lector-N.png`, the icon of the desktop's launcher (docs/WINDOW.md).
//!
//! The window gets it as `_NET_WM_ICON` (EWMH, "Application Window Properties"): for each size, its width and
//! height, then its pixels in rows from the top left, each a 32-bit 0xAARRGGBB that is not premultiplied.

use crate::icon_data::PIXELS;

/// The sizes in `PIXELS`, one after another; the window manager scales the nearest. All of them take 96 KB, under the
/// 256 KB that a request may hold without BIG-REQUESTS. The same list is in tools/icon.py.
const SIZES: [usize; 6] = [16, 24, 32, 48, 64, 128];

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// The bytes of `_NET_WM_ICON`, every size, for a property of format 32 and type CARDINAL.
pub fn property() -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    for side in SIZES.iter() {
        put32(&mut out, *side as u32);
        put32(&mut out, *side as u32);
        let end = at + side * side;
        for pixel in &PIXELS[at..end] {
            put32(&mut out, *pixel);
        }
        at = end;
    }
    out
}

/// Whether the table holds exactly the sizes above (`lector --selftest`).
pub fn table_is_whole() -> bool {
    let mut total = 0;
    for side in SIZES.iter() {
        total += side * side;
    }
    PIXELS.len() == total && property().len() == total * 4 + SIZES.len() * 8
}
