//! The app's interface font: how wide text is, and its outlines for text at an angle, which the
//! app can't draw as text.

use merman::svg::{LineTextMeasurer, LineTextMetrics, TextStyle};
use ttf_parser::{Face, OutlineBuilder};
use usvg::{FontData, FontKey, FontResolver};

use crate::geometry::{Outline, Point};

static DATA: &[u8] = include_bytes!("../../../crates/app/assets/fonts/IBMPlexSans-Regular.ttf");

/// Of the font size: from the top of a line to its baseline.
pub const ASCENT: f64 = 1.025;
const DESCENT: f64 = 0.275;
const X_HEIGHT: f64 = 0.516;

/// From the middle of a line, or of its lowercase letters, down to the baseline.
pub const CENTRAL: f64 = (ASCENT - DESCENT) / 2.0;
pub const MIDDLE: f64 = X_HEIGHT / 2.0;

thread_local! {
    static FACE: Face<'static> = Face::parse(DATA, 0).expect("the font is valid");
}

pub fn width(text: &str, size: f64) -> f64 {
    FACE.with(|f| text.chars().map(|c| advance(f, c)).sum::<f64>()) * size
}

fn advance(face: &Face, c: char) -> f64 {
    match face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)) {
        Some(a) => a as f64 / face.units_per_em() as f64,
        // from another font: Chinese, Japanese, Korean and emoji are as wide as they are high
        None if c as u32 >= 0x1100 => 1.0,
        None => 0.6,
    }
}

/// The outlines of a line of text whose baseline starts at the origin. None if the font lacks a
/// character.
pub fn outlines(text: &str, size: f64) -> Option<Vec<Vec<Point>>> {
    FACE.with(|face| {
        let scale = size / face.units_per_em() as f64;
        let mut x = 0.0;
        let mut rings = Vec::new();
        for c in text.chars() {
            let glyph = face.glyph_index(c)?;
            let mut pen = Pen { outline: Outline::new(size / 60.0), x, scale };
            face.outline_glyph(glyph, &mut pen);
            rings.extend(pen.outline.finish().into_iter().map(|(ring, _)| ring));
            x += advance(face, c) * size;
        }
        Some(rings)
    })
}

/// The font for all text, whatever fonts a diagram names.
pub struct InterfaceFont;

impl LineTextMeasurer for InterfaceFont {
    fn measure_line(&self, text: &str, style: &TextStyle) -> Option<LineTextMetrics> {
        let size = style.font_size;
        Some(LineTextMetrics::new(width(text, size), ASCENT * size, DESCENT * size))
    }
}

impl FontResolver for InterfaceFont {
    fn select_font(&self, _: &usvg::Font) -> Option<FontKey> {
        Some(FontKey(0))
    }
    fn select_fallback(&self, _: char, _: &usvg::Font, _: &[FontKey]) -> Option<FontKey> {
        None
    }
    fn load(&self, _: FontKey) -> Option<FontData> {
        Some(FontData::new(DATA, 0))
    }
}

struct Pen {
    outline: Outline,
    x: f64,
    scale: f64,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> Point {
        [self.x + x as f64 * self.scale, -y as f64 * self.scale]
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.outline.move_to(self.at(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.outline.line_to(self.at(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.outline.quad_to(self.at(x1, y1), self.at(x, y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.outline.cubic_to(self.at(x1, y1), self.at(x2, y2), self.at(x, y));
    }
    fn close(&mut self) {
        self.outline.close();
    }
}
