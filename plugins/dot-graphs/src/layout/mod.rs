//! Where the nodes go. `pos` wins; otherwise the `layout` attribute decides, and without one a
//! digraph is drawn in layers and a graph by its distances.

mod force;
mod layered;

use crate::parse::{Attrs, Graph};

pub type P = (f32, f32);

/// The room a node takes: half its width and half its height.
pub type Half = (f32, f32);

#[derive(Clone, Debug, Default)]
pub struct Placement {
    pub nodes: Vec<P>,
    /// The points each edge passes between its ends.
    pub via: Vec<Vec<P>>,
}

/// Free space between nodes that aren't connected.
const GAP: f32 = 26.0;

pub fn number(attrs: &Attrs, key: &str) -> Option<f32> {
    attrs.get(key)?.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

/// `x,y` or `x,y!`, with y growing upwards.
fn position(attrs: &Attrs) -> Option<P> {
    let text = attrs.get("pos")?;
    let mut v = text.trim().trim_end_matches('!').split([',', ' ']).filter(|s| !s.is_empty()).map(|s| s.parse::<f32>());
    match (v.next(), v.next()) {
        (Some(Ok(x)), Some(Ok(y))) if x.abs() < 1e6 && y.abs() < 1e6 => Some((x, -y)),
        _ => None,
    }
}

/// How far apart the ends of each edge should be: enough for its label and to see its style.
fn lengths(g: &Graph, half: &[Half], labels: &[f32]) -> Vec<f32> {
    let radius = |n: usize| (half[n].0 + half[n].1) / 2.0;
    g.edges
        .iter()
        .zip(labels)
        .map(|(e, label)| {
            let free = if *label > 0.0 { label + 34.0 } else { 0.0 };
            (radius(e.from) + radius(e.to) + free.max(56.0)) * number(&e.attrs, "len").unwrap_or(1.0).clamp(0.3, 5.0)
        })
        .collect()
}

/// `labels` are the widths of the edges' labels, `room` the width the whole should have.
pub fn place(g: &Graph, half: &[Half], labels: &[f32], room: f32) -> Placement {
    let n = g.nodes.len();
    let straight = |nodes: Vec<P>| Placement { via: vec![Vec::new(); g.edges.len()], nodes };
    let lengths = lengths(g, half, labels);
    let given: Vec<Option<P>> = g.nodes.iter().map(|n| position(&n.attrs)).collect();
    if given.iter().filter(|p| p.is_some()).count() > (n > 1) as usize {
        return straight(positioned(g, half, &lengths, &given, room));
    }
    let engine = g.attrs.get("layout").map(|l| l.to_lowercase()).unwrap_or_default();
    let ordered = g.directed || !g.ranks.is_empty() || g.attrs.contains_key("rankdir");
    match engine.as_str() {
        "dot" => return layered::layout(g, half, labels),
        "neato" | "fdp" | "sfdp" | "circo" | "twopi" | "osage" | "patchwork" => {}
        _ if ordered => return layered::layout(g, half, labels),
        _ => {}
    }
    let mut nodes = vec![(0.0, 0.0); n];
    let parts = components(g);
    for part in &parts {
        let placed = match engine.as_str() {
            "circo" => circle(part, half),
            "twopi" => radial(g, part, half),
            _ => regular(g, part, half, &lengths).unwrap_or_else(|| force::layout(g, part, half, &lengths)),
        };
        for (n, p) in part.iter().zip(placed) {
            nodes[*n] = p;
        }
    }
    pack(&parts, &mut nodes, half, room);
    straight(nodes)
}

/// Nodes that belong together because edges or outlines connect them, in the order they are written.
fn components(g: &Graph) -> Vec<Vec<usize>> {
    let mut group: Vec<usize> = (0..g.nodes.len()).collect();
    fn find(group: &mut [usize], mut n: usize) -> usize {
        while group[n] != n {
            group[n] = group[group[n]];
            n = group[n];
        }
        n
    }
    let pairs = g.edges.iter().map(|e| (e.from, e.to)).chain(g.clusters.iter().flat_map(|c| c.nodes.windows(2).map(|w| (w[0], w[1]))));
    for (a, b) in pairs {
        let (a, b) = (find(&mut group, a), find(&mut group, b));
        group[a.max(b)] = a.min(b);
    }
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut of = vec![usize::MAX; g.nodes.len()];
    for n in 0..g.nodes.len() {
        let root = find(&mut group, n);
        if of[root] == usize::MAX {
            of[root] = out.len();
            out.push(Vec::new());
        }
        out[of[root]].push(n);
    }
    out
}

/// Puts the parts beside each other, in rows no wider than `room` where they fit.
fn pack(parts: &[Vec<usize>], nodes: &mut [P], half: &[Half], room: f32) {
    if parts.len() < 2 {
        return;
    }
    let gap = GAP * 1.6;
    let boxes: Vec<(P, P)> = parts.iter().map(|part| extent(part.iter().map(|n| (nodes[*n], half[*n])))).collect();
    let mut rows: Vec<(Vec<usize>, f32, f32)> = Vec::new();
    for (k, (lo, hi)) in boxes.iter().enumerate() {
        let (w, h) = (hi.0 - lo.0, hi.1 - lo.1);
        match rows.last_mut().filter(|r| r.1 + gap + w <= room * 0.9) {
            Some(r) => {
                r.0.push(k);
                r.1 += gap + w;
                r.2 = r.2.max(h);
            }
            None => rows.push((vec![k], w, h)),
        }
    }
    let mut top = 0.0;
    for (row, w, h) in rows {
        let mut left = -w / 2.0;
        for k in row {
            let (lo, hi) = boxes[k];
            let by = (left - lo.0, top + (h - (hi.1 - lo.1)) / 2.0 - lo.1);
            for n in &parts[k] {
                nodes[*n] = (nodes[*n].0 + by.0, nodes[*n].1 + by.1);
            }
            left += hi.0 - lo.0 + gap;
        }
        top += h + gap;
    }
}

fn extent(items: impl Iterator<Item = (P, Half)>) -> (P, P) {
    items.fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(lo, hi), (p, h)| ((lo.0.min(p.0 - h.0), lo.1.min(p.1 - h.1)), (hi.0.max(p.0 + h.0), hi.1.max(p.1 + h.1))))
}

