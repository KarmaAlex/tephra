//! Turns a placed graph into lines, shapes and text.

use std::collections::{BTreeSet, HashMap};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use tephra_plugin_api::{Align, Colors, Figure, Prim, Rgba};

use crate::color;
use crate::layout::{distance, number, place, Half, Placement, P};
use crate::parse::{Attrs, Graph};
use crate::text;

const FONT: f32 = 14.0;
const LINE_HEIGHT: f32 = 1.3;
/// Smallest circle around a label.
const NODE: f32 = 34.0;
/// Circle of a node without a label.
const DOT: f32 = 13.0;
const POINT: f32 = 9.0;
const MARGIN: f32 = 6.0;
const MAX_HEIGHT: f32 = 900.0;
/// Free space between a node and its outline.
const OUTLINE: f32 = 13.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Rect {
    fn around(c: P, half: Half) -> Rect {
        Rect { x0: c.0 - half.0, y0: c.1 - half.1, x1: c.0 + half.0, y1: c.1 + half.1 }
    }

    fn overlap(&self, o: &Rect) -> f32 {
        (self.x1.min(o.x1) - self.x0.max(o.x0)).max(0.0) * (self.y1.min(o.y1) - self.y0.max(o.y0)).max(0.0)
    }

    fn contains(&self, p: P) -> bool {
        p.0 > self.x0 && p.0 < self.x1 && p.1 > self.y0 && p.1 < self.y1
    }

    fn join(&mut self, o: &Rect) {
        *self = Rect { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) };
    }

    /// The part of the segment inside, as a share of its length.
    fn cut(&self, a: P, b: P) -> f32 {
        let (mut from, mut to) = (0.0f32, 1.0f32);
        for (p, d, lo, hi) in [(a.0, b.0 - a.0, self.x0, self.x1), (a.1, b.1 - a.1, self.y0, self.y1)] {
            if d.abs() < 1e-6 {
                if p < lo || p > hi {
                    return 0.0;
                }
            } else {
                let (s, t) = ((lo - p) / d, (hi - p) / d);
                from = from.max(s.min(t));
                to = to.min(s.max(t));
            }
        }
        (to - from).max(0.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Form {
    Ellipse,
    Box { round: bool },
    /// Corners in a square from -1 to 1.
    Corners(Vec<P>),
    Text,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Look {
    dash: Option<(f32, f32)>,
    width: f32,
    hidden: bool,
}

struct NodeLook {
    form: Form,
    half: Half,
    /// Lines inside, then beside.
    inside: Vec<String>,
    beside: Vec<String>,
    size: f32,
    fill: Option<Rgba>,
    stroke: Option<Rgba>,
    text: Rgba,
    beside_color: Rgba,
    rings: usize,
    line: Look,
}

/// Reads colours, and remembers those it doesn't know.
struct Palette<'a> {
    theme: &'a Colors,
    errors: BTreeSet<String>,
}

impl Palette<'_> {
    /// None: not given, or unknown. Some(None): transparent.
    fn get(&mut self, attrs: &Attrs, key: &str) -> Option<Option<Rgba>> {
        match color::parse(attrs.get(key).filter(|v| !v.trim().is_empty())?, self.theme) {
            Ok(c) => Some(c),
            Err(e) => {
                self.errors.insert(e);
                None
            }
        }
    }
}

fn has_style(attrs: &Attrs, name: &str) -> bool {
    attrs.get("style").is_some_and(|s| s.split([',', ' ']).any(|s| s.trim().eq_ignore_ascii_case(name)))
}

fn look(attrs: &Attrs, base: f32) -> Look {
    let width = number(attrs, "penwidth").unwrap_or(if has_style(attrs, "bold") { base * 2.0 } else { base }).clamp(0.0, 12.0);
    let dash = if has_style(attrs, "dashed") {
        Some((5.0 + width, 3.5 + width))
    } else if has_style(attrs, "dotted") {
        Some((width.max(1.0), 2.5 + width))
    } else {
        None
    };
    Look { dash, width, hidden: has_style(attrs, "invis") }
}

fn regular(corners: usize, start: f32) -> Form {
    let points: Vec<P> = (0..corners).map(|k| start + TAU * k as f32 / corners as f32).map(|a| (a.cos(), a.sin())).collect();
    // stretched to fill the square
    let span = |f: fn(&P) -> f32| (points.iter().map(f).fold(f32::MAX, f32::min), points.iter().map(f).fold(f32::MIN, f32::max));
    let ((x0, x1), (y0, y1)) = (span(|p| p.0), span(|p| p.1));
    Form::Corners(points.iter().map(|p| (2.0 * (p.0 - x0) / (x1 - x0) - 1.0, 2.0 * (p.1 - y0) / (y1 - y0) - 1.0)).collect())
}

fn text_half(lines: &[String], size: f32) -> Half {
    if lines.iter().all(|l| l.trim().is_empty()) {
        return (0.0, 0.0);
    }
    (lines.iter().map(|l| text::width(l, size)).fold(0.0, f32::max) / 2.0, lines.len() as f32 * size * LINE_HEIGHT / 2.0)
}

fn node_look(id: &str, attrs: &Attrs, palette: &mut Palette) -> NodeLook {
    let size = number(attrs, "fontsize").unwrap_or(FONT).clamp(6.0, 48.0);
    let shape = attrs.get("shape").map(|s| s.to_lowercase()).unwrap_or_default();
    let mut inside = text::lines(attrs.get("label").map_or(id, String::as_str), id);
    let mut beside = attrs.get("xlabel").map(|l| text::lines(l, id)).unwrap_or_default();
    let point = shape == "point";
    if point {
        // a point has no room for its label
        if beside.is_empty() && attrs.contains_key("label") {
            beside = std::mem::take(&mut inside);
        }
        inside.clear();
    }
    let (w, h) = text_half(&inside, size);
    let empty = w == 0.0;
    let round = has_style(attrs, "rounded");
    let given = |key: &str| number(attrs, key).map(|v| (v * 36.0).clamp(1.0, 200.0));
    let (gw, gh) = (given("width"), given("height"));
    let least = if point { POINT / 2.0 } else if empty { DOT / 2.0 } else { NODE / 2.0 };
    let (form, mut half) = match shape.as_str() {
        "box" | "rect" | "rectangle" | "square" | "record" | "mrecord" | "component" | "note" | "tab" | "folder" | "box3d" | "cylinder" => {
            (Form::Box { round: round || shape == "mrecord" }, if empty { (least, least) } else { (w + 10.0, h + 6.0) })
        }
        "plaintext" | "none" | "plain" | "text" => (Form::Text, if empty { (2.0, 2.0) } else { (w + 3.0, h) }),
        "diamond" => (regular(4, 0.0), (w * 1.5 + 12.0, h * 1.5 + 8.0)),
        "triangle" => (regular(3, -FRAC_PI_2), (w * 1.6 + 14.0, h * 1.5 + 8.0)),
        "invtriangle" => (regular(3, FRAC_PI_2), (w * 1.6 + 14.0, h * 1.5 + 8.0)),
        "pentagon" => (regular(5, -FRAC_PI_2), (w * 1.3 + 9.0, h * 1.3 + 8.0)),
        "hexagon" => (regular(6, 0.0), (w * 1.25 + 12.0, h * 1.2 + 5.0)),
        "octagon" | "doubleoctagon" => (regular(8, PI / 8.0), (w * 1.2 + 8.0, h * 1.2 + 6.0)),
        "circle" | "doublecircle" | "mcircle" | "point" => {
            let r = if empty { least } else { w.hypot(h) + 4.0 };
            (Form::Ellipse, (r, r))
        }
        // an ellipse, but a circle around a short label
        _ if w <= NODE * 0.33 && gw == gh => (Form::Ellipse, (w.hypot(h) + 4.0, w.hypot(h) + 4.0)),
        _ => (Form::Ellipse, (w * 1.2 + 9.0, h * 1.35)),
    };
    let equal = matches!(shape.as_str(), "circle" | "doublecircle" | "mcircle" | "point" | "square") || (form == Form::Ellipse && half.0 == half.1);
    if form != Form::Text || gw.or(gh).is_some() {
        let floor = |given: Option<f32>| given.unwrap_or(if matches!(form, Form::Box { .. }) && !empty { least * 0.9 } else if form == Form::Text { 0.0 } else { least });
        half = (half.0.max(floor(gw)), half.1.max(floor(gh)));
    }
    if attrs.get("fixedsize").is_some_and(|f| f != "false") || empty {
        half = (gw.unwrap_or(half.0), gh.unwrap_or(half.1));
    }
    if equal {
        let r = match (gw, gh) {
            (Some(a), None) | (None, Some(a)) if empty || attrs.contains_key("fixedsize") => a,
            _ => half.0.max(half.1),
        };
        half = (r, r);
    }

    let stroke = palette.get(attrs, "color").unwrap_or(Some(palette.theme.text));
    let fill = match (palette.get(attrs, "fillcolor"), has_style(attrs, "filled") || point) {
        (Some(c), _) => c,
        (None, true) if attrs.contains_key("color") => stroke,
        (None, true) if point => Some(palette.theme.text),
        (None, true) => Some(Rgba(211, 211, 211, 1.0)),
        (None, false) => None,
    };
    let font = palette.get(attrs, "fontcolor").flatten();
    let text = match font {
        Some(c) => color::label_on(fill, c, palette.theme),
        None => fill.map_or(palette.theme.text, |f| color::readable_on(f, palette.theme)),
    };
    // white text is meant for the fill, and can't be seen beside it
    let beside_color = font.filter(|c| *c != palette.theme.background).unwrap_or(palette.theme.text);
    let rings = if shape.starts_with("double") { 2 } else { number(attrs, "peripheries").map_or(1, |n| n.clamp(0.0, 4.0) as usize) };
    NodeLook { stroke: stroke.filter(|_| form != Form::Text), form, half, inside, beside, size, fill, text, beside_color, rings, line: look(attrs, 1.3) }
}

impl NodeLook {
    /// The node's border around `c`, `grow` further out.
    fn border(&self, c: P, grow: f32) -> Vec<P> {
        let (w, h) = ((self.half.0 + grow).max(0.5), (self.half.1 + grow).max(0.5));
        match &self.form {
            Form::Ellipse => ring(c, w, h),
            Form::Box { round: true } => {
                let r = 7f32.min(w).min(h);
                [(1.0, 1.0, 0.0), (-1.0, 1.0, FRAC_PI_2), (-1.0, -1.0, PI), (1.0, -1.0, PI + FRAC_PI_2)]
                    .iter()
                    .flat_map(|(x, y, a)| (0..=6).map(move |k| a + FRAC_PI_2 * k as f32 / 6.0).map(move |a| (c.0 + x * (w - r) + r * a.cos(), c.1 + y * (h - r) + r * a.sin())))
                    .collect()
            }
            Form::Box { round: false } | Form::Text => vec![(c.0 - w, c.1 - h), (c.0 + w, c.1 - h), (c.0 + w, c.1 + h), (c.0 - w, c.1 + h)],
            Form::Corners(points) => points.iter().map(|p| (c.0 + p.0 * w, c.1 + p.1 * h)).collect(),
        }
    }

    fn contains(&self, c: P, p: P) -> bool {
        let (w, h) = self.half;
        let (x, y) = ((p.0 - c.0) / w, (p.1 - c.1) / h);
        match &self.form {
            Form::Ellipse => x * x + y * y < 1.0,
            Form::Box { .. } | Form::Text => x.abs() < 1.0 && y.abs() < 1.0,
            Form::Corners(points) => inside(points, (x, y)),
        }
    }
}

fn ring(c: P, w: f32, h: f32) -> Vec<P> {
    let n = (w.max(h) * 1.2).clamp(16.0, 56.0) as usize;
    (0..n).map(|k| TAU * k as f32 / n as f32).map(|a| (c.0 + w * a.cos(), c.1 + h * a.sin())).collect()
}

fn inside(polygon: &[P], p: P) -> bool {
    let mut odd = false;
    for (k, a) in polygon.iter().enumerate() {
        let b = polygon[(k + 1) % polygon.len()];
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            odd = !odd;
        }
    }
    odd
}

