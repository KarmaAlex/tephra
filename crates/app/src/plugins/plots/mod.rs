//! Plots: draws ```` ```desmos-graph ```` blocks (the syntax of the obsidian-desmos community
//! plugin) natively. Expressions are parsed and sampled in Rust and drawn as vectors, both on
//! the editor's canvas and in PDF export. Optionally, saved graphs are also written to
//! obsidian-desmos's SVG cache so Obsidian shows them without Desmos (see `obsidian.rs`).

mod expr;
mod obsidian;
mod sample;
mod syntax;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::*;
use serde_json::{Map, Value};

use super::api::*;
use super::draw::{rgba_of, to_typst, Align, Prim, Rgba};
use expr::{parse_relation, Ast, Op, Rel, Relation};
use sample::{Pt, View};
use syntax::{Equation, GraphSpec, LineStyle, PointStyle, Style};

/// Desmos's colour cycle for expressions without a colour.
const CYCLE: [&str; 5] = ["#2d70b3", "#388c46", "#6042a6", "#000000", "#c74440"];
const CURVE_WIDTH: f32 = 2.5;
const FILL_ALPHA: f32 = 0.4;
const FONT: f32 = 11.0;

/// Colours that depend on the theme.
#[derive(Clone, Copy)]
pub struct Palette {
    /// Text, axes, and expressions coloured black.
    pub fg: Rgba,
    /// Inside of open points.
    pub bg: Rgba,
}

/// `a op b` as a function that is positive where the inequality holds.
fn margin(a: &Ast, rel: Rel, b: &Ast) -> Option<Ast> {
    let d = |p: &Ast, q: &Ast| Ast::Bin(Op::Sub, Box::new(p.clone()), Box::new(q.clone()));
    match rel {
        Rel::Lt | Rel::Le => Some(d(b, a)),
        Rel::Gt | Rel::Ge => Some(d(a, b)),
        Rel::Eq => None,
    }
}

fn margins(r: &Relation) -> Result<Vec<(Ast, Rel, usize)>, String> {
    r.rels.iter().enumerate().map(|(k, rel)| margin(&r.terms[k], *rel, &r.terms[k + 1]).map(|m| (m, *rel, k)).ok_or_else(|| "a restriction must be an inequality".to_string())).collect()
}

enum Shape {
    /// `y = f(x)`
    FnX(Ast),
    /// `x = g(y)`
    FnY(Ast),
    /// `f(x, y) = 0`
    Implicit(Ast),
    /// Inequalities: the shaded region's margins, and the boundary of each.
    Region(Vec<(Ast, Rel, Option<Shape2>)>),
    Point(Ast, Ast),
}

/// How an inequality's boundary is drawn: as a function when one side is `x` or `y` alone.
enum Shape2 {
    FnX(Ast),
    FnY(Ast),
}

fn as_function(a: &Ast, b: &Ast) -> Option<Shape2> {
    match (a, b) {
        (Ast::Y, f) | (f, Ast::Y) if !f.uses_y() => Some(Shape2::FnX(f.clone())),
        (Ast::X, g) | (g, Ast::X) if !g.uses_x() => Some(Shape2::FnY(g.clone())),
        _ => None,
    }
}

struct Item {
    shape: Shape,
    keep: Vec<Ast>,
    color: Rgba,
    style: Option<Style>,
    label: Option<String>,
}

fn bind_rel(r: &Relation, vars: &HashMap<String, f64>) -> Result<Relation, String> {
    Ok(Relation { terms: r.terms.iter().map(|t| t.bind(vars)).collect::<Result<_, _>>()?, rels: r.rels.clone() })
}

