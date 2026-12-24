//! A diagram as a figure: scaled to the room there is, and made of the shapes the app draws.
//! `of_drawing` starts from `merman`'s own list of shapes, `of_svg` from its SVG.

use merman::draw_list::{DrawBox, DrawClipRect, DrawColor, DrawGroup, DrawGroupTransform, DrawItem, DrawLocalClip, DrawPaint, DrawPath, DrawTextAnchor, DrawTextBaseline, DrawTextStyle};
use merman::DrawList;
use tephra_plugin_api::{Align, Figure, Prim, Rgba};
use usvg::tiny_skia_path::PathSegment;
use usvg::{Node, Paint, TextAnchor, Tree};

use crate::font;
use crate::geometry::{clip_line, clip_ring, Clip, Outline, Point, Transform};

/// The app takes no higher figures.
const MAX_HEIGHT: f64 = 2700.0;

pub fn of_drawing(drawing: &DrawList, room: f32, background: Rgba) -> Figure {
    let view = drawing.viewport().view_box;
    let mut painter = Painter::new([view.x, view.y], [view.width, view.height], room);
    if let Some(canvas) = drawing.viewport().canvas {
        painter.canvas(rgba(&canvas, 1.0), background);
    }
    for group in drawing.groups() {
        painter.group(group);
    }
    painter.figure
}

pub fn of_svg(tree: &Tree, room: f32) -> Figure {
    let size = tree.size();
    let mut painter = Painter::new([0.0, 0.0], [size.width() as f64, size.height() as f64], room);
    painter.nodes(tree.root(), 1.0, &mut Vec::new());
    painter.figure
}

struct Painter {
    origin: Point,
    zoom: f64,
    group: Transform,
    opacity: f64,
    figure: Figure,
}

struct Stroke {
    color: Rgba,
    width: f64,
    dash: Option<[f64; 2]>,
}

/// Text on one line and in one style.
struct Run {
    at: Point,
    end: f64,
    size: f64,
    color: Rgba,
    text: String,
}

fn clip_box(r: &DrawClipRect) -> DrawBox {
    DrawBox { x: r.min[0], y: r.min[1], width: r.max[0] - r.min[0], height: r.max[1] - r.min[1] }
}

impl Painter {
    fn new(origin: Point, [width, height]: [f64; 2], room: f32) -> Self {
        let zoom = (room as f64 / width.max(1.0)).min(MAX_HEIGHT / height.max(1.0)).min(1.0);
        let figure = Figure { width: (width * zoom).max(1.0) as f32, height: (height * zoom).max(1.0) as f32, ..Default::default() };
        Self { origin, zoom, group: Transform::NONE, opacity: 1.0, figure }
    }

    fn canvas(&mut self, fill: Rgba, background: Rgba) {
        if (fill.0, fill.1, fill.2) != (background.0, background.1, background.2) {
            let (w, h) = (self.figure.width, self.figure.height);
            self.push(Prim::Rect { x: 0.0, y: 0.0, w, h, fill, stroke: None });
        }
    }

    fn push(&mut self, prim: Prim) {
        self.figure.prims.push(prim);
    }