fn along(a: P, b: P, t: f32) -> P {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// A curve from `a` to `b` whose middle is `by` beside the straight line.
fn bow(a: P, b: P, by: f32) -> Vec<P> {
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(0.01);
    let m = along(a, b, 0.5);
    let c = (m.0 - (b.1 - a.1) / len * by * 2.0, m.1 + (b.0 - a.0) / len * by * 2.0);
    (0..=24).map(|k| k as f32 / 24.0).map(|t| along(along(a, c, t), along(c, b, t), t)).collect()
}

/// A smooth curve through the points.
fn smooth(p: &[P]) -> Vec<P> {
    let at = |k: isize| p[k.clamp(0, p.len() as isize - 1) as usize];
    let mut out = vec![p[0]];
    for k in 0..p.len() as isize - 1 {
        let (a, b, c, d) = (at(k - 1), at(k), at(k + 1), at(k + 2));
        for s in 1..=8 {
            let t = s as f32 / 8.0;
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t);
            out.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
        }
    }
    out
}

/// Removes the start of the line that is hidden by the node there.
fn leave(line: &mut Vec<P>, node: &NodeLook, c: P) {
    let Some(out) = line.iter().position(|p| !node.contains(c, *p)).filter(|k| *k > 0) else { return };
    let (mut a, mut b) = (line[out - 1], line[out]);
    for _ in 0..12 {
        let m = along(a, b, 0.5);
        if node.contains(c, m) { a = m } else { b = m }
    }
    line.drain(..out);
    line.insert(0, b);
}