/// Parses every expression; definitions (`a = 2`) are resolved first so others may use them.
fn compile(spec: &GraphSpec, pal: Palette) -> (Vec<Item>, Vec<String>) {
    let mut errors = Vec::new();
    let parsed: Vec<Option<Relation>> = spec
        .equations
        .iter()
        .map(|e| match parse_relation(&e.source) {
            Ok(r) => Some(r),
            Err(err) => {
                errors.push(format!("{}: {err}", e.source));
                None
            }
        })
        .collect();
    let mut vars: HashMap<String, f64> = HashMap::new();
    let is_def = |r: &Relation| r.rels == [Rel::Eq] && matches!(r.terms[0], Ast::Var(_)) && !r.terms[1].uses_x() && !r.terms[1].uses_y();
    for _ in 0..parsed.len() {
        let mut progress = false;
        for r in parsed.iter().flatten().filter(|r| is_def(r)) {
            if let (Ast::Var(n), Ok(v)) = (&r.terms[0], r.terms[1].bind(&vars)) {
                if !vars.contains_key(n) {
                    vars.insert(n.clone(), v.eval(0.0, 0.0, spec.settings.degrees));
                    progress = true;
                }
            }
        }
        if !progress {
            break;
        }
    }
    let mut items = Vec::new();
    for (k, (eq, r)) in spec.equations.iter().zip(&parsed).enumerate() {
        let Some(r) = r else { continue };
        if is_def(r) || eq.hidden {
            continue;
        }
        match item(eq, r, &vars, k, pal, spec.settings.default_color.as_deref()) {
            Ok(it) => items.push(it),
            Err(err) => errors.push(format!("{}: {err}", eq.source)),
        }
    }
    (items, errors)
}

fn item(eq: &Equation, r: &Relation, vars: &HashMap<String, f64>, k: usize, pal: Palette, default: Option<&str>) -> Result<Item, String> {
    let r = bind_rel(r, vars)?;
    let mut keep = Vec::new();
    for src in &eq.restrictions {
        let rr = bind_rel(&parse_relation(src)?, vars)?;
        if rr.rels.is_empty() {
            return Err(format!("restriction \"{src}\" must be an inequality"));
        }
        keep.extend(margins(&rr)?.into_iter().map(|(m, _, _)| m));
    }
    let shape = match (r.rels.as_slice(), r.terms.as_slice()) {
        ([], [Ast::Tuple(v)]) if v.len() == 2 => {
            if v.iter().any(|a| a.uses_x() || a.uses_y()) {
                return Err("a point's coordinates must be numbers".into());
            }
            Shape::Point(v[0].clone(), v[1].clone())
        }
        ([], [f]) if !f.uses_y() => Shape::FnX(f.clone()),
        ([], _) => return Err("expected an equation or inequality".into()),
        ([Rel::Eq], [a, b]) => match as_function(a, b) {
            Some(Shape2::FnX(f)) => Shape::FnX(f),
            Some(Shape2::FnY(g)) => Shape::FnY(g),
            None => Shape::Implicit(Ast::Bin(Op::Sub, Box::new(a.clone()), Box::new(b.clone()))),
        },
        (rels, _) if rels.contains(&Rel::Eq) => return Err("an equation can't be chained with inequalities".into()),
        _ => Shape::Region(margins(&r)?.into_iter().map(|(m, rel, i)| (m, rel, as_function(&r.terms[i], &r.terms[i + 1]))).collect()),
    };
    let hex = eq.color.as_deref().or(default).unwrap_or(CYCLE[k % CYCLE.len()]);
    let mut color = Rgba::from_hex(hex).unwrap_or(pal.fg);
    if (color.0, color.1, color.2) == (0, 0, 0) {
        color = pal.fg;
    }
    Ok(Item { shape, keep, color, style: eq.style, label: eq.label.clone() })
}

/// Tick spacing for a span of `px` pixels: (major, minor), Desmos-like (1, 2, 5 × 10ⁿ).
fn ticks(range: f64, px: f64) -> (f64, f64) {
    let raw = (range / (px / 60.0)).max(1e-12);
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    let (n, sub) = if f <= 1.0 { (1.0, 5.0) } else if f <= 2.0 { (2.0, 4.0) } else if f <= 5.0 { (5.0, 5.0) } else { (10.0, 5.0) };
    (n * mag, n * mag / sub)
}

