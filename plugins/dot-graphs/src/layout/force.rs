//! Stress layout: nodes end up about as far apart as the paths between them are long.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::{cross, distance, Graph, Half, GAP, P};

/// Pairs of nodes looked at in one layout, which bounds the time it takes.
const WORK: usize = 1_500_000;

/// Lengths of the shortest paths between the nodes of `part`, by position in it.
fn paths(g: &Graph, part: &[usize], lengths: &[f32]) -> Vec<Vec<f32>> {
    let mut at = vec![usize::MAX; g.nodes.len()];
    for (k, n) in part.iter().enumerate() {
        at[*n] = k;
    }
    let n = part.len();
    let mut next = vec![Vec::new(); n];
    for (e, len) in g.edges.iter().zip(lengths).filter(|(e, _)| e.from != e.to && at[e.from] != usize::MAX) {
        next[at[e.from]].push((at[e.to], *len as u32));
        next[at[e.to]].push((at[e.from], *len as u32));
    }
    let mut out = Vec::with_capacity(n);
    for start in 0..n {
        let mut d = vec![u32::MAX; n];
        d[start] = 0;
        let mut heap = BinaryHeap::from([Reverse((0, start))]);
        while let Some(Reverse((len, a))) = heap.pop() {
            if len > d[a] {
                continue;
            }
            for (b, l) in &next[a] {
                if len + l < d[*b] {
                    d[*b] = len + l;
                    heap.push(Reverse((len + l, *b)));
                }
            }
        }
        out.push(d);
    }
    let cluster = |k: usize| g.clusters.iter().rposition(|c| c.nodes.contains(&part[k]));
    let clusters: Vec<Option<usize>> = (0..n).map(cluster).collect();
    out.iter()
        .enumerate()
        .map(|(i, row)| {
            row.iter()
                .enumerate()
                .map(|(j, d)| {
                    let d = if *d == u32::MAX { 160.0 } else { *d as f32 };
                    // outlined nodes stay together, and the others out of their way
                    match (clusters[i], clusters[j]) {
                        (a, b) if a == b && a.is_some() => d * 0.85,
                        (a, b) if a != b => d * 1.25,
                        _ => d,
                    }
                })
                .collect()
        })
        .collect()
}

/// Moves the nodes that aren't `fixed` until the distances fit, and says how badly they still do.
fn relax(d: &[Vec<f32>], at: &mut [P], fixed: &[bool], rounds: usize) -> f32 {
    let n = at.len();
    for _ in 0..rounds {
        let mut moved: f32 = 0.0;
        for i in (0..n).filter(|i| !fixed[*i]) {
            let (mut x, mut y, mut total) = (0.0, 0.0, 0.0);
            for j in (0..n).filter(|j| *j != i) {
                let (dx, dy) = (at[i].0 - at[j].0, at[i].1 - at[j].1);
                let w = 1.0 / (d[i][j] * d[i][j]);
                let pull = d[i][j] / dx.hypot(dy).max(0.01);
                x += w * (at[j].0 + dx * pull);
                y += w * (at[j].1 + dy * pull);
                total += w;
            }
            if total > 0.0 {
                let to = (x / total, y / total);
                moved = moved.max((to.0 - at[i].0).abs() + (to.1 - at[i].1).abs());
                at[i] = to;
            }
        }
        if moved < 0.05 {
            break;
        }
    }
    let mut stress = 0.0;
    for i in 0..n {
        for j in i + 1..n {
            let off = (at[i].0 - at[j].0).hypot(at[i].1 - at[j].1) / d[i][j] - 1.0;
            stress += off * off;
        }
    }
    stress / (n * n) as f32
}

/// Pushes apart nodes that touch.
fn separate(at: &mut [P], half: &[Half], fixed: &[bool]) {
    let n = at.len();
    for _ in 0..(400_000 / (n * n)).clamp(10, 60) {
        let mut touched = false;
        for i in 0..n {
            for j in i + 1..n {
                let (dx, dy) = (at[j].0 - at[i].0, at[j].1 - at[i].1);
                let (ox, oy) = (half[i].0 + half[j].0 + GAP * 0.6 - dx.abs(), half[i].1 + half[j].1 + GAP * 0.6 - dy.abs());
                if ox <= 0.0 || oy <= 0.0 || (fixed[i] && fixed[j]) {
                    continue;
                }
                touched = true;
                let (a, b) = match (fixed[i], fixed[j]) {
                    (true, _) => (0.0, 1.0),
                    (_, true) => (1.0, 0.0),
                    _ => (0.5, 0.5),
                };
                if ox < oy {
                    let by = (ox + 0.5).copysign(dx);
                    at[i].0 -= by * a;
                    at[j].0 += by * b;
                } else {
                    let by = (oy + 0.5).copysign(dy);
                    at[i].1 -= by * a;
                    at[j].1 += by * b;
                }
            }
        }
        if !touched {
            break;
        }
    }
}

/// A sequence that looks random and is the same every time.
fn noise(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed % 10_000) as f32 / 10_000.0 - 0.5
}

