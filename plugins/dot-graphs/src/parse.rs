//! The DOT language. Beyond the grammar it accepts what people and language models often write:
//! values without quotes (`label=1/3`), a body without `graph { }`, a missing last brace, and `--`
//! and `->` in the same graph. A statement it can't read is reported and left out.

use std::collections::{BTreeMap, HashMap};

pub type Attrs = BTreeMap<String, String>;

pub const MAX_NODES: usize = 300;
pub const MAX_EDGES: usize = 1500;
const MAX_DEPTH: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub attrs: Attrs,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    /// Written with `->`.
    pub arrow: bool,
    pub attrs: Attrs,
}

/// A subgraph that gets an outline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cluster {
    pub attrs: Attrs,
    pub nodes: Vec<usize>,
    pub parent: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub directed: bool,
    pub attrs: Attrs,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub clusters: Vec<Cluster>,
    /// `rank=same`, `min`, `max`, … and the nodes it is about.
    pub ranks: Vec<(String, Vec<usize>)>,
    pub errors: Vec<String>,
}

/// What holds inside a pair of braces.
#[derive(Clone, Default)]
struct Scope {
    node: Attrs,
    edge: Attrs,
    attrs: Attrs,
    members: Vec<usize>,
    cluster: Option<usize>,
}

struct Parser {
    src: Vec<char>,
    i: usize,
    strict: bool,
    graph: Graph,
    index: HashMap<String, usize>,
    too_large: bool,
    depth: usize,
}

/// Reads a block. An error means that there is nothing to draw.
pub fn parse(src: &str) -> Result<Graph, String> {
    let mut p = Parser { src: src.chars().collect(), i: 0, strict: false, graph: Graph::default(), index: HashMap::new(), too_large: false, depth: 0 };
    let braces = p.header();
    if !braces {
        p.graph.directed = src.contains("->");
    }
    let mut scope = Scope::default();
    p.body(&mut scope);
    if p.too_large {
        return Err(format!("the graph is too large (at most {MAX_NODES} nodes and {MAX_EDGES} edges)"));
    }
    p.skip();
    if p.peek() == Some('}') {
        p.i += 1;
        p.skip();
        if p.i < p.src.len() {
            p.error("only the first graph of a block is drawn");
        }
    } else if braces {
        p.error("the closing } is missing");
    }
    p.graph.attrs = scope.attrs;
    if p.graph.nodes.is_empty() {
        return Err(p.graph.errors.first().cloned().unwrap_or_else(|| "the graph has no nodes".into()));
    }
    Ok(p.graph)
}

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '\'' | '*') || (!c.is_ascii() && !c.is_whitespace() && edge_sign(c).is_none())
}