/// The positions in the block, whatever their unit: scaled so that neighbours are a comfortable
/// distance apart. Nodes without one are placed around them.
fn positioned(g: &Graph, half: &[Half], lengths: &[f32], given: &[Option<P>], room: f32) -> Vec<P> {
    let known: Vec<(usize, P)> = given.iter().enumerate().filter_map(|(n, p)| Some((n, (*p)?))).collect();
    let mut nearest = Vec::new();
    // what the closest pairs need so as not to touch
    let mut least: f32 = 0.0;
    for (n, p) in &known {
        let mut best = f32::MAX;
        for (m, q) in &known {
            let d = (p.0 - q.0).hypot(p.1 - q.1);
            if m != n && d > 1e-4 {
                best = best.min(d);
                // the scale at which they are clear of each other on one axis
                let axis = |d: f32, need: f32| if d.abs() < 1e-4 { f32::MAX } else { need / d.abs() };
                least = least.max(axis(p.0 - q.0, half[*n].0 + half[*m].0 + 10.0).min(axis(p.1 - q.1, half[*n].1 + half[*m].1 + 10.0)));
            }
        }
        if best < f32::MAX {
            nearest.push(best);
        }
    }
    nearest.sort_by(f32::total_cmp);
    let mut wanted: Vec<f32> = lengths.to_vec();
    wanted.sort_by(f32::total_cmp);
    let typical = wanted.get(wanted.len() / 2).copied().unwrap_or(90.0);
    let scale = nearest.get(nearest.len() / 2).map_or(1.0, |d| typical / d);
    // two nodes that nearly coincide must not blow up the rest
    let scale = scale.max(least.min(scale * 2.5));
    let (lo, hi) = extent(known.iter().map(|(_, p)| (*p, (0.0, 0.0))));
    // a sparse graph uses the room there is, within reason
    let fill = (room * 0.6 / (hi.0 - lo.0).max(1e-4)).min(scale * 1.35);
    let scale = scale.max(fill.min(420.0 / (hi.1 - lo.1).max(1e-4)));
    let fixed: Vec<Option<P>> = given.iter().map(|p| p.map(|p| ((p.0 - lo.0) * scale, (p.1 - lo.1) * scale))).collect();
    if known.len() == given.len() {
        return fixed.into_iter().flatten().collect();
    }
    force::around(g, half, lengths, &fixed)
}