fn length(line: &[P]) -> f32 {
    line.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum()
}

/// The point `d` along the line.
fn walk(line: &[P], mut d: f32) -> P {
    for w in line.windows(2) {
        let len = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        if d <= len && len > 0.0 {
            return along(w[0], w[1], d / len);
        }
        d -= len;
    }
    line[line.len() - 1]
}

/// Takes `d` off the start of the line.
fn shorten(line: &mut Vec<P>, d: f32) {
    let start = walk(line, d);
    let mut rest = d;
    let mut k = 0;
    while k + 2 < line.len() {
        let len = (line[k + 1].0 - line[k].0).hypot(line[k + 1].1 - line[k].1);
        if len > rest {
            break;
        }
        rest -= len;
        k += 1;
    }
    line.drain(..k);
    line[0] = start;
}

/// An arrowhead with its tip at the start of the line, which is shortened to make room.
fn head(line: &mut Vec<P>, kind: &str, scale: f32, width: f32, color: Rgba, back: Rgba, out: &mut Vec<Prim>) {
    let size = (8.0 + width * 1.6) * scale;
    let tip = line[0];
    let base = walk(line, size.min(length(line) * 0.6));
    let len = (base.0 - tip.0).hypot(base.1 - tip.1).max(0.01);
    let (dx, dy) = ((base.0 - tip.0) / len, (base.1 - tip.1) / len);
    let at = |along: f32, side: f32| (tip.0 + dx * along - dy * side, tip.1 + dy * along + dx * side);
    let half = len * 0.42;
    let kind = kind.trim().to_lowercase();
    let hollow = kind.starts_with('o') || kind == "empty";
    let mut shape = |points: Vec<P>| {
        out.push(Prim::Polygon { pts: points.clone(), fill: if hollow { back } else { color } });
        if hollow {
            out.push(outline(points, color, Look { width: width.max(1.0), ..Default::default() }));
        }
    };
    let mut taken = len;
    match kind.trim_start_matches('o') {
        "none" => return,
        "vee" | "open" | "pen" => {
            taken = width * 0.5;
            out.push(Prim::Path { pts: vec![at(len, half), tip, at(len, -half)], color, width: width.max(1.0), dash: None });
        }
        "dot" => shape(ring(at(len * 0.4, 0.0), len * 0.4, len * 0.4)),
        "diamond" => shape(vec![tip, at(len * 0.5, half * 0.8), at(len, 0.0), at(len * 0.5, -half * 0.8)]),
        "box" => shape(vec![at(0.0, half * 0.8), at(len * 0.7, half * 0.8), at(len * 0.7, -half * 0.8), at(0.0, -half * 0.8)]),
        "tee" => {
            taken = 0.0;
            out.push(Prim::Path { pts: vec![at(1.0, half), at(1.0, -half)], color, width: width.max(1.0) * 1.8, dash: None });
        }
        _ => shape(vec![tip, at(len, half), at(len, -half)]),
    }
    if matches!(kind.trim_start_matches('o'), "dot") {
        taken = len * 0.8;
    } else if kind.trim_start_matches('o') == "box" {
        taken = len * 0.7;
    }
    // under the shape, so that no gap shows
    shorten(line, (taken - if hollow { 0.0 } else { 0.7 }).max(0.0));
}

fn outline(mut points: Vec<P>, color: Rgba, look: Look) -> Prim {
    // just past the first corner, so that the join there is like the others
    let (a, b) = (points[0], points[1]);
    points.extend([a, along(a, b, (0.5 / (b.0 - a.0).hypot(b.1 - a.1).max(0.5)).min(1.0))]);
    Prim::Path { pts: points, color, width: look.width, dash: look.dash }
}

struct EdgeLook {
    color: Option<Rgba>,
    line: Look,
    lines: Vec<String>,
    /// At the first and the last node.
    near: [Vec<String>; 2],
    heads: [Option<String>; 2],
    scale: f32,
    size: f32,
    text: Rgba,
}