    fn group(&mut self, group: &DrawGroup) {
        let effects = group.effects.as_ref();
        self.group = effects.and_then(|e| e.transform).map_or(Transform::NONE, Transform);
        self.opacity = effects.and_then(|e| e.opacity).unwrap_or(1.0);
        let clip = || effects.and_then(|e| e.clip).map(|b| Clip::Rect(b, 0.0, Transform::NONE)).into_iter().collect::<Vec<_>>();
        for item in &group.items {
            match item {
                DrawItem::Rect { bounds, radius, paint } => self.shape(paint, &clip(), |o| o.rect(bounds, *radius)),
                DrawItem::Circle { center, radius, paint } => self.shape(paint, &clip(), |o| o.ellipse(*center, [*radius; 2])),
                DrawItem::Ellipse { center, radii, paint } => self.shape(paint, &clip(), |o| o.ellipse(*center, *radii)),
                DrawItem::Polygon { points, paint } => self.shape(paint, &clip(), |o| {
                    if let Some((first, rest)) = points.split_first() {
                        o.move_to(*first);
                        rest.iter().for_each(|p| o.line_to(*p));
                        o.close();
                    }
                }),
                DrawItem::Path(path) => self.path(path, clip()),
                DrawItem::WindowedPath { path, window } => {
                    let mut clips = clip();
                    clips.push(Clip::Rect(clip_box(&window.frame), 0.0, Transform::NONE));
                    clips.extend(window.cutouts.iter().map(|c| Clip::OutsideRect(clip_box(c))));
                    clips.extend(window.circle_cutouts.iter().map(|c| Clip::OutsideCircle(c.center, c.radius)));
                    self.path(path, clips);
                }
                DrawItem::Text(t) => self.text(&t.text, [t.position[0], t.position[1] + t.dy], t.anchor, t.baseline, &t.style, None, &clip()),
                DrawItem::TextRuns(t) => {
                    for run in &t.runs {
                        self.text(&run.text, [run.position[0], run.position[1] + run.dy], t.anchor, t.baseline, &t.style, t.text_length, &clip());
                    }
                }
            }
        }
    }

    fn path(&mut self, path: &DrawPath, mut clips: Vec<Clip>) {
        clips.extend(path.clips.iter().map(|c| match c {
            DrawLocalClip::Rect { bounds, radius } => Clip::Rect(*bounds, *radius, Transform::NONE),
            DrawLocalClip::TransformedRect { bounds, transform } => Clip::Rect(*bounds, 0.0, Transform(*transform)),
        }));
        self.shape(&path.paint, &clips, |o| o.commands(&path.commands));
    }

    fn shape(&mut self, paint: &DrawPaint, clips: &[Clip], draw: impl FnOnce(&mut Outline)) {
        let mut outline = self.outline();
        draw(&mut outline);
        let fill = paint.fill.map(|c| rgba(&c, self.opacity));
        let stroke = paint.stroke.map(|s| Stroke { color: rgba(&s.color, self.opacity), width: s.width, dash: s.dash });
        self.paint(outline, fill, stroke, clips);
    }

    fn outline(&self) -> Outline {
        Outline::new(0.1 / (self.zoom * self.group.scale()).max(0.01))
    }