fn fmt_num(v: f64, step: f64) -> String {
    let digits = (-step.log10().floor()).max(0.0) as usize;
    let s = format!("{v:.digits$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    let s = if s == "-0" { "0".to_string() } else { s };
    s.replace('-', "−")
}

/// Values of the grid lines on one axis: (value, major).
fn grid_values(lo: f64, hi: f64, px: f64, log: bool) -> Vec<(f64, bool, f64)> {
    let mut out = Vec::new();
    if log {
        let (a, b) = (lo.log10().floor() as i32, hi.log10().ceil() as i32);
        for e in a..=b {
            let p = 10f64.powi(e);
            for m in 1..10 {
                let v = p * m as f64;
                if v >= lo && v <= hi {
                    out.push((v, m == 1, p));
                }
            }
        }
        return out;
    }
    let (major, minor) = ticks(hi - lo, px);
    let n0 = (lo / minor).ceil() as i64;
    let n1 = (hi / minor).floor() as i64;
    if n1 - n0 > 2000 {
        return out;
    }
    for n in n0..=n1 {
        let v = n as f64 * minor;
        let is_major = ((v / major).round() * major - v).abs() < minor * 1e-6;
        out.push((v, is_major, major));
    }
    out
}

fn path(pts: &[Pt]) -> Vec<(f32, f32)> {
    pts.iter().map(|(x, y)| (*x as f32, *y as f32)).collect()
}

/// Lays the graph out in a `w`×`h` box: grid, axes and numbers, then regions, curves, points.
pub fn layout(spec: &GraphSpec, w: f32, h: f32, pal: Palette) -> (Vec<Prim>, Vec<String>) {
    let s = &spec.settings;
    let view = View { left: s.left, right: s.right, bottom: s.bottom, top: s.top, w: w as f64, h: h as f64, x_log: s.x_log, y_log: s.y_log };
    let mut out = Vec::new();
    if (s.x_log && s.left <= 0.0) || (s.y_log && s.bottom <= 0.0) {
        return (out, vec!["a logarithmic axis needs positive bounds".into()]);
    }
    let (fg, deg) = (pal.fg, s.degrees);
    let xs = grid_values(s.left, s.right, view.w, s.x_log);
    let ys = grid_values(s.bottom, s.top, view.h, s.y_log);
    if s.grid {
        for major in [false, true] {
            let c = fg.alpha(if major { 0.25 } else { 0.1 });
            for (v, _, _) in xs.iter().filter(|g| g.1 == major) {
                let u = view.sx(*v) as f32;
                out.push(Prim::Path { pts: vec![(u, 0.0), (u, h)], color: c, width: 1.0, dash: None });
            }
            for (v, _, _) in ys.iter().filter(|g| g.1 == major) {
                let y = view.sy(*v) as f32;
                out.push(Prim::Path { pts: vec![(0.0, y), (w, y)], color: c, width: 1.0, dash: None });
            }
        }
    }
    let axis = fg.alpha(0.85);
    let x0 = (!s.x_log && s.left <= 0.0 && s.right >= 0.0).then(|| view.sx(0.0) as f32);
    let y0 = (!s.y_log && s.bottom <= 0.0 && s.top >= 0.0).then(|| view.sy(0.0) as f32);
    if let Some(u) = x0 {
        out.push(Prim::Path { pts: vec![(u, 0.0), (u, h)], color: axis, width: 1.5, dash: None });
    }
    if let Some(v) = y0 {
        out.push(Prim::Path { pts: vec![(0.0, v), (w, v)], color: axis, width: 1.5, dash: None });
    }
    if !s.hide_axis_numbers {
        let num = fg.alpha(0.9);
        let ny = y0.map_or(h - FONT * 1.4, |v| (v + 3.0).clamp(2.0, h - FONT * 1.4));
        for (v, _, step) in xs.iter().filter(|g| g.1 && g.0 != 0.0) {
            let u = view.sx(*v) as f32;
            if u > 8.0 && u < w - 8.0 {
                out.push(Prim::Text { x: u, y: ny, text: fmt_num(*v, *step), size: FONT, color: num, align: Align::Center });
            }
        }
        let (nx, align) = match x0 {
            Some(u) if u > 30.0 => (u - 4.0, Align::Right),
            Some(u) => (u + 4.0, Align::Left),
            None => (4.0, Align::Left),
        };
        for (v, _, step) in ys.iter().filter(|g| g.1 && g.0 != 0.0) {
            let y = view.sy(*v) as f32;
            if y > 8.0 && y < h - 8.0 {
                out.push(Prim::Text { x: nx, y: y - FONT * 0.65, text: fmt_num(*v, *step), size: FONT, color: num, align });
            }
        }
        if let (Some(u), Some(v)) = (x0, y0) {
            out.push(Prim::Text { x: u - 4.0, y: v + 3.0, text: "0".into(), size: FONT, color: num, align: Align::Right });
        }
    }
    if let Some(l) = s.x_label.as_deref().filter(|l| !l.is_empty()) {
        let v = y0.map_or(h - FONT * 3.0, |v| (v - FONT * 1.6).clamp(2.0, h - FONT * 1.6));
        out.push(Prim::Text { x: w - 6.0, y: v, text: l.into(), size: FONT + 1.0, color: fg, align: Align::Right });
    }
    if let Some(l) = s.y_label.as_deref().filter(|l| !l.is_empty()) {
        let u = x0.map_or(6.0, |u| (u + 6.0).min(w - 40.0));
        out.push(Prim::Text { x: u, y: 4.0, text: l.into(), size: FONT + 1.0, color: fg, align: Align::Left });
    }

    let (items, errors) = compile(spec, pal);
    let (mut fills, mut curves, mut points) = (Vec::new(), Vec::new(), Vec::new());
    for it in &items {
        let keep = |x: f64, y: f64| it.keep.iter().all(|m| m.eval(x, y, deg) >= 0.0);
        let dash = |style: Option<Style>, strict: bool| match style {
            Some(Style::Line(LineStyle::Dashed)) => Some((10.0, 6.0)),
            Some(Style::Line(LineStyle::Dotted)) => Some((0.1, 5.0)),
            _ if strict => Some((10.0, 6.0)),
            _ => None,
        };
        let mut stroke = |lines: Vec<Vec<Pt>>, strict: bool| {
            for l in lines {
                curves.push(Prim::Path { pts: path(&l), color: it.color, width: CURVE_WIDTH, dash: dash(it.style, strict) });
            }
        };
        match &it.shape {
            Shape::FnX(f) => stroke(sample::explicit_y(&view, &|x| f.eval(x, 0.0, deg), &keep), false),
            Shape::FnY(g) => stroke(sample::explicit_x(&view, &|y| g.eval(0.0, y, deg), &keep), false),
            Shape::Implicit(f) => stroke(sample::implicit(&view, &|x, y| f.eval(x, y, deg), &keep), false),
            Shape::Region(ms) => {
                let inside = |x: f64, y: f64| ms.iter().map(|(m, _, _)| m.eval(x, y, deg)).chain(it.keep.iter().map(|m| m.eval(x, y, deg))).fold(f64::INFINITY, f64::min);
                let rings = sample::region(&view, &inside);
                if !rings.is_empty() {
                    fills.push(Prim::Area { rings: rings.iter().map(|r| path(r)).collect(), fill: it.color.alpha(FILL_ALPHA) });
                }
                for (k, (m, rel, f)) in ms.iter().enumerate() {
                    // the boundary is drawn where the other conditions hold
                    let others = |x: f64, y: f64| keep(x, y) && ms.iter().enumerate().all(|(j, (o, _, _))| j == k || o.eval(x, y, deg) >= -1e-9);
                    let lines = match f {
                        Some(Shape2::FnX(f)) => sample::explicit_y(&view, &|x| f.eval(x, 0.0, deg), &others),
                        Some(Shape2::FnY(g)) => sample::explicit_x(&view, &|y| g.eval(0.0, y, deg), &others),
                        None => sample::implicit(&view, &|x, y| m.eval(x, y, deg), &others),
                    };
                    stroke(lines, rel.strict());
                }
            }
            Shape::Point(a, b) => {
                let (x, y) = (a.eval(0.0, 0.0, deg), b.eval(0.0, 0.0, deg));
                let (u, v) = (view.sx(x) as f32, view.sy(y) as f32);
                if !(u.is_finite() && v.is_finite()) || u < -10.0 || v < -10.0 || u > w + 10.0 || v > h + 10.0 {
                    continue;
                }
                let circle = |r: f32| (0..=24).map(|i| (i as f32 / 24.0) * std::f32::consts::TAU).map(|t| (u + r * t.cos(), v + r * t.sin())).collect::<Vec<_>>();
                match it.style {
                    Some(Style::Point(PointStyle::Open)) => {
                        points.push(Prim::Polygon { pts: circle(5.0), fill: pal.bg });
                        points.push(Prim::Path { pts: circle(5.0), color: it.color, width: 2.0, dash: None });
                    }
                    Some(Style::Point(PointStyle::Cross)) => {
                        for (dx, dy) in [(5.0, 5.0), (5.0, -5.0)] {
                            points.push(Prim::Path { pts: vec![(u - dx, v - dy), (u + dx, v + dy)], color: it.color, width: 2.5, dash: None });
                        }
                    }
                    _ => points.push(Prim::Polygon { pts: circle(5.0), fill: it.color }),
                }
                if let Some(l) = &it.label {
                    let text = if l.is_empty() { format!("({}, {})", fmt_num(x, 0.001), fmt_num(y, 0.001)) } else { l.clone() };
                    let (tx, align) = if u > w - 80.0 { (u - 9.0, Align::Right) } else { (u + 9.0, Align::Left) };
                    points.push(Prim::Text { x: tx, y: v - FONT * 1.6, text, size: FONT + 1.0, color: it.color, align });
                }
            }
        }
    }
    out.extend(fills);
    out.extend(curves);
    out.extend(points);
    (out, errors)
}

/// The block's size: its width and height settings, scaled down to fit `avail` pixels.
fn size_for(spec: &GraphSpec, avail: f32) -> (f32, f32) {
    let s = &spec.settings;
    let w = (s.width as f32).min(avail);
    (w, w * (s.height / s.width) as f32)
}

type Laid = Rc<(Vec<Prim>, Vec<String>)>;

/// Recently drawn graphs by (source, width, theme): scrolling back to a graph or toggling the
/// caret in and out of it doesn't sample it again.
#[derive(Default)]
struct Cache(RefCell<HashMap<u64, Laid>>);

const CACHE_CAP: usize = 64;

impl Cache {
    fn get(&self, code: &str, w: f32, pal: Palette, f: impl FnOnce() -> (Vec<Prim>, Vec<String>)) -> Laid {
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        (code, w.to_bits(), pal.fg.0, pal.fg.1, pal.fg.2, pal.bg.0, pal.bg.1, pal.bg.2).hash(&mut hs);
        let key = hs.finish();
        if let Some(l) = self.0.borrow().get(&key) {
            return l.clone();
        }
        let laid = Rc::new(f());
        let mut m = self.0.borrow_mut();
        if m.len() >= CACHE_CAP {
            m.clear();
        }
        m.insert(key, laid.clone());
        laid
    }
}

struct PlotBlock {
    cache: Cache,
}

/// The editor's widest text column, in pixels (as for charts).
const READING_WIDTH: f32 = 696.0;

impl CodeBlockRenderer for PlotBlock {
    fn render(&self, code: &str, _md: &MarkdownRenderer, _window: &mut Window, cx: &mut App) -> AnyElement {
        let spec = match syntax::parse(code) {
            Ok(s) => s,
            Err(e) => return div().text_sm().text_color(cx.theme().danger).child(format!("Graph: {e}")).into_any_element(),
        };
        let avail = crate::atoms::CONTENT_WIDTH.with(|c| c.get()).clamp(200.0, crate::atoms::MAX_IMAGE_WIDTH);
        let (w, h) = size_for(&spec, avail);
        let theme = cx.theme();
        let pal = Palette { fg: rgba_of(theme.foreground), bg: rgba_of(theme.background) };
        let laid = self.cache.get(code, w, pal, || layout(&spec, w, h, pal));
        let prims = Rc::new(laid.0.clone());
        let danger = theme.danger;
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .py_2()
            .child(div().border_1().border_color(theme.border).rounded_sm().overflow_hidden().child(super::draw::canvas_of(prims, theme.font_family.clone()).w(px(w)).h(px(h))))
            .children(laid.1.iter().map(|e| div().text_sm().text_color(danger).child(e.clone())))
            .into_any_element()
    }

    fn export_typst(&self, code: &str, _md: &dyn Fn(&str) -> String) -> Option<String> {
        let spec = syntax::parse(code).ok()?;
        let (w, h) = size_for(&spec, READING_WIDTH);
        let pal = Palette { fg: Rgba(0x22, 0x22, 0x22, 1.0), bg: Rgba(255, 255, 255, 1.0) };
        let (prims, _) = layout(&spec, w, h, pal);
        let graph = to_typst(&prims, w, h);
        Some(format!(
            "#block(width: 100%, inset: (y: 8 * u_), align(center, layout(size => scale(calc.min(size.width, {READING_WIDTH} * u_) / {READING_WIDTH:.1}pt * 100%, origin: top + left, reflow: true, box(stroke: 0.5pt + luma(200), {graph})))))"
        ))
    }
}

pub struct Plots {
    manifest: PluginManifest,
    vault: std::path::PathBuf,
}

impl Plots {
    pub fn new(vault: &std::path::Path) -> Self {
        Self {
            manifest: PluginManifest {
                id: "plots",
                name: "Plots",
                version: "0.1.0",
                description: "Draws ```desmos-graph blocks (the Desmos plugin's syntax): functions, implicit curves, shaded inequalities and points, also in PDF export.",
                enabled_by_default: true,
                settings: vec![
                    SettingSpec {
                        key: "obsidianCache",
                        label: "Keep Obsidian's graph cache",
                        description: "Save each graph as the SVG the Desmos plugin for Obsidian looks for, so Obsidian shows it instantly and offline. The file of a graph you edit or delete is moved to the trash. Automatic: on when the Desmos plugin is set to cache graphs in the filesystem.",
                        kind: SettingKind::Choice(vec![("auto", "Automatic"), ("on", "On"), ("off", "Off")]),
                        default: Value::from("auto"),
                    },
                    SettingSpec {
                        key: "cacheFolder",
                        label: "Graph cache folder",
                        description: "Folder for the cached graphs, relative to the vault. Empty: the folder the Desmos plugin uses (desmos-graphs if it has none).",
                        kind: SettingKind::Text,
                        default: Value::from(""),
                    },
                ],
                code_languages: &["desmos-graph"],
            },
            vault: vault.to_path_buf(),
        }
    }
}

struct CacheKeeper(obsidian::Config);

impl VaultListener for CacheKeeper {
    fn modified(&self, path: &str, old: Option<&str>, new: &str, external: bool, _cx: &mut App) {
        // Obsidian keeps its own cache when it is the one editing
        if external || !path.ends_with(".md") || !(new.contains("desmos-graph") || old.is_some_and(|o| o.contains("desmos-graph"))) {
            return;
        }
        let (cfg, old, new) = (self.0.clone(), old.map(String::from), new.to_string());
        std::thread::spawn(move || {
            if let Err(e) = obsidian::on_saved(&cfg, old.as_deref(), &new) {
                log::warn!("graph cache: {e}");
            }
        });
    }
}

impl Plugin for Plots {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, settings: &Map<String, Value>, reg: &mut Registrar) {
        reg.code_block_renderer("desmos-graph", PlotBlock { cache: Cache::default() });
        let text = |k: &str| settings.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let Some(cfg) = obsidian::Config::resolve(&self.vault, &text("obsidianCache"), &text("cacheFolder")) else { return };
        reg.vault_listener(Rc::new(CacheKeeper(cfg.clone())));
        reg.command(Command {
            id: "clean-graph-cache".into(),
            name: "Plots: Remove unused graphs from the Obsidian cache folder".into(),
            hotkey: None,
            run: Rc::new(move |a: &mut ActionCtx| {
                let orphans = cfg.orphans();
                let n = cfg.remove(&orphans);
                let msg = match (orphans.len(), n) {
                    (0, _) => format!("No unused graphs in {}.", cfg.folder),
                    (o, n) if n == o => format!("Moved {n} unused graph(s) from {} to the trash.", cfg.folder),
                    (o, n) => format!("Moved {n} of {o} unused graph(s) from {} to the trash; the rest could not be removed.", cfg.folder),
                };
                a.window.push_notification(msg, a.cx);
            }),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::api::CodeBlockRenderer;
    use super::{layout, syntax, Cache, Palette, PlotBlock, Prim, Rgba, CURVE_WIDTH};

    const PAL: Palette = Palette { fg: Rgba(0, 0, 0, 1.0), bg: Rgba(255, 255, 255, 1.0) };

    fn count(p: &[Prim], f: fn(&Prim) -> bool) -> usize {
        p.iter().filter(|x| f(x)).count()
    }

    #[test]
    fn piecewise_function_draws_three_pieces() {
        let spec = syntax::parse("left=-2; right=2;\ntop=2; bottom=-2;\n---\ny=0|x<0\ny=2x|x\\geq 0|x\\leq \\frac 1 2\ny=1|x>\\frac 1 2\n").unwrap();
        let (p, errs) = layout(&spec, 600.0, 400.0, PAL);
        assert!(errs.is_empty(), "{errs:?}");
        let curves = count(&p, |x| matches!(x, Prim::Path { width, .. } if *width == CURVE_WIDTH));
        assert_eq!(curves, 3);
        assert!(p.iter().any(|x| matches!(x, Prim::Text { text, .. } if text == "1")));
    }

    #[test]
    fn inequalities_shade_and_dash_strict_boundaries() {
        let spec = syntax::parse("left=-1;right=2;\ntop=2; bottom=-1;\n---\ny<-x+1|x>0|x<1|y>0\nx^2+y^2\\leq 1|y\\geq 0\n").unwrap();
        let (p, errs) = layout(&spec, 600.0, 400.0, PAL);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(count(&p, |x| matches!(x, Prim::Area { .. })), 2);
        assert!(p.iter().any(|x| matches!(x, Prim::Path { dash: Some(_), .. })), "strict boundary dashed");
        assert!(p.iter().any(|x| matches!(x, Prim::Path { dash: None, width, .. } if *width == CURVE_WIDTH)), "≤ boundary solid");
    }

    #[test]
    fn points_definitions_and_errors() {
        let spec = syntax::parse("a=2\n(a, 1)|label|open\ny=ax|red\ny=\\foo\n").unwrap();
        let (p, errs) = layout(&spec, 600.0, 400.0, PAL);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(p.iter().any(|x| matches!(x, Prim::Text { text, .. } if text == "(2, 1)")));
        assert!(p.iter().any(|x| matches!(x, Prim::Path { color, .. } if *color == Rgba(0xff, 0, 0, 1.0))));
    }

    #[test]
    fn exports_as_typst_curves() {
        let t = PlotBlock { cache: Cache::default() }.export_typst("y<x\n", &|s| s.to_string()).unwrap();
        assert!(t.contains("curve(fill:") && t.contains("even-odd") && t.contains("dash:"), "{t}");
    }

    /// Every block in the fixture vault parses, has no errors, and lays out quickly.
    #[test]
    fn vault_blocks_render() {
        let root = std::env::var("VAULT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("dev/vault-fixture"));
        if !root.is_dir() {
            eprintln!("no fixture vault; skipped");
            return;
        }
        let mut stack = vec![root];
        let mut n = 0;
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.file_name().is_some_and(|f| f.to_string_lossy().starts_with('.')) {
                    continue;
                }
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "md") {
                    let text = std::fs::read_to_string(&p).unwrap_or_default();
                    for block in text.split("```desmos-graph").skip(1) {
                        let code = block.split("```").next().unwrap_or_default().trim_start_matches(['\r', '\n']);
                        let spec = syntax::parse(code).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                        let t = std::time::Instant::now();
                        let (_, errs) = layout(&spec, 600.0, 400.0, PAL);
                        assert!(errs.is_empty(), "{}: {errs:?}", p.display());
                        eprintln!("{:>6.2} ms  {}", t.elapsed().as_secs_f64() * 1e3, p.display());
                        n += 1;
                    }
                }
            }
        }
        eprintln!("{n} graphs");
    }
}