/// Edges written with one typographic character. Some: whether it is an arrow.
fn edge_sign(c: char) -> Option<bool> {
    match c {
        '→' => Some(true),
        '—' | '–' => Some(false),
        _ => None,
    }
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.src.get(self.i).copied()
    }

    fn at(&self, s: &str) -> bool {
        s.chars().enumerate().all(|(k, c)| self.src.get(self.i + k) == Some(&c))
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip();
        let found = self.peek() == Some(c);
        self.i += found as usize;
        found
    }

    fn error(&mut self, what: impl std::fmt::Display) {
        let at = self.i.min(self.src.len());
        let line = 1 + self.src[..at].iter().filter(|c| **c == '\n').count();
        self.graph.errors.push(format!("Line {line}: {what}"));
    }

    /// Skips spaces and comments.
    fn skip(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.i += 1;
            } else if self.at("//") || (c == '#' && self.src[..self.i].iter().rev().take_while(|c| **c != '\n').all(|c| c.is_whitespace())) {
                self.skip_while(|c| c != '\n');
            } else if self.at("/*") {
                while self.i < self.src.len() && !self.at("*/") {
                    self.i += 1;
                }
                self.i = (self.i + 2).min(self.src.len());
            } else {
                break;
            }
        }
    }

    fn skip_while(&mut self, f: impl Fn(char) -> bool) {
        while self.peek().is_some_and(&f) {
            self.i += 1;
        }
    }

    fn word(&mut self, f: impl Fn(char) -> bool) -> String {
        let start = self.i;
        self.skip_while(f);
        self.src[start..self.i].iter().collect()
    }

    /// `strict graph name {`. False, and nothing read, when the block starts with a statement.
    fn header(&mut self) -> bool {
        self.skip();
        let start = self.i;
        let mut word = self.word(is_id).to_lowercase();
        if word == "strict" {
            self.strict = true;
            self.skip();
            word = self.word(is_id).to_lowercase();
        }
        if word == "graph" || word == "digraph" {
            self.graph.directed = word == "digraph";
            self.skip();
            if self.peek() != Some('{') {
                self.id();
            }
            if self.eat('{') {
                return true;
            }
        }
        self.i = start;
        if word.is_empty() && self.peek() == Some('{') {
            self.i += 1;
            return true;
        }
        false
    }

    /// A name, number, quoted string or HTML-like string.
    fn id(&mut self) -> Option<String> {
        self.skip();
        match self.peek()? {
            '"' => Some(self.quoted()),
            '<' => Some(self.html()),
            '-' if self.src.get(self.i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '.') => {
                self.i += 1;
                Some(format!("-{}", self.word(is_id)))
            }
            _ => Some(self.word(is_id)).filter(|w| !w.is_empty()),
        }
    }

    fn quoted(&mut self) -> String {
        let mut out = String::new();
        loop {
            self.i += 1;
            while let Some(c) = self.peek().filter(|c| *c != '"') {
                self.i += 1;
                match (c, self.peek()) {
                    ('\\', Some('"')) => {
                        out.push('"');
                        self.i += 1;
                    }
                    ('\\', Some('\n')) => self.i += 1,
                    // kept for the label, which gives them their meaning
                    ('\\', Some('\\')) => {
                        out.push_str("\\\\");
                        self.i += 1;
                    }
                    _ => out.push(c),
                }
            }
            if self.peek().is_none() {
                self.error("a closing \" is missing");
                return out;
            }
            self.i += 1;
            let end = self.i;
            if self.eat('+') {
                self.skip();
                if self.peek() == Some('"') {
                    continue;
                }
            }
            self.i = end;
            return out;
        }
    }

    /// The text of an HTML-like string: line breaks, subscripts and superscripts stay, other tags go.
    fn html(&mut self) -> String {
        let start = self.i + 1;
        let mut depth = 0;
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
        let inner: String = self.src[start..self.i.max(start + 1) - 1].iter().collect();
        let mut out = String::new();
        let mut rest = inner.as_str();
        while let Some(open) = rest.find('<') {
            out.push_str(&rest[..open]);
            let Some(len) = rest[open..].find('>') else { break };
            let tag = rest[open + 1..open + len].trim().to_lowercase();
            match tag.trim_end_matches('/').split_whitespace().next().unwrap_or("") {
                "br" | "/tr" => out.push_str("\\n"),
                "sub" => out.push_str("_{"),
                "sup" => out.push_str("^{"),
                "/sub" | "/sup" => out.push('}'),
                _ => {}
            }
            rest = &rest[open + len + 1..];
        }
        out.push_str(rest);
        for (entity, c) in [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&nbsp;", " "), ("&amp;", "&")] {
            out = out.replace(entity, c);
        }
        out.trim().to_string()
    }

    /// An attribute's value. Without quotes it reaches to the next space or separator.
    fn value(&mut self, key: &str) -> String {
        while self.peek().is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
        if matches!(self.peek(), Some('"' | '<')) {
            return self.id().unwrap_or_default();
        }
        let start = self.i;
        while let Some(c) = self.peek() {
            let number_follows = self.src.get(self.i + 1).is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '.'));
            if c.is_whitespace() || matches!(c, ';' | ']' | '[' | '}') || (c == ',' && !(key == "pos" && number_follows)) {
                break;
            }
            self.i += 1;
        }
        self.src[start..self.i].iter().collect()
    }

    /// `[a=b, c=d] [e=f]`
    fn attrs(&mut self) -> Attrs {
        let mut out = Attrs::new();
        while self.eat('[') {
            loop {
                self.skip();
                match self.peek() {
                    Some(']') => {
                        self.i += 1;
                        break;
                    }
                    Some(',' | ';') => self.i += 1,
                    None | Some('}') => {
                        self.error("a closing ] is missing");
                        return out;
                    }
                    Some(c) => match self.id() {
                        Some(key) => {
                            let key = key.to_lowercase();
                            let value = if self.eat('=') { self.value(&key) } else { "true".into() };
                            out.insert(key, value);
                        }
                        None => {
                            self.error(format!("unexpected \"{c}\" between [ and ]"));
                            self.i += 1;
                            self.skip_while(|c| !matches!(c, ',' | ';' | ']' | '}' | '\n'));
                        }
                    },
                }
            }
        }
        out
    }

    fn body(&mut self, scope: &mut Scope) {
        while !self.too_large {
            self.skip();
            match self.peek() {
                None | Some('}') => return,
                Some(';' | ',') => self.i += 1,
                Some(_) => {
                    if let Err(e) = self.statement(scope) {
                        self.error(e);
                        self.skip_while(|c| !matches!(c, ';' | '\n' | '}'));
                    }
                }
            }
        }
    }

    fn statement(&mut self, scope: &mut Scope) -> Result<(), String> {
        let start = self.i;
        if is_id(self.src[start]) {
            let word = self.word(is_id);
            self.skip();
            let kind = word.to_lowercase();
            if self.peek() == Some('[') && matches!(kind.as_str(), "node" | "edge" | "graph") {
                let attrs = self.attrs();
                match kind.as_str() {
                    "node" => scope.node.extend(attrs),
                    "edge" => scope.edge.extend(attrs),
                    _ => scope.attrs.extend(attrs),
                }
                return Ok(());
            }
            if self.eat('=') {
                let value = self.value(&kind);
                scope.attrs.insert(kind, value);
                return Ok(());
            }
            self.i = start;
        }
        let (mut ends, mut subgraph) = self.end(scope)?;
        let mut edges = Vec::new();
        while let Some(arrow) = self.edge_op() {
            let (next, _) = self.end(scope)?;
            for a in &ends {
                for b in &next {
                    edges.push((*a, *b, arrow));
                }
            }
            if self.graph.edges.len() + edges.len() > MAX_EDGES {
                self.too_large = true;
                return Ok(());
            }
            ends = next;
            subgraph = false;
        }
        let attrs = self.attrs();
        if edges.is_empty() {
            if !subgraph {
                for n in ends {
                    self.graph.nodes[n].attrs.extend(attrs.clone());
                }
            }
            return Ok(());
        }
        for (from, to, arrow) in edges {
            let mut all = scope.edge.clone();
            all.extend(attrs.clone());
            let same = |e: &Edge| (e.from, e.to) == (from, to) || (!arrow && (e.to, e.from) == (from, to));
            match self.graph.edges.iter_mut().find(|e| self.strict && same(e)) {
                Some(e) => e.attrs.extend(all),
                None => self.graph.edges.push(Edge { from, to, arrow, attrs: all }),
            }
        }
        Ok(())
    }

    fn edge_op(&mut self) -> Option<bool> {
        self.skip();
        let (arrow, len) = match self.peek()? {
            '-' if self.at("->") => (true, 2),
            '-' if self.at("--") => (false, 2),
            c => (edge_sign(c)?, 1),
        };
        self.i += len;
        Some(arrow)
    }

    /// One end of an edge: nodes separated by commas, or a subgraph (then the flag is set).
    fn end(&mut self, scope: &mut Scope) -> Result<(Vec<usize>, bool), String> {
        self.skip();
        let start = self.i;
        if self.peek() == Some('{') || self.word(is_id).eq_ignore_ascii_case("subgraph") {
            return self.subgraph(scope).map(|nodes| (nodes, true));
        }
        self.i = start;
        let mut nodes = Vec::new();
        loop {
            let Some(id) = self.id() else {
                return Err(match self.peek() {
                    Some(c) => format!("expected a node, found \"{c}\""),
                    None => "expected a node".into(),
                });
            };
            // the side of the node where an edge should end
            while self.eat(':') {
                self.id();
            }
            nodes.push(self.node(id, scope));
            if self.too_large || !self.eat(',') {
                return Ok((nodes, false));
            }
        }
    }

    fn node(&mut self, id: String, scope: &mut Scope) -> usize {
        let n = match self.index.get(&id) {
            Some(n) => *n,
            None => {
                let n = self.graph.nodes.len();
                self.too_large |= n >= MAX_NODES;
                self.graph.nodes.push(Node { id: id.clone(), attrs: scope.node.clone() });
                self.index.insert(id, n);
                n
            }
        };
        if !scope.members.contains(&n) {
            scope.members.push(n);
        }
        n
    }

    fn subgraph(&mut self, outer: &mut Scope) -> Result<Vec<usize>, String> {
        self.skip();
        let name = if self.peek() == Some('{') { String::new() } else { self.id().unwrap_or_default() };
        if !self.eat('{') {
            return Err("expected { after subgraph".into());
        }
        if self.depth >= MAX_DEPTH {
            self.too_large = true;
            return Ok(Vec::new());
        }
        let mut scope = Scope { node: outer.node.clone(), edge: outer.edge.clone(), cluster: outer.cluster, ..Default::default() };
        let cluster = name.to_lowercase().starts_with("cluster").then(|| {
            self.graph.clusters.push(Cluster { parent: outer.cluster, ..Default::default() });
            self.graph.clusters.len() - 1
        });
        scope.cluster = cluster.or(outer.cluster);
        self.depth += 1;
        self.body(&mut scope);
        self.depth -= 1;
        if !self.eat('}') && !self.too_large {
            self.error("the closing } of a subgraph is missing");
        }
        if let Some(rank) = scope.attrs.get("rank") {
            self.graph.ranks.push((rank.to_lowercase(), scope.members.clone()));
        }
        if let Some(c) = cluster {
            self.graph.clusters[c].nodes = scope.members.clone();
            self.graph.clusters[c].attrs = scope.attrs;
        }
        for n in &scope.members {
            if !outer.members.contains(n) {
                outer.members.push(*n);
            }
        }
        Ok(scope.members)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edges(g: &Graph) -> Vec<String> {
        g.edges.iter().map(|e| format!("{}{}{}", g.nodes[e.from].id, if e.arrow { ">" } else { "-" }, g.nodes[e.to].id)).collect()
    }

    #[test]
    fn reads_the_language() {
        let g = parse(
            "// a comment\nstrict digraph \"my graph\" {\n  rankdir=LR; node [shape=circle, style=filled]\n# another\n  a -> b -> c [label=\"x\\\"y\" color=red];\n  a -> b [style=dashed]\n  /* and\n one more */ d [label=\"one \" + \"two\"; shape=box]\n  c -> {d e}\n  f:n -> \"node g\":s:e\n}",
        )
        .unwrap();
        assert!(g.directed && g.errors.is_empty(), "{:?}", g.errors);
        assert_eq!(edges(&g), ["a>b", "b>c", "c>d", "c>e", "f>node g"], "strict: one edge from a to b");
        assert_eq!(g.attrs["rankdir"], "LR");
        assert_eq!((g.edges[0].attrs["label"].as_str(), g.edges[0].attrs["style"].as_str()), ("x\"y", "dashed"));
        assert_eq!((g.nodes[3].attrs["label"].as_str(), g.nodes[3].attrs["shape"].as_str()), ("one two", "box"));
        assert_eq!(g.nodes[0].attrs["shape"], "circle");
    }

    #[test]
    fn subgraphs_have_their_own_defaults() {
        let g = parse("graph { edge [color=blue] subgraph cluster_1 { label=X1; node [color=red]; a -- b; subgraph cluster_2 { c } } { rank=same; a; d } d -- a }").unwrap();
        assert!(g.errors.is_empty(), "{:?}", g.errors);
        assert_eq!(g.clusters.len(), 2);
        assert_eq!((g.clusters[0].nodes.clone(), g.clusters[0].attrs["label"].as_str()), (vec![0, 1, 2], "X1"));
        assert_eq!((g.clusters[1].nodes.clone(), g.clusters[1].parent), (vec![2], Some(0)));
        assert_eq!(g.ranks, [("same".to_string(), vec![0, 3])]);
        assert!(g.nodes[1].attrs.contains_key("color") && !g.nodes[3].attrs.contains_key("color"));
        assert!(g.edges.iter().all(|e| e.attrs["color"] == "blue"));
    }

    #[test]
    fn html_labels_become_text() {
        let g = parse("graph { a [label=<<b>p</b><sub>1</sub><br/>x &lt; y>]; b }").unwrap();
        assert_eq!(g.nodes[0].attrs["label"], "p_{1}\\nx < y");
        assert_eq!(g.nodes.len(), 2);
    }

    #[test]
    fn accepts_common_slips() {
        let g = parse("a -- b [label=1/3, color=#ff0000]\nb -> c\nn, m [pos=1,-2.5!, color=red]").unwrap();
        assert!(g.errors.is_empty(), "{:?}", g.errors);
        assert_eq!(edges(&g), ["a-b", "b>c"]);
        assert_eq!((g.edges[0].attrs["label"].as_str(), g.edges[0].attrs["color"].as_str()), ("1/3", "#ff0000"));
        assert_eq!(g.nodes[3].attrs["pos"], "1,-2.5!");
        assert_eq!(g.nodes[3].attrs, g.nodes[4].attrs, "a list of nodes shares its attributes");
    }

    #[test]
    fn a_mistake_costs_one_statement() {
        let g = parse("graph {\n a -- b\n a -- ]\n b -- c\n").unwrap();
        assert_eq!(edges(&g), ["a-b", "b-c"]);
        assert_eq!(g.errors, ["Line 3: expected a node, found \"]\"", "Line 5: the closing } is missing"]);
        assert!(parse("").is_err() && parse("graph {}").is_err());
    }

    #[test]
    fn large_and_broken_blocks_end() {
        let many: String = (0..400).map(|i| format!("n{i};")).collect();
        assert!(parse(&format!("graph {{ {many} }}")).unwrap_err().contains("too large"));
        let product = |n: usize| (0..n).map(|i| format!("a{i} ")).collect::<String>();
        assert!(parse(&format!("graph {{ {{ {0} }} -- {{ {0} }} }}", product(60))).unwrap_err().contains("too large"));
        assert!(parse(&"{".repeat(5000)).is_err());
        for text in ["graph { a [", "graph { a [label=\"", "graph { a [label=<b", "graph { subgraph", "a --", "graph", "strict", "[", "a [=]", "\\", "a <-> b"] {
            let _ = parse(text);
        }
    }
}