fn edge_look(arrow: bool, attrs: &Attrs, palette: &mut Palette) -> EdgeLook {
    let label = |key: &str| attrs.get(key).map(|l| text::lines(l, "")).filter(|l| l.iter().any(|l| !l.trim().is_empty())).unwrap_or_default();
    let mut lines = label("label");
    if lines.is_empty() {
        lines = label("xlabel");
    }
    let (tail, tip) = match attrs.get("dir").map(|d| d.to_lowercase()).as_deref() {
        Some("both") => (true, true),
        Some("back") => (true, false),
        Some("forward") => (false, true),
        Some("none") => (false, false),
        _ => (false, arrow),
    };
    let head = |on: bool, key: &str| on.then(|| attrs.get(key).cloned().unwrap_or_else(|| "normal".into()));
    EdgeLook {
        color: palette.get(attrs, "color").unwrap_or(Some(palette.theme.text)),
        line: look(attrs, 1.5),
        lines,
        near: [label("taillabel"), label("headlabel")],
        heads: [head(tail, "arrowtail"), head(tip, "arrowhead")],
        scale: number(attrs, "arrowsize").unwrap_or(1.0).clamp(0.3, 4.0),
        size: number(attrs, "fontsize").unwrap_or(FONT - 1.0).clamp(6.0, 48.0),
        text: palette.get(attrs, "fontcolor").flatten().unwrap_or(palette.theme.text),
    }
}

/// The line of each edge from border to border.
fn routes(g: &Graph, at: &Placement, nodes: &[NodeLook]) -> Vec<Vec<P>> {
    let pair = |e: &crate::parse::Edge| (e.from.min(e.to), e.from.max(e.to));
    let mut parallel: HashMap<(usize, usize), usize> = HashMap::new();
    g.edges.iter().for_each(|e| *parallel.entry(pair(e)).or_default() += 1);
    let mut seen: HashMap<(usize, usize), usize> = HashMap::new();
    let mut out = Vec::new();
    for (e, via) in g.edges.iter().zip(&at.via) {
        let k = seen.entry(pair(e)).or_default();
        *k += 1;
        let (k, count) = (*k - 1, parallel[&pair(e)]);
        let (a, b) = (at.nodes[e.from], at.nodes[e.to]);
        if e.from == e.to {
            out.push(own_loop(g, at, nodes, e.from, k));
            continue;
        }
        let mut line = if !via.is_empty() {
            let mut points = vec![a];
            points.extend(via);
            points.push(b);
            smooth(&points)
        } else if count > 1 {
            // the same side for both directions
            let by = (k as f32 - (count - 1) as f32 / 2.0) * 22.0;
            bow(a, b, if e.from < e.to { by } else { -by })
        } else {
            let clear = |line: &[P]| {
                nodes.iter().enumerate().filter(|(n, _)| *n != e.from && *n != e.to).all(|(n, look)| {
                    let c = at.nodes[n];
                    let need = look.half.0.min(look.half.1) + 4.0;
                    // a node on top of an end can't be avoided
                    (c.0 - a.0).hypot(c.1 - a.1) < need || (c.0 - b.0).hypot(c.1 - b.1) < need || line.windows(2).all(|w| distance(c, w[0], w[1]) >= need)
                })
            };
            let straight = vec![a, b];
            // in a large graph there is no time, nor free space, to go around nodes
            if g.nodes.len() * g.edges.len() > 20_000 || clear(&straight) {
                straight
            } else {
                [22.0, 34.0, 48.0, 66.0, 90.0].iter().flat_map(|d| [*d, -*d]).map(|d| bow(a, b, d)).find(|l| clear(l)).unwrap_or(straight)
            }
        };
        leave(&mut line, &nodes[e.from], a);
        line.reverse();
        leave(&mut line, &nodes[e.to], b);
        line.reverse();
        out.push(line);
    }
    out
}

/// An edge from a node to itself, on the side where the node has the most room.
fn own_loop(g: &Graph, at: &Placement, nodes: &[NodeLook], n: usize, k: usize) -> Vec<P> {
    let c = at.nodes[n];
    let mut taken: Vec<f32> = g
        .edges
        .iter()
        .filter(|e| (e.from == n) != (e.to == n))
        .map(|e| at.nodes[if e.from == n { e.to } else { e.from }])
        .map(|p| (p.1 - c.1).atan2(p.0 - c.0))
        .collect();
    taken.sort_by(f32::total_cmp);
    let mut free: Vec<(f32, f32)> = (0..taken.len())
        .map(|k| {
            let next = if k + 1 < taken.len() { taken[k + 1] } else { taken[0] + TAU };
            (next - taken[k], (next + taken[k]) / 2.0)
        })
        .collect();
    let up = -FRAC_PI_2;
    // upwards if there is room, as is usual
    let clear = taken.iter().all(|a| (a - up).rem_euclid(TAU).min((up - a).rem_euclid(TAU)) > 0.75);
    free.sort_by(|a, b| b.0.total_cmp(&a.0));
    let middle = if clear { up } else { free.first().map_or(up, |f| f.1) } + k as f32 * 1.1;
    let look = &nodes[n];
    let r = look.half.0.max(look.half.1);
    let reach = r + 38.0;
    let point = |a: f32, d: f32| (c.0 + d * a.cos(), c.1 + d * a.sin());
    let spread = if r < 10.0 { 0.55 } else { 0.42 };
    let (a, d) = (point(middle - spread, r * 0.5), point(middle + spread, r * 0.5));
    let (b, e) = (point(middle - spread * 1.25, reach), point(middle + spread * 1.25, reach));
    let mut line: Vec<P> = (0..=28)
        .map(|k| k as f32 / 28.0)
        .map(|t| {
            let (x, y, z) = (along(a, b, t), along(b, e, t), along(e, d, t));
            along(along(x, y, t), along(y, z, t), t)
        })
        .collect();
    leave(&mut line, look, c);
    line.reverse();
    leave(&mut line, look, c);
    line.reverse();
    line
}