    fn paint(&mut self, outline: Outline, fill: Option<Rgba>, stroke: Option<Stroke>, clips: &[Clip]) {
        let scale = self.zoom * self.group.scale();
        let parts = outline.finish();
        if let Some(fill) = fill.filter(|c| c.3 > 0.0) {
            let mut rings: Vec<_> = parts.iter().map(|(ring, _)| clip_ring(ring, clips)).filter(|r| r.len() > 2).map(|r| self.points(&r)).collect();
            match rings.len() {
                0 => {}
                1 => self.push(Prim::Polygon { pts: rings.remove(0), fill }),
                _ => self.push(Prim::Area { rings, fill }),
            }
        }
        let Some(stroke) = stroke.filter(|s| s.width > 0.0 && s.color.3 > 0.0) else { return };
        let (color, width) = (stroke.color, round(stroke.width * scale));
        let dash = stroke.dash.map(|[on, off]| (round((on * scale).max(0.5)), round(off * scale))).filter(|(_, off)| *off > 0.0);
        for (mut line, closed) in parts {
            if closed {
                line.push(line[0]);
            }
            for piece in clip_line(&line, clips) {
                let pts = self.points(&piece);
                self.push(Prim::Path { pts, color, width, dash });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, text: &str, at: Point, anchor: DrawTextAnchor, baseline: DrawTextBaseline, style: &DrawTextStyle, room: Option<f64>, clips: &[Clip]) {
        if text.trim().is_empty() || !Clip::all_have(clips, at) {
            return;
        }
        let mut size = style.size;
        let mut width = font::width(text, size);
        if let Some(room) = room.filter(|r| *r > 0.0 && *r < width) {
            size *= room / width;
            width = room;
        }
        let down = match baseline {
            DrawTextBaseline::Alphabetic => 0.0,
            DrawTextBaseline::Central => font::CENTRAL * size,
            DrawTextBaseline::Middle => font::MIDDLE * size,
        };
        let baseline = [at[0], at[1] + down];
        let color = rgba(&style.fill, self.opacity);
        if !self.group.is_level() {
            if let Some(glyphs) = font::outlines(text, size) {
                let left = match anchor {
                    DrawTextAnchor::Start => 0.0,
                    DrawTextAnchor::Middle => width / 2.0,
                    DrawTextAnchor::End => width,
                };
                let placed = |ring: Vec<Point>| ring.into_iter().map(|[x, y]| [baseline[0] - left + x, baseline[1] + y]).collect::<Vec<_>>();
                let rings = glyphs.into_iter().map(|ring| self.points(&placed(ring))).collect();
                self.push(Prim::Area { rings, fill: color });
                return;
            }
        }
        let align = match anchor {
            DrawTextAnchor::Start => Align::Left,
            DrawTextAnchor::Middle => Align::Center,
            DrawTextAnchor::End => Align::Right,
        };
        self.line(text, baseline, size, color, align);
    }

    fn nodes(&mut self, group: &usvg::Group, opacity: f64, clips: &mut Vec<Clip>) {
        let opacity = opacity * group.opacity().get() as f64;
        let outer = clips.len();
        // the clips in diagrams are rectangles
        clips.extend(group.clip_path().and_then(|c| {
            let b = c.root().abs_bounding_box()?;
            let bounds = DrawBox { x: b.x() as f64, y: b.y() as f64, width: b.width() as f64, height: b.height() as f64 };
            Some(Clip::Rect(bounds, 0.0, transform(group.abs_transform())))
        }));
        for node in group.children() {
            match node {
                Node::Group(g) => self.nodes(g, opacity, clips),
                Node::Path(p) => self.svg_path(p, opacity, clips),
                Node::Text(t) => self.svg_text(t, opacity, clips),
                Node::Image(_) => {}
            }
        }
        clips.truncate(outer);
    }

    fn svg_path(&mut self, path: &usvg::Path, opacity: f64, clips: &[Clip]) {
        if !path.is_visible() {
            return;
        }
        let to_page = transform(path.abs_transform());
        let at = |p: usvg::tiny_skia_path::Point| to_page.apply([p.x as f64, p.y as f64]);
        let mut outline = self.outline();
        for segment in path.data().segments() {
            match segment {
                PathSegment::MoveTo(p) => outline.move_to(at(p)),
                PathSegment::LineTo(p) => outline.line_to(at(p)),
                PathSegment::QuadTo(c, p) => outline.quad_to(at(c), at(p)),
                PathSegment::CubicTo(c1, c2, p) => outline.cubic_to(at(c1), at(c2), at(p)),
                PathSegment::Close => outline.close(),
            }
        }
        let fill = path.fill().map(|f| solid(f.paint(), f.opacity().get() as f64 * opacity));
        let scale = to_page.scale();
        let stroke = path.stroke().map(|s| Stroke {
            color: solid(s.paint(), s.opacity().get() as f64 * opacity),
            width: s.width().get() as f64 * scale,
            dash: s.dasharray().and_then(|d| Some([*d.first()? as f64 * scale, *d.get(1)? as f64 * scale])),
        });
        self.paint(outline, fill, stroke, clips);
    }

    fn svg_text(&mut self, text: &usvg::Text, opacity: f64, clips: &[Clip]) {
        let to_page = transform(text.abs_transform());
        if !to_page.is_level() {
            return self.nodes(text.flattened(), opacity, &mut Vec::new());
        }
        let mut runs: Vec<Run> = Vec::new();
        for span in text.layouted().iter().filter(|s| s.visible) {
            let Some(fill) = &span.fill else { continue };
            let color = solid(fill.paint(), fill.opacity().get() as f64 * opacity);
            for glyph in &span.positioned_glyphs {
                let t = glyph.transform();
                let (at, size) = ([t.tx as f64, t.ty as f64], glyph.font_size() as f64);
                let follows = runs.last().filter(|r| r.color == color && r.size == size && (r.at[1] - at[1]).abs() < 0.5 && (r.end - at[0]).abs() < size / 4.0);
                if follows.is_none() {
                    runs.push(Run { at, end: at[0], size, color, text: String::new() });
                }
                let run = runs.last_mut().expect("just added");
                run.text.push_str(&glyph.text);
                run.end = at[0] + font::width(&glyph.text, size);
            }
        }
        let centred = text.chunks().first().is_some_and(|c| c.anchor() == TextAnchor::Middle);
        for (i, run) in runs.iter().enumerate() {
            let words = run.text.trim();
            let shares_line = runs.iter().enumerate().any(|(k, r)| k != i && (r.at[1] - run.at[1]).abs() < 0.5);
            let (x, align) = if centred && !shares_line {
                ((run.at[0] + run.end) / 2.0, Align::Center)
            } else {
                let indent = &run.text[..run.text.len() - run.text.trim_start().len()];
                (run.at[0] + font::width(indent, run.size), Align::Left)
            };
            let at = to_page.apply([x, run.at[1]]);
            if !words.is_empty() && Clip::all_have(clips, at) {
                self.line(words, at, run.size * to_page.scale(), run.color, align);
            }
        }
    }

    /// `at` is on the baseline.
    fn line(&mut self, text: &str, at: Point, size: f64, color: Rgba, align: Align) {
        let size = size * self.zoom * self.group.scale();
        let (x, y) = self.point(at);
        self.push(Prim::Text { x, y: round(y as f64 - font::ASCENT * size), text: text.to_string(), size: round(size), color, align });
    }

    fn point(&self, p: Point) -> (f32, f32) {
        let p = self.group.apply(p);
        (round((p[0] - self.origin[0]) * self.zoom), round((p[1] - self.origin[1]) * self.zoom))
    }

    fn points(&self, points: &[Point]) -> Vec<(f32, f32)> {
        points.iter().map(|p| self.point(*p)).collect()
    }
}

fn rgba(c: &DrawColor, opacity: f64) -> Rgba {
    Rgba(c.red.round() as u8, c.green.round() as u8, c.blue.round() as u8, round(c.alpha * opacity))
}

/// The colour of a paint; for a gradient, the average of its stops.
fn solid(paint: &Paint, opacity: f64) -> Rgba {
    let stops = match paint {
        Paint::Color(c) => return Rgba(c.red, c.green, c.blue, round(opacity)),
        Paint::LinearGradient(g) => g.stops(),
        Paint::RadialGradient(g) => g.stops(),
        Paint::Pattern(_) => return Rgba(0, 0, 0, 0.0),
    };
    let mean = |of: &dyn Fn(&usvg::Stop) -> f64| stops.iter().map(of).sum::<f64>() / stops.len().max(1) as f64;
    let c = |of: fn(usvg::Color) -> u8| mean(&|s| of(s.color()) as f64).round() as u8;
    Rgba(c(|c| c.red), c(|c| c.green), c(|c| c.blue), round(opacity * mean(&|s| s.opacity().get() as f64)))
}

fn transform(t: usvg::Transform) -> Transform {
    Transform(DrawGroupTransform { columns: [[t.sx as f64, t.ky as f64], [t.kx as f64, t.sy as f64]], translation: [t.tx as f64, t.ty as f64] })
}

/// To hundredths, which keeps the answer short.
fn round(v: f64) -> f32 {
    ((v * 100.0).round() / 100.0) as f32
}
