//! Vector figures: a list of primitives that the app paints on screen and typesets in PDFs.

use serde::{Deserialize, Serialize};

/// Red, green, blue (0 to 255) and opacity (0 to 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rgba(pub u8, pub u8, pub u8, pub f32);

impl Rgba {
    /// `#rrggbb` (or `#rgb`); None for anything else.
    pub fn from_hex(s: &str) -> Option<Rgba> {
        let h = s.strip_prefix('#')?;
        let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
        if h.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(&h, 16).ok()?;
        Some(Rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0))
    }

    pub fn alpha(self, a: f32) -> Rgba {
        Rgba(self.0, self.1, self.2, a)
    }
}

/// A drawing primitive in figure coordinates (origin top left, same unit as the size given).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Prim {
    Rect { x: f32, y: f32, w: f32, h: f32, fill: Rgba, stroke: Option<Rgba> },
    Line { pts: Vec<(f32, f32)>, color: Rgba, width: f32 },
    Polygon { pts: Vec<(f32, f32)>, fill: Rgba },
    Text { x: f32, y: f32, text: String, size: f32, color: Rgba, align: Align },
    /// A polyline with round joins, optionally dashed (`dash` = on, off lengths).
    Path { pts: Vec<(f32, f32)>, color: Rgba, width: f32, dash: Option<(f32, f32)> },
    /// Closed rings filled with the even-odd rule, so inner rings are holes.
    Area { rings: Vec<Vec<(f32, f32)>>, fill: Rgba },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Align {
    Left,
    Center,
    Right,
}