/// The smallest convex polygon around the points.
fn hull(mut p: Vec<P>) -> Vec<P> {
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let half = |points: &mut dyn Iterator<Item = &P>| {
        let mut out: Vec<P> = Vec::new();
        for q in points {
            while let [.., a, b] = out[..] {
                if (b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0) > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(*q);
        }
        out.pop();
        out
    };
    let mut out = half(&mut p.iter());
    out.extend(half(&mut p.iter().rev()));
    out
}

struct Label {
    lines: Vec<String>,
    size: f32,
    color: Rgba,
    at: P,
    /// Painted behind it, where it lies on a line.
    back: Option<Rgba>,
}

impl Label {
    fn half(&self) -> Half {
        let (w, h) = text_half(&self.lines, self.size);
        (w + 2.0, h)
    }

    fn draw(&self, out: &mut Vec<Prim>) {
        let (w, h) = self.half();
        if let Some(fill) = self.back {
            out.push(Prim::Rect { x: self.at.0 - w, y: self.at.1 - h + 1.0, w: 2.0 * w, h: 2.0 * h - 2.0, fill, stroke: None });
        }
        for (k, line) in self.lines.iter().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let y = self.at.1 - h + k as f32 * self.size * LINE_HEIGHT;
            out.push(Prim::Text { x: self.at.0, y, text: line.clone(), size: self.size, color: self.color, align: Align::Center });
        }
    }
}

/// What labels have to keep clear of.
struct Taken<'a> {
    boxes: Vec<Rect>,
    lines: &'a [Vec<P>],
    /// Large graphs take the first place there is.
    look: bool,
}

impl Taken<'_> {
    /// Adds the label where it covers the least. `own` is the line it belongs on.
    fn put(&mut self, label: &mut Label, places: &[P], own: Option<usize>) -> f32 {
        let half = label.half();
        let cost = |p: &P| {
            let r = Rect::around(*p, half);
            let boxes: f32 = self.boxes.iter().map(|b| b.overlap(&r)).sum();
            let near = Rect::around(*p, (half.0 + 60.0, half.1 + 60.0));
            let lines: f32 = self
                .lines
                .iter()
                .enumerate()
                .filter(|(k, _)| Some(*k) != own)
                .flat_map(|(_, l)| l.windows(2))
                .map(|w| if near.contains(w[0]) || w.len() == 2 { r.cut(w[0], w[1]) * (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1) } else { 0.0 })
                .sum();
            boxes * 2.0 + lines * 6.0
        };
        let mut best = (f32::MAX, places[0]);
        for (k, p) in places.iter().enumerate() {
            // among equals the first
            let c = if self.look { cost(p) + k as f32 * 4.0 } else { 0.0 };
            if c < best.0 {
                best = (c, *p);
            }
            if !self.look {
                break;
            }
        }
        label.at = best.1;
        self.boxes.push(Rect::around(label.at, half));
        best.0
    }
}