/// Tries several starts and keeps the layout with the fewest crossings.
pub fn layout(g: &Graph, part: &[usize], half: &[Half], lengths: &[f32]) -> Vec<P> {
    let n = part.len();
    if n == 1 {
        return vec![(0.0, 0.0)];
    }
    let d = paths(g, part, lengths);
    let sizes: Vec<Half> = part.iter().map(|n| half[*n]).collect();
    let mut index = vec![usize::MAX; g.nodes.len()];
    for (k, n) in part.iter().enumerate() {
        index[*n] = k;
    }
    let mut ends: Vec<(usize, usize)> = g.edges.iter().filter(|e| e.from != e.to && index[e.from] != usize::MAX).map(|e| (index[e.from].min(index[e.to]), index[e.from].max(index[e.to]))).collect();
    ends.sort_unstable();
    ends.dedup();
    let starts = if n <= 30 { 10 } else if n <= 80 { 4 } else { 1 };
    let rounds = (WORK / (starts * n * n)).clamp(12, 200);
    let free = vec![false; n];
    let radius = d.iter().flatten().fold(0.0f32, |a, b| a.max(*b)) / 2.0;
    let mut seed = 0x9e37_79b9;
    let mut best: Option<(f32, Vec<P>)> = None;
    for start in 0..starts {
        let mut at: Vec<P> = (0..n)
            .map(|k| {
                let a = std::f32::consts::TAU * k as f32 / n as f32;
                if start == 0 { (radius * a.cos(), radius * a.sin() + 0.01 * k as f32) } else { (2.0 * radius * noise(&mut seed), 2.0 * radius * noise(&mut seed)) }
            })
            .collect();
        let stress = relax(&d, &mut at, &free, rounds);
        separate(&mut at, &sizes, &free);
        let mut bad = 0;
        if starts > 1 {
            for (i, (a, b)) in ends.iter().enumerate() {
                bad += ends[i + 1..].iter().filter(|(c, e)| cross(at[*a], at[*b], at[*c], at[*e])).count();
                bad += (0..n).filter(|k| k != a && k != b && distance(at[*k], at[*a], at[*b]) < sizes[*k].0.min(sizes[*k].1) + 5.0).count() * 2;
            }
        }
        let score = bad as f32 + stress * 10.0;
        if best.as_ref().is_none_or(|b| score < b.0 - 0.01) {
            best = Some((score, at));
        }
    }
    let mut at = best.map(|b| b.1).unwrap_or_default();
    turn(&mut at, &ends);
    separate(&mut at, &sizes, &free);
    at
}

/// Turns the drawing so that most edges are level or upright, it is wider than tall, and the first
/// node is near the top left.
fn turn(at: &mut [P], ends: &[(usize, usize)]) {
    let angle = |(a, b): &(usize, usize)| (at[*b].1 - at[*a].1).atan2(at[*b].0 - at[*a].0);
    let (x, y) = ends.iter().map(angle).fold((0.0, 0.0), |(x, y), a| (x + (4.0 * a).cos(), y + (4.0 * a).sin()));
    let by = if (x as f32).hypot(y) > 0.25 * ends.len() as f32 { f32::atan2(y, x) / 4.0 } else { ends.first().map_or(0.0, angle) };
    let (s, c) = (-by).sin_cos();
    for p in at.iter_mut() {
        *p = (p.0 * c - p.1 * s, p.0 * s + p.1 * c);
    }
    let size = |at: &[P]| {
        let (lo, hi) = super::extent(at.iter().map(|p| (*p, (0.0, 0.0))));
        (hi.0 - lo.0, hi.1 - lo.1)
    };
    let (w, h) = size(at);
    if h > w * 1.1 {
        at.iter_mut().for_each(|p| *p = (p.1, p.0));
    }
    let n = at.len() as f32;
    let middle = at.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / n, m.1 + p.1 / n));
    let flip = (at[0].0 > middle.0 + 1.0, at[0].1 > middle.1 + 1.0);
    for p in at.iter_mut() {
        *p = (if flip.0 { -p.0 } else { p.0 }, if flip.1 { -p.1 } else { p.1 });
    }
}

/// Places the nodes that have no fixed position around those that do.
pub fn around(g: &Graph, half: &[Half], lengths: &[f32], fixed: &[Option<P>]) -> Vec<P> {
    let n = fixed.len();
    let all: Vec<usize> = (0..n).collect();
    let d = paths(g, &all, lengths);
    let held: Vec<bool> = fixed.iter().map(Option::is_some).collect();
    let known: Vec<P> = fixed.iter().flatten().copied().collect();
    let middle = known.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / known.len() as f32, m.1 + p.1 / known.len() as f32));
    let mut seed = 0x9e37_79b9;
    let mut at: Vec<P> = (0..n)
        .map(|k| {
            fixed[k].unwrap_or_else(|| {
                // outwards from the closest one
                let near = (0..n).filter(|j| held[*j]).min_by(|a, b| d[k][*a].total_cmp(&d[k][*b])).and_then(|j| fixed[j]).unwrap_or(middle);
                (near.0 + (near.0 - middle.0) * 0.3 + 40.0 * noise(&mut seed), near.1 + (near.1 - middle.1) * 0.3 + 40.0 * noise(&mut seed))
            })
        })
        .collect();
    relax(&d, &mut at, &held, (WORK / (n * n)).clamp(12, 200));
    separate(&mut at, half, &held);
    at
}
