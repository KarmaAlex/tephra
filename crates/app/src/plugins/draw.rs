//! Vector drawing shared by the plugins that draw figures (charts, graphs): one list of
//! primitives is painted on a GPUI canvas in the editor and turned into Typst for PDF export,
//! so both look the same.

use std::rc::Rc;

use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Debug, PartialEq)]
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// The primitives as Typst markup: a box of `w`×`h` points drawn with `place`.
pub fn to_typst(prims: &[Prim], w: f32, h: f32) -> String {
    let c = |c: &Rgba| format!("rgb({}, {}, {}, {}%)", c.0, c.1, c.2, (c.3 * 100.0).round());
    let esc = |t: &str| t.replace('\\', "\\\\").replace('"', "\\\"");
    let pt = |(x, y): &(f32, f32)| format!("({x:.1}pt, {y:.1}pt)");
    let mut s = format!("box(width: {w:.1}pt, height: {h:.1}pt, clip: true, {{\n");
    for p in prims {
        match p {
            // an empty bar: GPUI paints nothing for it, nor does the PDF
            Prim::Rect { h, .. } if *h < 0.5 => {}
            Prim::Rect { x, y, w, h, fill, stroke } => {
                let st = stroke.map(|k| format!(", stroke: 0.8pt + {}", c(&k))).unwrap_or_default();
                s += &format!("  place(dx: {x:.1}pt, dy: {y:.1}pt, rect(width: {w:.1}pt, height: {h:.1}pt, fill: {}{st}))\n", c(fill));
            }
            Prim::Line { pts, color, width } => {
                for seg in pts.windows(2) {
                    s += &format!("  place(line(start: ({:.1}pt, {:.1}pt), end: ({:.1}pt, {:.1}pt), stroke: {width:.1}pt + {}))\n", seg[0].0, seg[0].1, seg[1].0, seg[1].1, c(color));
                }
            }
            Prim::Polygon { pts, fill } => {
                let v: Vec<String> = pts.iter().map(pt).collect();
                s += &format!("  place(polygon(fill: {}, {}))\n", c(fill), v.join(", "));
            }
            Prim::Text { x, y, text, size, color, align } => {
                let (dx, al) = match align {
                    Align::Left => (*x, "left"),
                    Align::Center => (x - 100.0, "center"),
                    Align::Right => (x - 200.0, "right"),
                };
                let bw = if *align == Align::Left { "auto" } else { "200pt" };
                s += &format!("  place(dx: {dx:.1}pt, dy: {y:.1}pt, box(width: {bw}, align({al}, text(size: {size:.1}pt, fill: {}, \"{}\"))))\n", c(color), esc(text));
            }
            Prim::Path { pts, color, width, dash } => {
                if pts.len() < 2 {
                    continue;
                }
                let dash = dash.map(|(on, off)| format!(", dash: ({on:.1}pt, {off:.1}pt)")).unwrap_or_default();
                let segs: Vec<String> = std::iter::once(format!("curve.move({})", pt(&pts[0]))).chain(pts[1..].iter().map(|p| format!("curve.line({})", pt(p)))).collect();
                s += &format!("  place(curve(stroke: (paint: {}, thickness: {width:.1}pt, cap: \"round\", join: \"round\"{dash}), {}))\n", c(color), segs.join(", "));
            }
            Prim::Area { rings, fill } => {
                let mut segs = Vec::new();
                for r in rings.iter().filter(|r| r.len() > 2) {
                    segs.push(format!("curve.move({})", pt(&r[0])));
                    segs.extend(r[1..].iter().map(|p| format!("curve.line({})", pt(p))));
                    segs.push("curve.close()".into());
                }
                if !segs.is_empty() {
                    s += &format!("  place(curve(fill: {}, fill-rule: \"even-odd\", {}))\n", c(fill), segs.join(", "));
                }
            }
        }
    }
    s += "})";
    s
}

pub fn hsla_of(c: &Rgba) -> Hsla {
    gpui_kit::Rgba { r: c.0 as f32 / 255.0, g: c.1 as f32 / 255.0, b: c.2 as f32 / 255.0, a: c.3 }.into()
}

pub fn rgba_of(h: Hsla) -> Rgba {
    let r: gpui_kit::Rgba = h.into();
    Rgba((r.r * 255.0) as u8, (r.g * 255.0) as u8, (r.b * 255.0) as u8, r.a)
}

/// A canvas painting `prims`; size it with `.w()`/`.h()`.
pub fn canvas_of(prims: Rc<Vec<Prim>>, font_family: SharedString) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let o = bounds.origin;
            let p = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
            let polyline = |pb: &mut PathBuilder, pts: &[(f32, f32)], close: bool| {
                if let Some((x, y)) = pts.first() {
                    pb.move_to(p(*x, *y));
                    for (x, y) in &pts[1..] {
                        pb.line_to(p(*x, *y));
                    }
                    if close {
                        pb.close();
                    }
                }
            };
            for prim in prims.iter() {
                match prim {
                    Prim::Rect { x, y, w, h, fill, stroke } => {
                        let b = Bounds::new(p(*x, *y), size(px(*w), px(*h)));
                        let q = match stroke {
                            Some(s) => gpui_kit::quad(b, px(0.), hsla_of(fill), px(1.), hsla_of(s), BorderStyle::Solid),
                            None => gpui_kit::fill(b, hsla_of(fill)),
                        };
                        window.paint_quad(q);
                    }
                    Prim::Line { pts, color, width } => {
                        let mut pb = PathBuilder::stroke(px(*width));
                        polyline(&mut pb, pts, false);
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, hsla_of(color));
                        }
                    }
                    Prim::Path { pts, color, width, dash } => {
                        if pts.len() < 2 {
                            continue;
                        }
                        let mut pb = PathBuilder::stroke(px(*width));
                        if let Some((on, off)) = dash {
                            pb = pb.dash_array(&[px(*on), px(*off)]);
                        }
                        polyline(&mut pb, pts, false);
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, hsla_of(color));
                        }
                    }
                    Prim::Polygon { pts, fill } => {
                        let mut pb = PathBuilder::fill();
                        polyline(&mut pb, pts, true);
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, hsla_of(fill));
                        }
                    }
                    Prim::Area { rings, fill } => {
                        let mut pb = PathBuilder::fill();
                        for r in rings.iter().filter(|r| r.len() > 2) {
                            polyline(&mut pb, r, true);
                        }
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, hsla_of(fill));
                        }
                    }
                    Prim::Text { x, y, text, size: fs, color, align } => {
                        let run = TextRun { len: text.len(), font: font(font_family.clone()), color: hsla_of(color), background_color: None, underline: None, strikethrough: None };
                        let line = window.text_system().shape_line(text.clone().into(), px(*fs), &[run], None);
                        let width = f32::from(line.width);
                        let dx = match align {
                            Align::Left => 0.0,
                            Align::Center => -width / 2.0,
                            Align::Right => -width,
                        };
                        let _ = line.paint(p(x + dx, *y), px(fs * 1.3), TextAlign::Left, None, window, cx);
                    }
                }
            }
        },
    )
}
