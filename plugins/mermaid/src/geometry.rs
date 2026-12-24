//! Curves as polylines, and what is left of them inside a clip.

use std::f64::consts::{PI, TAU};

use merman::draw_list::{DrawBox, DrawGroupTransform, DrawPathCommand};

pub type Point = [f64; 2];

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn between(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Collects the parts of a path as polylines, each with whether it is closed.
pub struct Outline {
    parts: Vec<(Vec<Point>, bool)>,
    current: Vec<Point>,
    /// How far a polyline may be from the curve.
    tolerance: f64,
}

impl Outline {
    pub fn new(tolerance: f64) -> Self {
        Self { parts: Vec::new(), current: Vec::new(), tolerance }
    }

    pub fn finish(mut self) -> Vec<(Vec<Point>, bool)> {
        self.end(false);
        self.parts
    }

    fn end(&mut self, closed: bool) {
        let part = std::mem::take(&mut self.current);
        if part.len() > 1 {
            self.parts.push((part, closed));
        }
    }

    fn last(&self) -> Point {
        self.current.last().copied().unwrap_or_default()
    }

    /// The number of lines for a curve whose control points deviate this much from a straight line.
    fn steps(&self, deviation: f64) -> usize {
        ((deviation / self.tolerance).sqrt().ceil()).clamp(1.0, 64.0) as usize
    }

    pub fn move_to(&mut self, p: Point) {
        self.end(false);
        self.current.push(p);
    }

    pub fn line_to(&mut self, p: Point) {
        self.current.push(p);
    }

    pub fn quad_to(&mut self, c: Point, end: Point) {
        let a = self.last();
        self.cubic_to(between(a, c, 2.0 / 3.0), between(end, c, 2.0 / 3.0), end);
    }

    pub fn cubic_to(&mut self, c1: Point, c2: Point, end: Point) {
        let a = self.last();
        let bend = |p: Point, q: Point, r: Point| (p[0] - 2.0 * q[0] + r[0]).hypot(p[1] - 2.0 * q[1] + r[1]);
        let n = self.steps(0.75 * bend(a, c1, c2).max(bend(c1, c2, end)));
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let (ab, bc, cd) = (between(a, c1, t), between(c1, c2, t), between(c2, end, t));
            self.current.push(between(between(ab, bc, t), between(bc, cd, t), t));
        }
    }

    /// An arc in the endpoint form of SVG.
    fn arc_to(&mut self, radii: [f64; 2], rotation: f64, large: bool, clockwise: bool, end: Point) {
        let start = self.last();
        let (mut rx, mut ry) = (radii[0].abs(), radii[1].abs());
        if rx < 1e-6 || ry < 1e-6 || distance(start, end) < 1e-9 {
            return self.line_to(end);
        }
        let (sin, cos) = rotation.to_radians().sin_cos();
        let (dx, dy) = ((start[0] - end[0]) / 2.0, (start[1] - end[1]) / 2.0);
        let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
        // radii too small to reach the end grow until they do
        let reach = (x / rx).powi(2) + (y / ry).powi(2);
        if reach > 1.0 {
            rx *= reach.sqrt();
            ry *= reach.sqrt();
        }
        let under = (rx * y).powi(2) + (ry * x).powi(2);
        let k = (((rx * ry).powi(2) - under) / under).max(0.0).sqrt() * if large == clockwise { -1.0 } else { 1.0 };
        let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
        let centre = [cos * cx - sin * cy + (start[0] + end[0]) / 2.0, sin * cx + cos * cy + (start[1] + end[1]) / 2.0];
        let from = ((y - cy) / ry).atan2((x - cx) / rx);
        let mut sweep = ((-y - cy) / ry).atan2((-x - cx) / rx) - from;
        if clockwise && sweep < 0.0 {
            sweep += TAU;
        } else if !clockwise && sweep > 0.0 {
            sweep -= TAU;
        }
        let n = self.steps(rx.max(ry) * sweep * sweep / 8.0).max((sweep.abs() / (PI / 4.0)).ceil() as usize);
        for i in 1..n {
            let (s, c) = (from + sweep * i as f64 / n as f64).sin_cos();
            self.current.push([centre[0] + cos * rx * c - sin * ry * s, centre[1] + sin * rx * c + cos * ry * s]);
        }
        self.current.push(end);
    }

    pub fn close(&mut self) {
        let first = self.current.first().copied();
        self.end(true);
        // the next part starts here if it doesn't say where
        self.current.extend(first);
    }

    pub fn commands(&mut self, commands: &[DrawPathCommand]) {
        for command in commands {
            match *command {
                DrawPathCommand::MoveTo { end } => self.move_to(end),
                DrawPathCommand::LineTo { end } => self.line_to(end),
                DrawPathCommand::QuadTo { control, end } => self.quad_to(control, end),
                DrawPathCommand::CubicTo { control1, control2, end } => self.cubic_to(control1, control2, end),
                DrawPathCommand::ArcTo { radii, x_axis_rotation_deg, large_arc, clockwise, end } => self.arc_to(radii, x_axis_rotation_deg, large_arc, clockwise, end),
                DrawPathCommand::Close => self.close(),
            }
        }
    }

    pub fn ellipse(&mut self, [x, y]: Point, [rx, ry]: [f64; 2]) {
        self.move_to([x + rx, y]);
        self.arc_to([rx, ry], 0.0, false, true, [x - rx, y]);
        self.arc_to([rx, ry], 0.0, false, true, [x + rx, y]);
        self.close();
    }

    pub fn rect(&mut self, b: &DrawBox, radius: f64) {
        let r = radius.clamp(0.0, b.width.min(b.height) / 2.0);
        let (x0, y0, x1, y1) = (b.x, b.y, b.x + b.width, b.y + b.height);
        self.move_to([x0 + r, y0]);
        for (corner, end) in [([x1 - r, y0], [x1, y0 + r]), ([x1, y1 - r], [x1 - r, y1]), ([x0 + r, y1], [x0, y1 - r]), ([x0, y0 + r], [x0 + r, y0])] {
            self.line_to(corner);
            if r > 0.0 {
                self.arc_to([r, r], 0.0, false, true, end);
            }
        }
        self.close();
    }
}

