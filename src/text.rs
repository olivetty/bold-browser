// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! lector's Markdown laid out as lines of letters, and drawn into a frame of pixels. The sizes, the column's width,
//! where lines break and how letters are cached follow the sources in docs/WINDOW.md.

use crate::font::{Font, Glyph};
use std::collections::HashMap;

mod inline;
mod layout;
mod paint;

use inline::*;
pub use paint::{fill, snapshot};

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
    /// The source as it is, for the agent's view: every line in the monospace font across the whole width, and no
    /// markup read. Lay the page out again after changing it.
    pub raw: bool,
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
            raw: false,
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

    pub fn cached_glyphs(&self) -> usize {
        self.cache.len()
    }
}
