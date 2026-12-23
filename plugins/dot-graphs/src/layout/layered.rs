//! Layers for directed graphs: edges point from one layer to a later one, long edges pass between
//! the nodes of the layers they cross.

use super::{number, Graph, Half, Placement, GAP, P};

const LAYER_GAP: f32 = 44.0;
/// Room for an edge that crosses a layer.
const LANE: f32 = 9.0;

struct Layers {
    /// The items of each layer, from left to right. Those past the nodes are bends of long edges.
    rows: Vec<Vec<usize>>,
    row_of: Vec<usize>,
    up: Vec<Vec<usize>>,
    down: Vec<Vec<usize>>,
}

/// The layer of each node.
fn ranks(g: &Graph) -> Vec<usize> {
    let n = g.nodes.len();
    // nodes of the same rank count as one
    let mut group: Vec<usize> = (0..n).collect();
    let mut merge = |nodes: &[usize]| {
        for w in nodes.windows(2) {
            let (a, b) = (group[w[0]], group[w[1]]);
            group.iter_mut().filter(|g| **g == b).for_each(|g| *g = a);
        }
    };
    let of_kind = |kinds: &[&str]| -> Vec<usize> { g.ranks.iter().filter(|r| kinds.contains(&r.0.as_str())).flat_map(|r| r.1.clone()).collect() };
    g.ranks.iter().for_each(|(_, nodes)| merge(nodes));
    let (first, last) = (of_kind(&["min", "source"]), of_kind(&["max", "sink"]));
    merge(&first);
    merge(&last);
    let mut edges: Vec<(usize, usize, usize)> = g
        .edges
        .iter()
        .filter(|e| e.attrs.get("constraint").is_none_or(|c| c != "false"))
        .map(|e| (group[e.from], group[e.to], number(&e.attrs, "minlen").unwrap_or(1.0).clamp(0.0, 10.0) as usize))
        .filter(|(a, b, _)| a != b)
        .collect();
    let mut out = vec![Vec::new(); n];
    for (k, e) in edges.iter().enumerate() {
        out[e.0].push(k);
    }
    // edges back to a node that is being visited close a cycle, and count the other way round
    let mut state = vec![0u8; n];
    let mut back = Vec::new();
    let mut entered = vec![false; n];
    edges.iter().for_each(|e| entered[e.1] = true);
    let order: Vec<usize> = (0..n).filter(|n| !entered[group[*n]]).chain(0..n).map(|n| group[n]).collect();
    for root in order {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0)];
        state[root] = 1;
        while let Some((a, k)) = stack.last_mut() {
            if let Some(e) = out[*a].get(*k) {
                *k += 1;
                let b = edges[*e].1;
                match state[b] {
                    0 => {
                        state[b] = 1;
                        stack.push((b, 0));
                    }
                    1 => back.push(*e),
                    _ => {}
                }
            } else {
                state[*a] = 2;
                stack.pop();
            }
        }
    }
    for e in back {
        edges[e] = (edges[e].1, edges[e].0, edges[e].2);
    }
    let mut rank = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for (a, b, len) in &edges {
            if rank[*b] < rank[*a] + len {
                rank[*b] = rank[*a] + len;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let deepest = rank.iter().copied().max().unwrap_or(0);
    if let Some(l) = last.first() {
        rank[group[*l]] = deepest;
    }
    // a node that only has edges going out moves next to the first one it points to
    for a in 0..n {
        if group[a] == a && !edges.iter().any(|e| e.1 == a) && !first.contains(&a) {
            if let Some(r) = edges.iter().filter(|e| e.0 == a).map(|e| rank[e.1].saturating_sub(e.2)).min() {
                rank[a] = r.max(rank[a]);
            }
        }
    }
    let mut used: Vec<usize> = group.iter().map(|g| rank[*g]).collect();
    used.sort_unstable();
    used.dedup();
    group.iter().map(|g| used.binary_search(&rank[*g]).unwrap_or(0)).collect()
}

impl Layers {
    fn crossings(&self) -> usize {
        let place = self.places();
        let mut total = 0;
        for row in &self.rows {
            let ends: Vec<(usize, usize)> = row.iter().flat_map(|a| self.down[*a].iter().map(|b| (place[*a], place[*b]))).collect();
            for (i, a) in ends.iter().enumerate() {
                total += ends[i + 1..].iter().filter(|b| (a.0 < b.0 && a.1 > b.1) || (a.0 > b.0 && a.1 < b.1)).count();
            }
        }
        total
    }

    fn places(&self) -> Vec<usize> {
        let mut place = vec![0; self.row_of.len()];
        for row in &self.rows {
            for (k, a) in row.iter().enumerate() {
                place[*a] = k;
            }
        }
        place
    }

    /// Sorts each layer by where the neighbours in the layer before (or after) are. Outlined nodes
    /// stay side by side.
    fn sort(&mut self, downwards: bool, cluster: &[Option<usize>]) {
        let mut place: Vec<f32> = self.places().iter().map(|p| *p as f32).collect();
        let count = self.rows.len();
        for k in 0..count {
            let k = if downwards { k } else { count - 1 - k };
            let near = if downwards { &self.up } else { &self.down };
            let middle = |a: usize| if near[a].is_empty() { place[a] } else { near[a].iter().map(|b| place[*b]).sum::<f32>() / near[a].len() as f32 };
            let own: Vec<(usize, f32)> = self.rows[k].iter().map(|a| (*a, middle(*a))).collect();
            let together = |a: usize| match cluster[a] {
                None => middle(a),
                c => {
                    let (sum, n) = own.iter().filter(|(b, _)| cluster[*b] == c).fold((0.0, 0.0), |(s, n), (_, m)| (s + m, n + 1.0));
                    sum / n
                }
            };
            let mut keyed: Vec<(f32, usize, f32, usize)> = own.iter().map(|(a, m)| (together(*a), cluster[*a].map_or(usize::MAX, |c| c), *m, *a)).collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
            self.rows[k] = keyed.into_iter().map(|t| t.3).collect();
            for (j, a) in self.rows[k].iter().enumerate() {
                place[*a] = j as f32;
            }
        }
    }
}

/// The places closest to `wanted` that keep the order and the distances `apart` between neighbours.
fn spread(wanted: &[f32], weight: &[f32], apart: &[f32]) -> Vec<f32> {
    // without the distances, the places only have to increase: neighbours that don't are averaged
    let mut offset = vec![0.0; wanted.len()];
    for k in 1..wanted.len() {
        offset[k] = offset[k - 1] + apart[k - 1];
    }
    let mut blocks: Vec<(f32, f32, usize)> = Vec::new();
    for k in 0..wanted.len() {
        let mut block = (wanted[k] - offset[k], weight[k], 1);
        while let Some(last) = blocks.last().filter(|b| b.0 > block.0) {
            let w = last.1 + block.1;
            block = ((last.0 * last.1 + block.0 * block.1) / w, w, last.2 + block.2);
            blocks.pop();
        }
        blocks.push(block);
    }
    blocks.iter().flat_map(|b| std::iter::repeat_n(b.0, b.2)).zip(offset).map(|(x, o)| x + o).collect()
}

pub fn layout(g: &Graph, half: &[Half], labels: &[f32]) -> Placement {
    let direction = g.attrs.get("rankdir").map(|r| r.to_uppercase()).unwrap_or_default();
    let sideways = matches!(direction.as_str(), "LR" | "RL");
    // from here on layers are rows from top to bottom
    let mut size: Vec<Half> = half.iter().map(|h| if sideways { (h.1, h.0) } else { *h }).collect();
    let mut row_of = ranks(g);
    let n = g.nodes.len();
    let mut cluster: Vec<Option<usize>> = (0..n).map(|k| g.clusters.iter().position(|c| c.nodes.contains(&k))).collect();
    let (mut up, mut down) = (vec![Vec::new(); n], vec![Vec::new(); n]);
    let mut bends: Vec<Vec<usize>> = Vec::new();
    for e in &g.edges {
        let (a, b) = if row_of[e.from] <= row_of[e.to] { (e.from, e.to) } else { (e.to, e.from) };
        let mut chain = Vec::new();
        if row_of[a] != row_of[b] && size.len() < 4000 {
            let mut last = a;
            for row in row_of[a] + 1..row_of[b] {
                let bend = size.len();
                size.push((LANE, 0.0));
                row_of.push(row);
                cluster.push(None);
                up.push(vec![last]);
                down.push(Vec::new());
                down[last].push(bend);
                chain.push(bend);
                last = bend;
            }
            down[last].push(b);
            up[b].push(last);
        }
        if a != e.from {
            chain.reverse();
        }
        bends.push(chain);
    }
    let mut rows = vec![Vec::new(); row_of.iter().max().map_or(0, |m| m + 1)];
    for (k, row) in row_of.iter().enumerate() {
        rows[*row].push(k);
    }
    let mut layers = Layers { rows, row_of, up, down };
    let mut best = (layers.crossings(), layers.rows.clone());
    for round in 0..(400_000 / (size.len() * 8 + g.edges.len() * g.edges.len() / 4 + 1)).clamp(4, 24) {
        layers.sort(round % 2 == 0, &cluster);
        let c = layers.crossings();
        if c < best.0 || (round < 2 && c == best.0) {
            best = (c, layers.rows.clone());
        }
    }
    layers.rows = best.1;

    let apart = number(&g.attrs, "nodesep").map_or(GAP, |v| (v * 72.0).clamp(8.0, 300.0));
    let mut x = vec![0.0f32; size.len()];
    let gaps: Vec<Vec<f32>> = layers
        .rows
        .iter()
        .map(|row| {
            row.windows(2)
                .map(|w| {
                    let outline = if cluster[w[0]] != cluster[w[1]] { 16.0 } else { 0.0 };
                    let lane = w[0] >= n && w[1] >= n;
                    size[w[0]].0 + size[w[1]].0 + if lane { 6.0 } else { apart + outline }
                })
                .collect()
        })
        .collect();
    for (row, gaps) in layers.rows.iter().zip(&gaps) {
        let mut at = -gaps.iter().sum::<f32>() / 2.0;
        for (k, a) in row.iter().enumerate() {
            x[*a] = at;
            at += gaps.get(k).copied().unwrap_or(0.0);
        }
    }
    for round in 0..24 {
        for k in 0..layers.rows.len() {
            let k = if round % 2 == 0 { k } else { layers.rows.len() - 1 - k };
            let row = &layers.rows[k];
            let near = |a: usize| -> Vec<usize> {
                match round {
                    // at the end both sides count
                    20.. => layers.up[a].iter().chain(&layers.down[a]).copied().collect(),
                    r if r % 2 == 0 => layers.up[a].clone(),
                    _ => layers.down[a].clone(),
                }
            };
            let wanted: Vec<f32> = row.iter().map(|a| near(*a)).zip(row).map(|(m, a)| if m.is_empty() { x[*a] } else { m.iter().map(|b| x[*b]).sum::<f32>() / m.len() as f32 }).collect();
            // long edges straight before nodes centred
            let weight: Vec<f32> = row.iter().map(|a| if *a >= n { 4.0 } else { 1.0 }).collect();
            for (a, at) in row.iter().zip(spread(&wanted, &weight, &gaps[k])) {
                x[*a] = at;
            }
        }
    }

    let gap = number(&g.attrs, "ranksep").map_or(LAYER_GAP, |v| (v * 72.0).clamp(12.0, 400.0));
    // between layers a label needs its height, or its width if the layers are columns
    let label = labels.iter().copied().fold(0.0, f32::max);
    let gap = if label > 0.0 { gap.max(if sideways { label + 40.0 } else { 52.0 }) } else { gap };
    let mut y = vec![0.0f32; size.len()];
    let mut top = 0.0;
    for row in &layers.rows {
        let tallest = row.iter().map(|a| size[*a].1).fold(0.0, f32::max);
        row.iter().for_each(|a| y[*a] = top + tallest);
        top += 2.0 * tallest + gap;
    }
    let at = |a: usize| -> P {
        match direction.as_str() {
            "LR" => (y[a], x[a]),
            "RL" => (-y[a], x[a]),
            "BT" => (x[a], -y[a]),
            _ => (x[a], y[a]),
        }
    };
    Placement { nodes: (0..n).map(at).collect(), via: bends.iter().map(|c| c.iter().map(|b| at(*b)).collect()).collect() }
}