#[derive(Clone, Copy)]
pub struct Transform(pub DrawGroupTransform);

impl Transform {
    pub const NONE: Transform = Transform(DrawGroupTransform { columns: [[1.0, 0.0], [0.0, 1.0]], translation: [0.0, 0.0] });

    pub fn apply(&self, [x, y]: Point) -> Point {
        let DrawGroupTransform { columns: [a, b], translation: t } = self.0;
        [a[0] * x + b[0] * y + t[0], a[1] * x + b[1] * y + t[1]]
    }

    fn determinant(&self) -> f64 {
        let [a, b] = self.0.columns;
        a[0] * b[1] - a[1] * b[0]
    }

    /// How much larger things get.
    pub fn scale(&self) -> f64 {
        self.determinant().abs().sqrt()
    }

    /// Text stays horizontal and upright.
    pub fn is_level(&self) -> bool {
        let [a, b] = self.0.columns;
        a[1].abs() < 1e-3 && b[0].abs() < 1e-3 && a[0] > 0.0 && b[1] > 0.0
    }

    fn inverse(&self, p: Point) -> Option<Point> {
        let d = self.determinant();
        let ([a, b], t) = (self.0.columns, self.0.translation);
        let (x, y) = (p[0] - t[0], p[1] - t[1]);
        (d.abs() > 1e-12).then(|| [(b[1] * x - b[0] * y) / d, (a[0] * y - a[1] * x) / d])
    }
}

/// A region that shapes are drawn in, or left out of.
pub enum Clip {
    Rect(DrawBox, f64, Transform),
    OutsideRect(DrawBox),
    OutsideCircle(Point, f64),
}

impl Clip {
    fn has(&self, p: Point) -> bool {
        match self {
            Clip::Rect(b, radius, transform) => transform.inverse(p).is_some_and(|p| {
                let r = radius.clamp(0.0, b.width.min(b.height) / 2.0);
                let from_centre = [(p[0] - b.x - b.width / 2.0).abs(), (p[1] - b.y - b.height / 2.0).abs()];
                let (dx, dy) = (from_centre[0] - b.width / 2.0 + r, from_centre[1] - b.height / 2.0 + r);
                dx.max(0.0).hypot(dy.max(0.0)) <= r + 1e-6 && dx <= r + 1e-6 && dy <= r + 1e-6
            }),
            Clip::OutsideRect(b) => !(b.x..b.x + b.width).contains(&p[0]) || !(b.y..b.y + b.height).contains(&p[1]),
            Clip::OutsideCircle(c, r) => distance(*c, p) >= *r,
        }
    }

    pub fn all_have(clips: &[Clip], p: Point) -> bool {
        clips.iter().all(|c| c.has(p))
    }
}

