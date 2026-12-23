//! Turns expressions into screen geometry: adaptive sampling for `y=f(x)` / `x=g(y)`, marching
//! squares for implicit curves and shaded inequalities. All output is in pixels, origin top
//! left, clipped to the plot.

use std::collections::HashMap;

/// Data ↔ screen mapping, linear or logarithmic per axis.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
    pub top: f64,
    pub w: f64,
    pub h: f64,
    pub x_log: bool,
    pub y_log: bool,
}

fn fwd(v: f64, log: bool) -> f64 {
    if log {
        v.log10()
    } else {
        v
    }
}

fn back(v: f64, log: bool) -> f64 {
    if log {
        10f64.powf(v)
    } else {
        v
    }
}

impl View {
    pub fn sx(&self, x: f64) -> f64 {
        let (l, r) = (fwd(self.left, self.x_log), fwd(self.right, self.x_log));
        (fwd(x, self.x_log) - l) / (r - l) * self.w
    }
    pub fn sy(&self, y: f64) -> f64 {
        let (b, t) = (fwd(self.bottom, self.y_log), fwd(self.top, self.y_log));
        (t - fwd(y, self.y_log)) / (t - b) * self.h
    }
    pub fn dx(&self, u: f64) -> f64 {
        let (l, r) = (fwd(self.left, self.x_log), fwd(self.right, self.x_log));
        back(l + u / self.w * (r - l), self.x_log)
    }
    pub fn dy(&self, v: f64) -> f64 {
        let (b, t) = (fwd(self.bottom, self.y_log), fwd(self.top, self.y_log));
        back(t - v / self.h * (t - b), self.y_log)
    }
}

pub type Pt = (f64, f64);

/// How far past the edges curves are kept, so line caps don't show at the border.
const PAD: f64 = 4.0;
/// Initial spacing of samples along a curve, in pixels; refined where the curve bends.
const STEP: f64 = 2.0;
const MAX_DEPTH: u32 = 9;
/// Marching-squares cell size in pixels.
pub const CELL: f64 = 3.0;