fn scene(g: &Graph, at: &Placement, nodes: &[NodeLook], edges: &[EdgeLook], palette: &mut Palette) -> (Vec<Prim>, Rect) {
    let theme = *palette.theme;
    let mut lines = routes(g, at, nodes);
    for (line, look) in lines.iter_mut().zip(edges) {
        if look.line.hidden || line.len() < 2 {
            line.clear();
        }
    }
    let shown = |n: usize| !nodes[n].line.hidden;

    // outlines, the outer ones first
    let mut height = vec![0usize; g.clusters.len()];
    for k in (0..g.clusters.len()).rev() {
        if let Some(p) = g.clusters[k].parent {
            height[p] = height[p].max(height[k] + 1);
        }
    }
    let (mut under, mut hulls, mut back) = (Vec::new(), Vec::new(), vec![theme.background; g.nodes.len()]);
    for (k, c) in g.clusters.iter().enumerate() {
        let grow = OUTLINE + 11.0 * height[k] as f32;
        let points: Vec<P> = c
            .nodes
            .iter()
            .flat_map(|n| {
                // a label beside a node is most often above or below it
                let label = (2.0 * text_half(&nodes[*n].beside, nodes[*n].size).1 - 5.0).max(0.0);
                ring(at.nodes[*n], nodes[*n].half.0 + grow, nodes[*n].half.1 + grow + label)
            })
            .collect();
        let shape = if points.is_empty() { Vec::new() } else { hull(points) };
        let line = look(&c.attrs, 1.2);
        if shape.len() > 2 && !line.hidden {
            let stroke = palette.get(&c.attrs, "pencolor").or_else(|| palette.get(&c.attrs, "color")).unwrap_or(Some(theme.text));
            let fill = match (palette.get(&c.attrs, "fillcolor"), palette.get(&c.attrs, "bgcolor"), has_style(&c.attrs, "filled")) {
                (Some(c), _, true) | (None, Some(c), _) | (Some(_), Some(c), false) => c,
                (None, None, true) => palette.get(&c.attrs, "color").unwrap_or(Some(Rgba(211, 211, 211, 1.0))),
                _ => None,
            };
            if let Some(fill) = fill {
                let fill = color::ground(fill, &theme);
                under.push(Prim::Polygon { pts: shape.clone(), fill });
                c.nodes.iter().for_each(|n| back[*n] = fill);
            }
            if let Some(stroke) = stroke {
                under.push(outline(shape.clone(), stroke, line));
            }
        }
        hulls.push(if line.hidden { Vec::new() } else { shape });
    }

    let mut taken = Taken { boxes: Vec::new(), lines: &lines, look: g.nodes.len() + g.edges.len() <= 400 };
    taken.boxes = (0..g.nodes.len()).filter(|n| shown(*n)).map(|n| Rect::around(at.nodes[n], nodes[n].half)).collect();
    let mut labels = Vec::new();
    for (k, (e, look)) in g.edges.iter().zip(edges).enumerate() {
        let line = &lines[k];
        if line.is_empty() {
            continue;
        }
        let len = length(line);
        let behind = if back[e.from] == back[e.to] { back[e.from] } else { theme.background };
        let mut label = |lines: &Vec<String>, places: Vec<P>, back: Option<Rgba>| {
            if !lines.is_empty() {
                let mut l = Label { lines: lines.clone(), size: look.size, color: look.text, at: places[0], back };
                taken.put(&mut l, &places, Some(k));
                labels.push(l);
            }
        };
        label(&look.lines, [0.5, 0.42, 0.58, 0.34, 0.66, 0.26, 0.74].iter().map(|t| walk(line, len * t)).collect(), Some(behind.alpha(1.0)));
        for (end, near) in look.near.iter().enumerate() {
            let d = 18f32.min(len * 0.3);
            let (p, q) = if end == 0 { (walk(line, d), line[0]) } else { (walk(line, len - d), line[line.len() - 1]) };
            let l = (p.0 - q.0).hypot(p.1 - q.1).max(0.01);
            let half = text_half(near, look.size);
            let side = |s: f32| {
                let (x, y) = (-(p.1 - q.1) / l * s, (p.0 - q.0) / l * s);
                (p.0 + x * (half.0 + 5.0), p.1 + y * (half.1 + 4.0))
            };
            label(near, vec![side(1.0), side(-1.0)], None);
        }
    }
    for (n, look) in nodes.iter().enumerate().filter(|(n, look)| !look.beside.is_empty() && shown(*n)) {
        let mut l = Label { lines: look.beside.clone(), size: look.size - 1.0, color: look.beside_color, at: at.nodes[n], back: None };
        let (c, (w, h), (lw, lh)) = (at.nodes[n], look.half, l.half());
        let (dx, dy) = (w + lw + 3.0, h + lh + 1.5);
        // on the slant the corner of the label is near the border of a round node
        let (sx, sy) = (w * 0.72 + lw + 1.0, h * 0.72 + lh - 1.0);
        let places: Vec<P> = [(0.0, dy), (0.0, -dy), (dx, 0.0), (-dx, 0.0), (sx, sy), (-sx, sy), (sx, -sy), (-sx, -sy)].iter().map(|d| (c.0 + d.0, c.1 + d.1)).collect();
        let covered = taken.put(&mut l, &places, None);
        l.back = (covered > 60.0).then_some(back[n].alpha(0.8));
        labels.push(l);
    }
    for (c, shape) in g.clusters.iter().zip(&hulls).filter(|(_, shape)| !shape.is_empty()) {
        let lines = c.attrs.get("label").map(|l| text::lines(l, "")).unwrap_or_default();
        if lines.iter().all(|l| l.trim().is_empty()) {
            continue;
        }
        let color = palette.get(&c.attrs, "fontcolor").flatten().unwrap_or(theme.text);
        let mut l = Label { lines, size: number(&c.attrs, "fontsize").unwrap_or(FONT).clamp(6.0, 48.0), color, at: shape[0], back: None };
        let half = l.half();
        // in every direction from the middle, just outside
        let m = shape.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / shape.len() as f32, m.1 + p.1 / shape.len() as f32));
        let clear = |p: P| {
            let r = Rect::around(p, (half.0 + 3.0, half.1 + 2.0));
            !inside(shape, p) && (0..shape.len()).all(|k| r.cut(shape[k], shape[(k + 1) % shape.len()]) == 0.0)
        };
        let places: Vec<P> = [12, 0, 4, 8, 14, 10, 13, 11, 2, 6, 15, 9]
            .iter()
            .map(|k| TAU * *k as f32 / 16.0)
            .map(|a| (0..500).map(|k| (m.0 + 4.0 * k as f32 * a.cos(), m.1 + 4.0 * k as f32 * a.sin())).find(|p| clear(*p)).unwrap_or(m))
            .collect();
        taken.put(&mut l, &places, None);
        labels.push(l);
    }

    let mut out = under;
    let mut heads = Vec::new();
    let mut paths = lines.clone();
    for ((line, look), e) in paths.iter_mut().zip(edges).zip(&g.edges) {
        let Some(color) = look.color.filter(|_| !line.is_empty()) else { continue };
        for (end, kind) in look.heads.iter().enumerate() {
            let Some(kind) = kind else { continue };
            let behind = back[if end == 0 { e.from } else { e.to }];
            if end == 1 {
                line.reverse();
            }
            head(line, kind, look.scale, look.line.width, color, behind, &mut heads);
            if end == 1 {
                line.reverse();
            }
        }
        out.push(Prim::Path { pts: std::mem::take(line), color, width: look.line.width, dash: look.line.dash });
    }
    out.extend(heads);
    let mut bounds: Option<Rect> = None;
    let mut cover = |r: Rect| match &mut bounds {
        Some(b) => b.join(&r),
        None => bounds = Some(r),
    };
    for (n, look) in nodes.iter().enumerate() {
        let c = at.nodes[n];
        cover(Rect::around(c, (look.half.0 + 1.0, look.half.1 + 1.0)));
        if look.line.hidden {
            continue;
        }
        if let Some(fill) = look.fill {
            out.push(Prim::Polygon { pts: look.border(c, 0.0), fill });
        }
        if let Some(stroke) = look.stroke.filter(|_| look.line.width > 0.0) {
            for ring in 0..look.rings {
                out.push(outline(look.border(c, -3.5 * ring as f32), stroke, look.line));
            }
        }
        Label { lines: look.inside.clone(), size: look.size, color: look.text, at: c, back: None }.draw(&mut out);
    }
    labels.iter().for_each(|l| l.draw(&mut out));
    labels.iter().for_each(|l| cover(Rect::around(l.at, l.half())));
    lines.iter().chain(&hulls).flatten().for_each(|p| cover(Rect::around(*p, (2.0, 2.0))));

    let mut bounds = bounds.unwrap_or(Rect { x0: 0.0, y0: 0.0, x1: 1.0, y1: 1.0 });
    let title = g.attrs.get("label").map(|l| text::lines(l, "")).filter(|l| l.iter().any(|l| !l.trim().is_empty()));
    if let Some(lines) = title {
        let color = palette.get(&g.attrs, "fontcolor").flatten().unwrap_or(theme.text);
        let mut l = Label { lines, size: number(&g.attrs, "fontsize").unwrap_or(FONT).clamp(6.0, 48.0), color, at: (0.0, 0.0), back: None };
        let half = l.half();
        let top = g.attrs.get("labelloc").is_some_and(|l| l.starts_with('t'));
        l.at = ((bounds.x0 + bounds.x1) / 2.0, if top { bounds.y0 - half.1 - 8.0 } else { bounds.y1 + half.1 + 8.0 });
        l.draw(&mut out);
        bounds.join(&Rect::around(l.at, half));
    }
    (out, bounds)
}