/// On a circle, clockwise from the top, in the order they are written.
fn circle(part: &[usize], half: &[Half]) -> Vec<P> {
    let n = part.len();
    if n == 1 {
        return vec![(0.0, 0.0)];
    }
    let step = std::f32::consts::TAU / n as f32;
    let widest = part.iter().map(|n| half[*n].0.max(half[*n].1)).fold(0.0, f32::max);
    let chord = 2.0 * widest + GAP * 1.4;
    let radius = (chord / 2.0 / (step / 2.0).sin()).max(widest * 2.0 + 40.0);
    // an even polygon stands on a side
    let start = -std::f32::consts::FRAC_PI_2 - if n % 2 == 0 && n > 2 { step / 2.0 } else { 0.0 };
    (0..n).map(|k| start + step * k as f32).map(|a| (radius * a.cos(), radius * a.sin())).collect()
}

/// Rings around the root: the graph's `root`, or the node closest to all others.
fn radial(g: &Graph, part: &[usize], half: &[Half]) -> Vec<P> {
    let next = neighbours(g);
    let levels = |root: usize| {
        let mut parent = vec![usize::MAX; g.nodes.len()];
        let mut order = vec![(root, 0usize)];
        parent[root] = root;
        let mut k = 0;
        loop {
            if k == order.len() {
                // held together only by an outline
                let Some(n) = part.iter().find(|n| parent[**n] == usize::MAX) else { break };
                parent[*n] = root;
                order.push((*n, 1));
            }
            let (n, level) = order[k];
            for m in &next[n] {
                if parent[*m] == usize::MAX {
                    parent[*m] = n;
                    order.push((*m, level + 1));
                }
            }
            k += 1;
        }
        (order, parent)
    };
    let named = g.attrs.get("root").and_then(|r| part.iter().copied().find(|n| g.nodes[*n].id == *r));
    let root = named.unwrap_or_else(|| {
        let depth = |n: usize| levels(n).0.last().map_or(0, |l| l.1);
        part.iter().copied().min_by_key(|n| (depth(*n), usize::MAX - next[*n].len())).unwrap_or(part[0])
    });
    let (order, parent) = levels(root);
    let mut leaves = vec![0.0f32; g.nodes.len()];
    for (n, _) in order.iter().rev() {
        leaves[*n] = leaves[*n].max(1.0);
        if parent[*n] != *n {
            leaves[parent[*n]] += leaves[*n];
        }
    }
    let widest = part.iter().map(|n| half[*n].0.max(half[*n].1)).fold(0.0, f32::max);
    let ring = (2.0 * widest + GAP * 1.6).max((2.0 * widest + GAP) * leaves[root] / std::f32::consts::TAU);
    let mut at = vec![(0.0, 0.0); g.nodes.len()];
    // where each node's share of the circle starts, and how much of it its children have taken
    let mut from = vec![0.0f32; g.nodes.len()];
    from[root] = -std::f32::consts::FRAC_PI_2;
    let turn = std::f32::consts::TAU / leaves[root];
    let mut taken = from.clone();
    for (n, level) in order.iter().skip(1) {
        let p = parent[*n];
        let share = leaves[*n] * turn;
        from[*n] = taken[p];
        taken[*n] = taken[p];
        taken[p] += share;
        let a = from[*n] + share / 2.0;
        at[*n] = (ring * *level as f32 * a.cos(), ring * *level as f32 * a.sin());
    }
    part.iter().map(|n| at[*n]).collect()
}

fn neighbours(g: &Graph) -> Vec<Vec<usize>> {
    let mut next = vec![Vec::new(); g.nodes.len()];
    for e in g.edges.iter().filter(|e| e.from != e.to) {
        for (a, b) in [(e.from, e.to), (e.to, e.from)] {
            if !next[a].contains(&b) {
                next[a].push(b);
            }
        }
    }
    next
}