/// The pieces of a polyline inside every clip.
pub fn clip_line(line: &[Point], clips: &[Clip]) -> Vec<Vec<Point>> {
    /// Nothing smaller than this is cut out.
    const STEP: f64 = 1.5;
    if clips.is_empty() {
        return vec![line.to_vec()];
    }
    let has = |p| Clip::all_have(clips, p);
    let mut out = Vec::new();
    let mut piece = Vec::new();
    let mut inside = has(line[0]);
    if inside {
        piece.push(line[0]);
    }
    for w in line.windows(2) {
        let n = (distance(w[0], w[1]) / STEP).ceil().clamp(1.0, 4000.0) as usize;
        for i in 1..=n {
            let (t0, t1) = ((i - 1) as f64 / n as f64, i as f64 / n as f64);
            if has(between(w[0], w[1], t1)) != inside {
                let (mut a, mut b) = (t0, t1);
                for _ in 0..12 {
                    let m = (a + b) / 2.0;
                    if has(between(w[0], w[1], m)) == inside {
                        a = m;
                    } else {
                        b = m;
                    }
                }
                piece.push(between(w[0], w[1], (a + b) / 2.0));
                if inside {
                    out.push(std::mem::take(&mut piece));
                }
                inside = !inside;
            }
        }
        if inside {
            piece.push(w[1]);
        }
    }
    if piece.len() > 1 {
        out.push(piece);
    }
    out
}

/// A closed ring inside the rectangles among the clips, whose corners count as square. The other
/// clips only cut lines.
pub fn clip_ring(ring: &[Point], clips: &[Clip]) -> Vec<Point> {
    let mut ring = ring.to_vec();
    for clip in clips {
        let Clip::Rect(b, _, transform) = clip else { continue };
        let mut corners = [[b.x, b.y], [b.x + b.width, b.y], [b.x + b.width, b.y + b.height], [b.x, b.y + b.height]].map(|p| transform.apply(p));
        if transform.determinant() < 0.0 {
            corners.reverse();
        }
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let side = |p: Point| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
            let mut kept = Vec::with_capacity(ring.len() + 2);
            for (k, p) in ring.iter().enumerate() {
                let before = ring[(k + ring.len() - 1) % ring.len()];
                let (s0, s1) = (side(before), side(*p));
                if (s0 >= 0.0) != (s1 >= 0.0) {
                    kept.push(between(before, *p, s0 / (s0 - s1)));
                }
                if s1 >= 0.0 {
                    kept.push(*p);
                }
            }
            ring = kept;
        }
    }
    ring
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: DrawBox = DrawBox { x: 0.0, y: 0.0, width: 10.0, height: 10.0 };

    #[test]
    fn arcs_stay_on_their_circle() {
        let mut o = Outline::new(0.05);
        o.ellipse([3.0, 4.0], [10.0, 10.0]);
        let parts = o.finish();
        assert_eq!(parts.len(), 1);
        assert!(parts[0].1 && parts[0].0.iter().all(|p| (distance(*p, [3.0, 4.0]) - 10.0).abs() < 1e-6));
        // a quarter, either way around
        for (large, clockwise, middle) in [(false, true, [7.071, -7.071]), (true, false, [-7.071, 7.071])] {
            let mut o = Outline::new(0.001);
            o.move_to([0.0, -10.0]);
            o.arc_to([10.0, 10.0], 0.0, large, clockwise, [10.0, 0.0]);
            let line = &o.finish()[0].0;
            assert!(line.iter().any(|p| distance(*p, middle) < 1.0), "{large} {clockwise}");
        }
    }

    #[test]
    fn lines_are_cut_at_clips() {
        let line = [[-5.0, 5.0], [15.0, 5.0]];
        let inside = clip_line(&line, &[Clip::Rect(BOX, 0.0, Transform::NONE)]);
        assert_eq!(inside.len(), 1);
        assert!((inside[0][0][0]).abs() < 0.01 && (inside[0][1][0] - 10.0).abs() < 0.01);
        let around = clip_line(&line, &[Clip::OutsideRect(BOX)]);
        assert_eq!(around.len(), 2);
        assert!((around[0][1][0]).abs() < 0.01 && (around[1][0][0] - 10.0).abs() < 0.01);
        let hole = clip_line(&line, &[Clip::OutsideCircle([5.0, 5.0], 2.0)]);
        assert!(hole.len() == 2 && (hole[0][1][0] - 3.0).abs() < 0.01);
        assert!(clip_line(&line, &[Clip::Rect(DrawBox { y: 50.0, ..BOX }, 0.0, Transform::NONE)]).is_empty());
        // a rounded corner is outside
        assert!(!Clip::Rect(BOX, 5.0, Transform::NONE).has([0.5, 0.5]) && Clip::Rect(BOX, 0.0, Transform::NONE).has([0.5, 0.5]));
    }

    #[test]
    fn rings_are_cut_at_rectangles() {
        let ring = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
        for columns in [[[1.0, 0.0], [0.0, 1.0]], [[0.0, 1.0], [1.0, 0.0]]] {
            let cut = clip_ring(&ring, &[Clip::Rect(BOX, 0.0, Transform(DrawGroupTransform { columns, translation: [0.0, 0.0] }))]);
            assert_eq!(cut.len(), 4);
            assert!(cut.iter().all(|p| p.iter().all(|v| (-1e-9..=5.0).contains(v))), "{cut:?}");
        }
    }
}