/// Moves the drawing by `by`, then makes it `zoom` times as large.
fn transform(prims: &mut [Prim], by: P, zoom: f32) {
    let f = |p: &mut P| *p = ((p.0 + by.0) * zoom, (p.1 + by.1) * zoom);
    for prim in prims {
        match prim {
            Prim::Rect { x, y, w, h, .. } => {
                (*x, *y) = ((*x + by.0) * zoom, (*y + by.1) * zoom);
                (*w, *h) = (*w * zoom, *h * zoom);
            }
            Prim::Text { x, y, size, .. } => {
                (*x, *y) = ((*x + by.0) * zoom, (*y + by.1) * zoom);
                *size *= zoom;
            }
            Prim::Line { pts, width, .. } => {
                pts.iter_mut().for_each(f);
                *width *= zoom;
            }
            Prim::Path { pts, width, dash, .. } => {
                pts.iter_mut().for_each(f);
                *width *= zoom;
                *dash = dash.map(|(on, off)| (on * zoom, off * zoom));
            }
            Prim::Polygon { pts, .. } => pts.iter_mut().for_each(f),
            Prim::Area { rings, .. } => rings.iter_mut().flatten().for_each(f),
        }
    }
}

/// How far the positions can shrink before nodes come too close.
fn slack(at: &[P], nodes: &[NodeLook]) -> f32 {
    let mut least: f32 = 0.4;
    for (i, a) in at.iter().enumerate() {
        for (j, b) in at.iter().enumerate().skip(i + 1) {
            let (dx, dy) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
            let (w, h) = (nodes[i].half.0 + nodes[j].half.0 + 12.0, nodes[i].half.1 + nodes[j].half.1 + 12.0);
            least = least.max((w / dx.max(0.01)).min(h / dy.max(0.01)));
        }
    }
    least
}