/// Short paths on a line, complete graphs on a circle and complete bipartite ones in two columns, as
/// textbooks draw them.
fn regular(g: &Graph, part: &[usize], half: &[Half], lengths: &[f32]) -> Option<Vec<P>> {
    let next = neighbours(g);
    let n = part.len();
    if (2..=7).contains(&n) && part.iter().all(|n| next[*n].len() <= 2) {
        let ends: Vec<usize> = part.iter().copied().filter(|n| next[*n].len() == 1).collect();
        if let [start, _] = ends[..] {
            let mut x = vec![None; g.nodes.len()];
            let (mut a, mut at) = (start, 0.0);
            x[a] = Some(at);
            while let Some(b) = next[a].iter().copied().find(|b| x[*b].is_none()) {
                at += g.edges.iter().zip(lengths).filter(|(e, _)| (e.from, e.to) == (a, b) || (e.to, e.from) == (a, b)).map(|(_, l)| *l).fold(0.0, f32::max);
                x[b] = Some(at);
                a = b;
            }
            // none is missing, unless only an outline holds the part together
            return part.iter().map(|n| Some((x[*n]?, 0.0))).collect();
        }
    }
    let edges = part.iter().map(|n| next[*n].len()).sum::<usize>() / 2;
    if n >= 4 && edges == n * (n - 1) / 2 {
        return Some(circle(part, half));
    }
    let mut side = vec![None; g.nodes.len()];
    side[part[0]] = Some(0usize);
    let mut queue = vec![part[0]];
    while let Some(a) = queue.pop() {
        for b in &next[a] {
            match side[*b] {
                None => {
                    side[*b] = side[a].map(|s| 1 - s);
                    queue.push(*b);
                }
                s if s == side[a] => return None,
                _ => {}
            }
        }
    }
    let columns: [Vec<usize>; 2] = [0, 1].map(|s| part.iter().copied().filter(|n| side[*n] == Some(s)).collect());
    let [a, b] = [columns[0].len(), columns[1].len()];
    if a < 3 || b < 3 || a + b != n || edges != a * b {
        return None;
    }
    let tallest = part.iter().map(|n| half[*n].1).fold(0.0, f32::max);
    let step = 2.0 * tallest + GAP * 1.3;
    let widest = part.iter().map(|n| half[*n].0).fold(0.0, f32::max);
    let apart = 2.0 * widest + (step * (a.max(b) - 1) as f32 * 0.9).clamp(110.0, 320.0);
    let height = step * (a.max(b) - 1) as f32;
    let at = |n: usize| {
        let s = side[n].unwrap_or(0);
        let k = columns[s].iter().position(|m| *m == n).unwrap_or(0) as f32;
        let gap = height / (columns[s].len() - 1) as f32;
        (apart * s as f32, gap * k)
    };
    Some(part.iter().map(|n| at(*n)).collect())
}

