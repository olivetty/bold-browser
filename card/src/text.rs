//! Lines of text, each made once into a picture: letters are slow to shape, and the card is drawn many times a second.

use std::collections::HashMap;
#[cfg(not(target_os = "macos"))]
use std::process::Command;

use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use tiny_skia::{Pixmap, PremultipliedColorU8};

/// Clear pixels around a line, so that its edges can be stretched.
pub const EDGE: f32 = 2.0;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Line {
    text: String,
    size: u32,
    bold: bool,
    light: u8,
}

pub struct Text {
    fonts: FontSystem,
    letters: SwashCache,
    made: HashMap<Line, Pixmap>,
}

impl Text {
    pub fn new() -> Text {
        let mut fonts = FontSystem::new();
        #[cfg(target_os = "macos")]
        fonts.db_mut().set_sans_serif_family("Helvetica Neue");
        // The computer's own choice, which the fonts' files do not tell.
        #[cfg(not(target_os = "macos"))]
        if let Ok(said) = Command::new("fc-match").args(["-f", "%{family[0]}", "sans-serif"]).output() && let Ok(family) = String::from_utf8(said.stdout) && !family.is_empty() {
            fonts.db_mut().set_sans_serif_family(family);
        }
        Text { fonts, letters: SwashCache::new(), made: HashMap::new() }
    }

    /// `text` in white, `light` of 255 of it; `size` in pixels of the screen.
    pub fn line(&mut self, text: &str, size: f32, bold: bool, light: u8) -> &Pixmap {
        // A site chooses its title: no more of it than is ever read, and on one line.
        let text: String = text.chars().take(300).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let line = Line { text, size: size.round() as u32, bold, light };
        if self.made.len() > 24 && !self.made.contains_key(&line) { self.made.clear() }
        let (fonts, letters) = (&mut self.fonts, &mut self.letters);
        self.made.entry(line).or_insert_with_key(|line| make(fonts, letters, line))
    }
}

fn make(fonts: &mut FontSystem, letters: &mut SwashCache, line: &Line) -> Pixmap {
    let size = line.size.max(1) as f32;
    let mut buffer = Buffer::new(fonts, Metrics::new(size, size * 1.35));
    let look = Attrs::new().family(Family::SansSerif).weight(if line.bold { Weight::BOLD } else { Weight::NORMAL });
    buffer.set_text(&line.text, &look, Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    let width = buffer.layout_runs().map(|r| r.line_w).fold(0.0, f32::max).min(8000.0);
    let (w, h) = ((width + 2.0 * EDGE).ceil() as u32, (size * 1.35 + 2.0 * EDGE).ceil() as u32);
    let mut picture = Pixmap::new(w.max(1), h.max(1)).expect("a size above nothing");
    buffer.draw(fonts, letters, Color::rgba(255, 255, 255, line.light), |x, y, _, _, color| {
        let (x, y) = (x + EDGE as i32, y + EDGE as i32);
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 { return }
        let at = (y as u32 * w + x as u32) as usize;
        let old = picture.pixels()[at];
        let over = |new: u8, old: u8| ((u32::from(new) * u32::from(color.a()) + u32::from(old) * u32::from(255 - color.a())) / 255) as u8;
        let alpha = over(255, old.alpha());
        let new = PremultipliedColorU8::from_rgba(over(color.r(), old.red()).min(alpha), over(color.g(), old.green()).min(alpha), over(color.b(), old.blue()).min(alpha), alpha);
        if let Some(new) = new { picture.pixels_mut()[at] = new }
    });
    picture
}