/// Samples `v = f(u)` in screen space (`u` along the sampled axis). `valid(u, v)` says whether
/// a sample is kept (restrictions, domain). Returns polylines in (u, v).
fn sample_fn(f: &dyn Fn(f64) -> f64, valid: &dyn Fn(f64, f64) -> bool, len: f64, span: f64) -> Vec<Vec<Pt>> {
    #[derive(Clone, Copy)]
    struct S {
        u: f64,
        v: f64,
        ok: bool,
    }
    let at = |u: f64| {
        let v = f(u);
        S { u, v, ok: v.is_finite() && valid(u, v) }
    };
    let off = |s: &S| s.v < -span || s.v > 2.0 * span;
    let mut out: Vec<Vec<Pt>> = Vec::new();
    let mut cur: Vec<Pt> = Vec::new();
    let flush = |cur: &mut Vec<Pt>, out: &mut Vec<Vec<Pt>>| {
        if cur.len() > 1 {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    // depth-first refinement, emitting samples left to right
    fn refine(a: S, b: S, depth: u32, at: &dyn Fn(f64) -> S, off: &dyn Fn(&S) -> bool, emit: &mut dyn FnMut(S, S, bool)) {
        let m = at((a.u + b.u) / 2.0);
        let needs = depth < MAX_DEPTH
            && if a.ok != b.ok || a.ok != m.ok {
                true
            } else if !a.ok {
                false
            } else if off(&a) && off(&b) && off(&m) && (a.v < 0.0) == (b.v < 0.0) {
                false
            } else {
                (m.v - (a.v + b.v) / 2.0).abs() > 0.3
            };
        if needs {
            refine(a, m, depth + 1, at, off, emit);
            refine(m, b, depth + 1, at, off, emit);
        } else {
            emit(a, b, depth >= MAX_DEPTH);
        }
    }
    let n = (len / STEP).ceil().max(1.0) as usize;
    let mut prev = at(-PAD);
    if prev.ok {
        cur.push((prev.u, prev.v));
    }
    for i in 1..=n {
        let next = at(-PAD + (len + 2.0 * PAD) * i as f64 / n as f64);
        refine(prev, next, 0, &at, &off, &mut |a, b, deepest| {
            // a jump that survives the deepest refinement is a discontinuity, not a steep curve
            let same_side_off = off(&a) && off(&b) && (a.v < 0.0) == (b.v < 0.0);
            let jump = deepest && a.ok && b.ok && (b.v - a.v).abs() > 3.0 && !same_side_off;
            if !b.ok || jump {
                flush(&mut cur, &mut out);
            }
            if b.ok {
                if cur.is_empty() && a.ok && !jump {
                    cur.push((a.u, a.v));
                }
                cur.push((b.u, b.v));
            }
        });
        prev = next;
    }
    flush(&mut cur, &mut out);
    out
}

/// `y = f(x)` (in data units) as screen polylines.
pub fn explicit_y(view: &View, f: &dyn Fn(f64) -> f64, keep: &dyn Fn(f64, f64) -> bool) -> Vec<Vec<Pt>> {
    let g = |u: f64| view.sy(f(view.dx(u)));
    let ok = |u: f64, v: f64| keep(view.dx(u), view.dy(v));
    clip_all(sample_fn(&g, &ok, view.w, view.h), view)
}

/// `x = g(y)` (in data units) as screen polylines.
pub fn explicit_x(view: &View, g: &dyn Fn(f64) -> f64, keep: &dyn Fn(f64, f64) -> bool) -> Vec<Vec<Pt>> {
    let f = |v: f64| view.sx(g(view.dy(v)));
    let ok = |v: f64, u: f64| keep(view.dx(u), view.dy(v));
    let lines = sample_fn(&f, &ok, view.h, view.w).into_iter().map(|l| l.into_iter().map(|(v, u)| (u, v)).collect()).collect();
    clip_all(lines, view)
}

fn clip_all(lines: Vec<Vec<Pt>>, view: &View) -> Vec<Vec<Pt>> {
    lines.iter().flat_map(|l| clip_polyline(l, -PAD, -PAD, view.w + PAD, view.h + PAD)).filter(|l| l.len() > 1).collect()
}

/// Splits a polyline into the parts inside a rectangle (Liang–Barsky per segment).
pub fn clip_polyline(pts: &[Pt], x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec<Pt>> {
    let mut out: Vec<Vec<Pt>> = Vec::new();
    let mut cur: Vec<Pt> = Vec::new();
    for w in pts.windows(2) {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        let mut inside = true;
        for (p, q) in [(-dx, ax - x0), (dx, x1 - ax), (-dy, ay - y0), (dy, y1 - ay)] {
            if p == 0.0 {
                if q < 0.0 {
                    inside = false;
                    break;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
            }
        }
        if !inside || t0 > t1 {
            if cur.len() > 1 {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
            continue;
        }
        let a = (ax + t0 * dx, ay + t0 * dy);
        let b = (ax + t1 * dx, ay + t1 * dy);
        if cur.is_empty() || t0 > 0.0 {
            if cur.len() > 1 {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
            cur.push(a);
        }
        cur.push(b);
        if t1 < 1.0 {
            out.push(std::mem::take(&mut cur));
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

/// Values of a function of data (x, y) at the nodes of a grid of `CELL`-pixel cells.
struct Grid {
    nx: usize,
    ny: usize,
    /// Screen positions of the node columns and rows.
    us: Vec<f64>,
    vs: Vec<f64>,
    val: Vec<f64>,
}

impl Grid {
    /// `ring`: one extra node on every side, at the plot's edge, with a negative value, so
    /// every region's contour closes along the border.
    fn new(view: &View, f: &dyn Fn(f64, f64) -> f64, ring: bool) -> Grid {
        let cx = (view.w / CELL).ceil().max(1.0) as usize;
        let cy = (view.h / CELL).ceil().max(1.0) as usize;
        let mut us: Vec<f64> = (0..=cx).map(|i| view.w * i as f64 / cx as f64).collect();
        let mut vs: Vec<f64> = (0..=cy).map(|j| view.h * j as f64 / cy as f64).collect();
        if ring {
            us.insert(0, 0.0);
            us.push(view.w);
            vs.insert(0, 0.0);
            vs.push(view.h);
        }
        let (nx, ny) = (us.len(), vs.len());
        let xs: Vec<f64> = us.iter().map(|u| view.dx(*u)).collect();
        let ys: Vec<f64> = vs.iter().map(|v| view.dy(*v)).collect();
        let mut val = Vec::with_capacity(nx * ny);
        for j in 0..ny {
            for i in 0..nx {
                let edge = ring && (i == 0 || j == 0 || i == nx - 1 || j == ny - 1);
                val.push(if edge { -1.0 } else { f(xs[i], ys[j]) });
            }
        }
        Grid { nx, ny, us, vs, val }
    }

    fn v(&self, i: usize, j: usize) -> f64 {
        self.val[j * self.nx + i]
    }
}

/// Edge of the grid: (i, j, 0) joins node (i, j) to (i+1, j); (i, j, 1) joins it to (i, j+1).
type Edge = (usize, usize, u8);

/// The zero contour of `f` as chains of screen points. `exact` re-evaluates the function at
/// each crossing and drops crossings that are really poles (a sign change through ±∞);
/// `keep` filters segments (restrictions). With `ring`, chains are closed loops around the
/// region `f > 0`.
fn contour(view: &View, f: &dyn Fn(f64, f64) -> f64, ring: bool, exact: bool, keep: &dyn Fn(f64, f64) -> bool) -> Vec<Vec<Pt>> {
    let g = Grid::new(view, f, ring);
    let inside = |v: f64| v > 0.0;
    let mut point: HashMap<Edge, Option<Pt>> = HashMap::new();
    let mut cross = |e: Edge| -> Option<Pt> {
        *point.entry(e).or_insert_with(|| {
            let (i, j, d) = e;
            let (i2, j2) = if d == 0 { (i + 1, j) } else { (i, j + 1) };
            let (a, b) = (g.v(i, j), g.v(i2, j2));
            let t = if a.is_finite() && b.is_finite() && a != b { a / (a - b) } else { 0.5 };
            let t = t.clamp(0.0, 1.0);
            let p = (g.us[i] + t * (g.us[i2] - g.us[i]), g.vs[j] + t * (g.vs[j2] - g.vs[j]));
            if exact {
                let at = f(view.dx(p.0), view.dy(p.1)).abs();
                if !(at <= a.abs().max(b.abs())) {
                    return None;
                }
            }
            Some(p)
        })
    };
    let mut segs: Vec<(Edge, Edge)> = Vec::new();
    for j in 0..g.ny - 1 {
        for i in 0..g.nx - 1 {
            let c = [g.v(i, j), g.v(i + 1, j), g.v(i + 1, j + 1), g.v(i, j + 1)];
            let ins = c.map(inside);
            if ins == [ins[0]; 4] {
                continue;
            }
            let edges: [Edge; 4] = [(i, j, 0), (i + 1, j, 1), (i, j + 1, 0), (i, j, 1)];
            let crossing: Vec<usize> = (0..4).filter(|&k| ins[k] != ins[(k + 1) % 4]).collect();
            let pairs: Vec<(usize, usize)> = match crossing.len() {
                2 => vec![(crossing[0], crossing[1])],
                4 => {
                    let centre_in = inside(c.iter().sum::<f64>() / 4.0);
                    // corners 0 and 2 inside together, or 1 and 3
                    if ins[0] == centre_in {
                        vec![(3, 0), (1, 2)]
                    } else {
                        vec![(0, 1), (2, 3)]
                    }
                }
                _ => continue,
            };
            for (a, b) in pairs {
                segs.push((edges[a], edges[b]));
            }
        }
    }
    let mut pts: Vec<(Pt, Pt, Edge, Edge)> = Vec::new();
    for (a, b) in segs {
        if let (Some(pa), Some(pb)) = (cross(a), cross(b)) {
            let m = ((pa.0 + pb.0) / 2.0, (pa.1 + pb.1) / 2.0);
            if keep(view.dx(m.0), view.dy(m.1)) {
                pts.push((pa, pb, a, b));
            }
        }
    }
    link(pts)
}

/// Joins segments that share an edge into chains (open chains first from their ends).
fn link(segs: Vec<(Pt, Pt, Edge, Edge)>) -> Vec<Vec<Pt>> {
    let mut by_edge: HashMap<Edge, Vec<usize>> = HashMap::new();
    for (k, s) in segs.iter().enumerate() {
        by_edge.entry(s.2).or_default().push(k);
        by_edge.entry(s.3).or_default().push(k);
    }
    let mut used = vec![false; segs.len()];
    let mut chains = Vec::new();
    let walk = |start: usize, from: Edge, used: &mut Vec<bool>| -> Vec<Pt> {
        let (mut k, mut at) = (start, from);
        let s = &segs[k];
        let mut chain = vec![if s.2 == at { s.0 } else { s.1 }];
        loop {
            used[k] = true;
            let s = &segs[k];
            let (next_pt, next_edge) = if s.2 == at { (s.1, s.3) } else { (s.0, s.2) };
            chain.push(next_pt);
            at = next_edge;
            match by_edge[&at].iter().find(|&&n| !used[n]) {
                Some(&n) => k = n,
                None => return chain,
            }
        }
    };
    let ends: Vec<(usize, Edge)> = by_edge.iter().filter(|(_, v)| v.len() == 1).map(|(e, v)| (v[0], *e)).collect();
    for (k, e) in ends {
        if !used[k] {
            chains.push(walk(k, e, &mut used));
        }
    }
    for k in 0..segs.len() {
        if !used[k] {
            chains.push(walk(k, segs[k].2, &mut used));
        }
    }
    chains
}

/// The curve `f(x, y) = 0`.
pub fn implicit(view: &View, f: &dyn Fn(f64, f64) -> f64, keep: &dyn Fn(f64, f64) -> bool) -> Vec<Vec<Pt>> {
    contour(view, f, false, true, keep).into_iter().filter(|c| c.len() > 1).collect()
}

/// The region `f(x, y) > 0` as closed rings (even-odd), clipped to the plot.
pub fn region(view: &View, f: &dyn Fn(f64, f64) -> f64) -> Vec<Vec<Pt>> {
    contour(view, f, true, false, &|_, _| true).into_iter().filter(|c| c.len() > 2).collect()
}

/// Total shoelace area of disjoint rings, in square pixels.
#[cfg(test)]
pub fn area(rings: &[Vec<Pt>]) -> f64 {
    rings.iter().map(|r| r.windows(2).map(|w| w[0].0 * w[1].1 - w[1].0 * w[0].1).sum::<f64>().abs() / 2.0).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View { left: -2.0, right: 2.0, bottom: -2.0, top: 2.0, w: 400.0, h: 400.0, x_log: false, y_log: false }
    }

    #[test]
    fn mapping_round_trips() {
        let v = View { x_log: true, left: 0.1, right: 100.0, ..view() };
        assert!((v.dx(v.sx(3.0)) - 3.0).abs() < 1e-9);
        assert!((v.sx(1.0) - 400.0 / 3.0).abs() < 1e-9);
        assert_eq!(view().sy(2.0), 0.0);
    }

    #[test]
    fn restricted_line_ends_at_the_restriction() {
        let v = view();
        let lines = explicit_y(&v, &|_| 0.5, &|x, _| x > 0.0 && x < 1.0);
        assert_eq!(lines.len(), 1);
        let l = &lines[0];
        assert!((l[0].0 - v.sx(0.0)).abs() < 0.1 && (l.last().unwrap().0 - v.sx(1.0)).abs() < 0.1, "{:?}", (l[0], l.last()));
    }

    #[test]
    fn jumps_and_poles_break_the_curve() {
        let v = view();
        assert_eq!(explicit_y(&v, &|x| if x < 0.3 { 0.0 } else { 1.0 }, &|_, _| true).len(), 2);
        assert_eq!(explicit_y(&v, &|x| 1.0 / x, &|_, _| true).len(), 2);
        // tan x on [-2, 2] has poles at ±π/2: three branches, none crossing a pole
        assert_eq!(explicit_y(&v, &|x| x.tan(), &|_, _| true).len(), 3);
        // 1/√x rises to the top edge and stops there
        let s = explicit_y(&v, &|x| 1.0 / x.sqrt(), &|_, _| true);
        assert_eq!(s.len(), 1);
        assert!(s[0].iter().all(|p| p.1 >= -PAD - 1e-9));
    }

    #[test]
    fn circle_and_hyperbola_contours() {
        let v = view();
        let c = implicit(&v, &|x, y| x * x + y * y - 1.0, &|_, _| true);
        assert_eq!(c.len(), 1);
        let r = c[0].iter().map(|p| ((v.dx(p.0)).hypot(v.dy(p.1)) - 1.0).abs()).fold(0.0, f64::max);
        assert!(r < 0.01, "{r}");
        // no spurious segment along the pole of 1/x − y
        let h = implicit(&v, &|x, y| 1.0 / x - y, &|_, _| true);
        assert!(h.iter().all(|c| c.iter().all(|p| (v.dx(p.0)).abs() > 0.01)));
    }

    #[test]
    fn shaded_triangle_has_area_one_half() {
        let v = view();
        // y < -x + 1 | x > 0 | x < 1 | y > 0
        let f = |x: f64, y: f64| (-x + 1.0 - y).min(x).min(1.0 - x).min(y);
        let rings = region(&v, &f);
        let px_per_unit = 100.0;
        let a = area(&rings) / (px_per_unit * px_per_unit);
        assert!((a - 0.5).abs() < 0.01, "{a}");
        // a half plane fills to the border
        let half = region(&v, &|x, _| x);
        assert!((area(&half) - 200.0 * 400.0).abs() < 1.0);
    }

    #[test]
    fn clipping_splits_at_the_border() {
        let parts = clip_polyline(&[(-10.0, 5.0), (5.0, 5.0), (15.0, 5.0), (15.0, 20.0), (5.0, 8.0)], 0.0, 0.0, 10.0, 10.0);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], vec![(0.0, 5.0), (5.0, 5.0), (10.0, 5.0)]);
    }
}