/// Draws the graph at most `width` wide.
pub fn figure(g: &Graph, width: f32, theme: &Colors) -> Figure {
    let mut palette = Palette { theme, errors: BTreeSet::new() };
    let nodes: Vec<NodeLook> = g.nodes.iter().map(|n| node_look(&n.id, &n.attrs, &mut palette)).collect();
    let edges: Vec<EdgeLook> = g.edges.iter().map(|e| edge_look(e.arrow, &e.attrs, &mut palette)).collect();
    let half: Vec<Half> = nodes.iter().map(|n| n.half).collect();
    let labels: Vec<f32> = edges.iter().map(|e| 2.0 * text_half(&e.lines, e.size).0).collect();
    let mut at = place(g, &half, &labels, width);
    let (mut prims, mut bounds) = scene(g, &at, &nodes, &edges, &mut palette);
    let size = |b: &Rect| (b.x1 - b.x0 + 2.0 * MARGIN, b.y1 - b.y0 + 2.0 * MARGIN);
    let (w, h) = size(&bounds);
    let mut fit = (width / w).min(MAX_HEIGHT / h);
    // first the nodes move closer, then everything gets smaller
    if fit < 1.0 {
        let closer = (fit * 0.97).max(slack(&at.nodes, &nodes));
        if closer < 1.0 {
            for p in at.nodes.iter_mut().chain(at.via.iter_mut().flatten()) {
                *p = (p.0 * closer, p.1 * closer);
            }
            (prims, bounds) = scene(g, &at, &nodes, &edges, &mut palette);
        }
        let (w, h) = size(&bounds);
        fit = (width / w).min(MAX_HEIGHT / h).min(1.0);
    } else {
        fit = 1.0;
    }
    transform(&mut prims, (MARGIN - bounds.x0, MARGIN - bounds.y0), fit);
    let (w, h) = size(&bounds);
    let errors = g.errors.iter().cloned().chain(palette.errors).collect();
    Figure { width: (w * fit).clamp(1.0, width), height: (h * fit).max(1.0), prims, frame: false, errors }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    const THEME: Colors = Colors { text: Rgba(30, 30, 30, 1.0), muted: Rgba(90, 90, 90, 1.0), line: Rgba(200, 200, 200, 1.0), background: Rgba(250, 250, 250, 1.0) };
    const RED: Rgba = Rgba(255, 0, 0, 1.0);

    fn draw(code: &str) -> Figure {
        let f = figure(&parse(code).unwrap(), 600.0, &THEME);
        assert!(f.width <= 600.0 && f.height <= MAX_HEIGHT + 0.1, "{} x {}", f.width, f.height);
        let ok = |p: &P| (-1.0..=f.width + 1.0).contains(&p.0) && (-1.0..=f.height + 1.0).contains(&p.1);
        for p in &f.prims {
            match p {
                Prim::Path { pts, .. } | Prim::Polygon { pts, .. } => assert!(pts.iter().all(ok), "outside: {p:?}"),
                Prim::Text { x, y, .. } => assert!(ok(&(*x, *y)), "outside: {p:?}"),
                _ => {}
            }
        }
        f
    }

    fn texts(f: &Figure) -> Vec<&str> {
        f.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect()
    }

    /// The lines of edges: paths that don't end where they start.
    fn lines(f: &Figure) -> Vec<(&Vec<P>, Rgba, bool)> {
        f.prims.iter().filter_map(|p| if let Prim::Path { pts, color, dash, .. } = p { Some((pts, *color, dash.is_some())) } else { None }).filter(|(p, ..)| p[0] != p[p.len() - 2] || p.len() == 2).collect()
    }

    fn fills(f: &Figure, color: Rgba) -> usize {
        f.prims.iter().filter(|p| matches!(p, Prim::Polygon { fill, .. } if *fill == color)).count()
    }

    #[test]
    fn a_cut_between_two_outlined_sets() {
        let f = draw(
            "graph { node [shape=point]; a [pos=\"0,2\"]; g [pos=\"2,2\", color=green]; b [pos=\"0,0\"]; c [pos=\"2,0\"]; p [pos=\"2,4\"]; q [pos=\"4,2\"]
             edge [style=dashed]; a -- {g b c}; b -- c; g -- c; p -- q; edge [style=solid, color=red]; a -- p; g -- q; c -- q
             subgraph cluster_1 { label=X_1; a; b; c; g } subgraph cluster_2 { label=X_2; p; q } label=\"A cut of size 3\" }",
        );
        let l = lines(&f);
        assert_eq!((l.iter().filter(|l| l.2).count(), l.iter().filter(|l| l.1 == RED && !l.2).count(), l.len()), (6, 3, 9));
        assert_eq!((fills(&f, THEME.text), fills(&f, Rgba(0, 255, 0, 1.0))), (5, 1));
        assert_eq!(texts(&f), ["X₁", "X₂", "A cut of size 3"]);
    }

    #[test]
    fn labels_inside_and_beside_nodes_and_on_edges() {
        let f = draw("graph { a [xlabel=\"1/3\", style=filled, fillcolor=\"#009900\"]; b [xlabel=\"1/4\"]; a -- b [label=7]; c [label=\"\"]; b -- c }");
        assert_eq!(texts(&f), ["a", "b", "7", "1/3", "1/4"]);
        let at = |t: &str| f.prims.iter().find_map(|p| if let Prim::Text { x, y, text, .. } = p { (text == t).then_some((*x, *y)) } else { None }).unwrap();
        assert!((at("1/3").1 - at("a").1).abs() > 17.0 || (at("1/3").0 - at("a").0).abs() > 17.0, "beside, not inside");
        assert!(at("7").0 > at("a").0 && at("7").0 < at("b").0);
    }

    #[test]
    fn arrows_follow_the_graph_and_dir() {
        let heads = |code: &str| fills(&draw(code), RED);
        assert_eq!(heads("graph { a -- b [color=red] }"), 0);
        assert_eq!(heads("graph { a -- b [color=red, dir=both] }"), 2);
        assert_eq!(heads("digraph { edge [color=red]; a -> b; b -> a; b -> b }"), 3);
        assert_eq!(heads("digraph { a -> b [color=red, dir=none] }"), 0);
        // both directions are told apart
        let f = draw("digraph { a -> b; b -> a }");
        let l = lines(&f);
        assert!(l.len() == 2 && l.iter().all(|l| l.0.len() > 2), "curved");
    }

    #[test]
    fn edges_go_around_nodes_and_stop_at_them() {
        let f = draw("graph { a [pos=\"0,0\"]; b [pos=\"1,0\"]; c [pos=\"2,0\"]; a -- b -- c; a -- c [color=red] }");
        let l = lines(&f);
        assert_eq!(l.iter().map(|l| l.0.len() > 2).collect::<Vec<_>>(), [false, false, true]);
        let (first, second) = (l[0].0, l[1].0);
        assert!((second[0].0 - first[1].0 - NODE).abs() < 2.0, "the gap is the node: {first:?} {second:?}");
    }

    #[test]
    fn hidden_parts_and_mistakes() {
        let f = draw("graph { a -- b [style=invis]; c [style=invis]; b -- d [color=nocolour] }");
        assert_eq!((texts(&f), lines(&f).len()), (vec!["a", "b", "d"], 1));
        assert_eq!(f.errors, ["Unknown colour \"nocolour\""]);
    }

    #[test]
    fn every_shape_and_arrow_draws() {
        for shape in ["box", "square", "ellipse", "circle", "doublecircle", "diamond", "triangle", "invtriangle", "pentagon", "hexagon", "octagon", "plaintext", "point", "star"] {
            for more in ["", ", label=\"\"", ", label=\"a longer label\\nin two lines\"", ", width=0.01, fixedsize=true", ", width=9, height=9", ", style=\"filled,rounded,dashed\", peripheries=3, fontsize=900, penwidth=99"] {
                draw(&format!("digraph {{ a [shape={shape}{more}]; a -> b; a -> a; b -> a }}"));
            }
        }
        for head in ["normal", "vee", "none", "dot", "odot", "diamond", "empty", "tee", "box", "crow"] {
            draw(&format!("digraph {{ a -> b [arrowhead={head}, arrowtail={head}, dir=both, taillabel=x, headlabel=y] }}"));
        }
        // nodes in one place, and none far from the others
        draw("graph { a [pos=\"1,1\"]; b [pos=\"1,1\"]; c [pos=\"1,1.00001\"]; d [pos=\"90000,1\"]; a -- b -- c -- d }");
    }

    #[test]
    fn wide_graphs_fit() {
        let chain: String = (0..60).map(|i| format!("n{i} -> n{}; ", i + 1)).collect();
        draw(&format!("digraph {{ rankdir=LR; {chain} }}"));
        draw(&format!("digraph {{ {chain} }}"));
    }
}