/// Whether two segments cross between their ends.
pub fn cross(a: P, b: P, c: P, d: P) -> bool {
    let side = |p: P, q: P, r: P| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

/// How far `p` is from the segment from `a` to `b`.
pub fn distance(p: P, a: P, b: P) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn lay(src: &str) -> (Graph, Placement) {
        let g = parse(src).unwrap();
        let p = place(&g, &vec![(17.0, 17.0); g.nodes.len()], &vec![0.0; g.edges.len()], 600.0);
        assert!(p.nodes.iter().all(|p| p.0.is_finite() && p.1.is_finite()), "{p:?}");
        for (i, a) in p.nodes.iter().enumerate() {
            for (j, b) in p.nodes.iter().enumerate().skip(i + 1) {
                assert!((a.0 - b.0).abs() > 33.0 || (a.1 - b.1).abs() > 33.0, "{} and {} overlap in {src}", g.nodes[i].id, g.nodes[j].id);
            }
        }
        (g, p)
    }

    fn crossings(g: &Graph, p: &Placement) -> usize {
        let e = &g.edges;
        (0..e.len()).flat_map(|i| (i + 1..e.len()).map(move |j| (i, j))).filter(|(i, j)| cross(p.nodes[e[*i].from], p.nodes[e[*i].to], p.nodes[e[*j].from], p.nodes[e[*j].to])).count()
    }

    #[test]
    fn positions_keep_their_shape_in_any_unit() {
        for unit in [1.0, 72.0, 0.01] {
            let (_, p) = lay(&format!("graph {{ a [pos=\"0,0!\"]; b [pos=\"{0},0\"]; c [pos=\"0,{0}!\"]; a -- b; a -- c }}", 2.0 * unit));
            let (a, b, c) = (p.nodes[0], p.nodes[1], p.nodes[2]);
            assert!((b.0 - a.0 - (a.1 - c.1)).abs() < 0.1 && b.0 - a.0 > 80.0 && b.0 - a.0 < 400.0, "y grows upwards: {p:?}");
        }
        // a node without a position goes near its neighbour
        let (_, p) = lay("graph { a [pos=\"0,0!\"]; b [pos=\"1,0!\"]; c [pos=\"2,0!\"]; c -- d; a -- b -- c }");
        let near = |n: usize| (p.nodes[3].0 - p.nodes[n].0).hypot(p.nodes[3].1 - p.nodes[n].1);
        assert!(near(2) < near(1) && near(1) < near(0));
    }

    #[test]
    fn small_planar_graphs_have_no_crossings() {
        for src in ["graph { a -- b -- c -- d -- a }", "graph { a -- b -- c -- a -- d; b -- d }", "graph { r -- {a b c}; a -- {d e}; b -- f }", "graph { a--{b y}; b--{c y v}; c--{v e}; v--{d x f}; y--x; d--{e f}; e--g; g--f }"] {
            let (g, p) = lay(src);
            assert_eq!(crossings(&g, &p), 0, "{src}: {p:?}");
        }
    }

    #[test]
    fn regular_graphs_look_like_the_textbook() {
        let (_, p) = lay("graph { b; a -- b -- c }");
        assert!(p.nodes.iter().all(|q| q.1 == 0.0) && p.nodes[1].0 < p.nodes[0].0 && p.nodes[0].0 < p.nodes[2].0, "{p:?}");
        let (_, p) = lay("graph { {a b c} -- {x y z} }");
        assert!(p.nodes[..3].iter().all(|q| q.0 == p.nodes[0].0) && p.nodes[3..].iter().all(|q| q.0 == p.nodes[3].0));
        let (_, k5) = lay("graph { a--{b c d e}; b--{c d e}; c--{d e}; d--e }");
        let radius: Vec<f32> = k5.nodes.iter().map(|p| p.0.hypot(p.1)).collect();
        assert!(radius.iter().all(|r| (r - radius[0]).abs() < 0.1), "{radius:?}");
    }

    #[test]
    fn digraphs_point_down_or_along_rankdir() {
        let (g, p) = lay("digraph { a -> b -> c; a -> c; b -> d }");
        assert!(g.edges.iter().all(|e| p.nodes[e.from].1 < p.nodes[e.to].1));
        assert_eq!(p.via.iter().map(Vec::len).collect::<Vec<_>>(), [0, 0, 1, 0], "the long edge goes around b");
        let (g, p) = lay("digraph { rankdir=LR; a -> b -> c -> a; { rank=same; b; d } }");
        assert!(p.nodes[0].0 < p.nodes[1].0 && p.nodes[1].0 < p.nodes[2].0, "a cycle is fine");
        assert_eq!((p.nodes[1].0, g.nodes[3].id.as_str()), (p.nodes[3].0, "d"), "same rank");
        let (_, p) = lay("graph { layout=dot; a -- b }");
        assert!(p.nodes[0].1 < p.nodes[1].1);
    }

    #[test]
    fn every_layout_takes_every_graph() {
        for engine in ["dot", "neato", "circo", "twopi", "other"] {
            for body in ["a", "a; b; c", "a -- a", "a -- b; a -- b; c -- d -- e -- c", "a -- b -- c; {rank=same; a; b; c}", "subgraph cluster_a { a; b } b -- c; d"] {
                lay(&format!("graph {{ layout={engine}; {body} }}"));
            }
            let big: String = (0..120).map(|i| format!("n{i} -- n{}; n{i} -- n{};", (i * 7 + 1) % 120, (i + 1) % 120)).collect();
            let g = parse(&format!("graph {{ layout={engine}; {big} }}")).unwrap();
            place(&g, &vec![(17.0, 17.0); 120], &vec![0.0; g.edges.len()], 600.0);
        }
    }
}
