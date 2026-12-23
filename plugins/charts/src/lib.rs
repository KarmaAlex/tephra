//! Charts (compatible with the community plugin "Obsidian Charts"): ```` ```chart ```` blocks with
//! its YAML syntax, for `bar` and `line` charts (several series, `labels`, `beginAtZero`, `fill`,
//! `width`, `labelColors`, `bestFit`).

use tephra_plugin_api::{export_plugin, Align, BlockRequest, Figure, Output, Plugin, Prim, Rgba};

pub struct Charts;

export_plugin!(Charts);

impl Plugin for Charts {
    fn render_block(request: &BlockRequest) -> Output {
        let spec = match parse(&request.code) {
            Ok(s) if s.kind == "bar" || s.kind == "line" => s,
            Ok(s) => return Output::Message { text: format!("Chart type \"{}\" is not supported yet (bar and line are).", s.kind), error: false },
            Err(e) => return Output::Message { text: format!("Chart: {e}"), error: true },
        };
        let width = request.width * spec.width;
        let height = width / 2.0;
        Output::Figure(Figure { width, height, prims: layout(&spec, width, height, request.colors.muted, request.colors.line), ..Default::default() })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub title: String,
    pub data: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub kind: String,
    pub labels: Vec<String>,
    pub series: Vec<Series>,
    pub begin_at_zero: bool,
    pub fill: bool,
    /// Share of the available width, 0..1.
    pub width: f32,
    pub label_colors: bool,
    pub best_fit: bool,
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    s.strip_prefix('"').and_then(|x| x.strip_suffix('"')).or_else(|| s.strip_prefix('\'').and_then(|x| x.strip_suffix('\''))).unwrap_or(s).to_string()
}

/// `[a, "b, c", 3]` → items.
fn inline_list(s: &str) -> Vec<String> {
    let s = s.trim().trim_start_matches('[').trim_end_matches(']');
    let mut out = Vec::new();
    let (mut cur, mut quote) = (String::new(), None);
    for ch in s.chars() {
        match (ch, quote) {
            ('"' | '\'', None) => quote = Some(ch),
            (c, Some(q)) if c == q => quote = None,
            (',', None) => out.push(unquote(&std::mem::take(&mut cur))),
            (c, _) => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(unquote(&cur));
    }
    out
}

/// The subset of YAML the Charts plugin's blocks use: `key: value`, inline `[…]` lists, block
/// `- item` lists, and `series:` as a list of `title`/`data` maps.
pub fn parse(src: &str) -> Result<Spec, String> {
    // a block indented as a whole reads like an
    // unindented one: the first line's indentation comes off every line
    let first = src.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let pre = &first[..first.len() - first.trim_start().len()];
    let dedented: String = src.lines().map(|l| l.strip_prefix(pre).unwrap_or(l)).collect::<Vec<_>>().join("\n");
    let src = dedented.as_str();
    let mut kind = String::new();
    let mut labels = Vec::new();
    let mut series: Vec<Series> = Vec::new();
    let mut flags: std::collections::HashMap<String, String> = Default::default();
    let mut section: Option<&str> = None;
    for raw in src.lines() {
        if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
            continue;
        }
        let indented = raw.starts_with([' ', '\t']);
        let line = raw.trim();
        if !indented {
            let (k, v) = line.split_once(':').ok_or_else(|| format!("not a \"key: value\" line: {line}"))?;
            let v = v.trim();
            section = None;
            match k.trim() {
                "type" => kind = unquote(v),
                "labels" if v.is_empty() => section = Some("labels"),
                "labels" => labels = inline_list(v),
                "series" => section = Some("series"),
                other => {
                    flags.insert(other.to_string(), unquote(v));
                }
            }
            continue;
        }
        match section {
            Some("labels") => labels.push(unquote(line.trim_start_matches('-').trim())),
            Some("series") => {
                let item = line.strip_prefix('-').map(str::trim);
                if item.is_some() || series.is_empty() {
                    series.push(Series { title: String::new(), data: Vec::new() });
                }
                let kv = item.unwrap_or(line);
                if let Some((k, v)) = kv.split_once(':') {
                    let s = series.last_mut().expect("pushed");
                    match k.trim() {
                        "title" => s.title = unquote(v),
                        "data" => s.data = inline_list(v).iter().map(|x| x.trim().parse::<f64>().unwrap_or(f64::NAN)).collect(),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if kind.is_empty() {
        return Err("no chart type".into());
    }
    let flag = |k: &str, d: bool| flags.get(k).map(|v| v == "true").unwrap_or(d);
    let width = flags.get("width").and_then(|w| w.trim_end_matches('%').parse::<f32>().ok()).map(|w| (w / 100.0).clamp(0.1, 1.0)).unwrap_or(1.0);
    Ok(Spec { kind, labels, series, begin_at_zero: flag("beginAtZero", false), fill: flag("fill", false), width, label_colors: flag("labelColors", false), best_fit: flag("bestFit", false) })
}

/// Chart.js's default colours (what the plugin shows): (r, g, b).
const PALETTE: [(u8, u8, u8); 6] = [(255, 99, 132), (54, 162, 235), (255, 206, 86), (75, 192, 192), (153, 102, 255), (255, 159, 64)];

/// Round tick step for a range (1, 2, 5 × 10ⁿ).
fn nice_step(range: f64, ticks: usize) -> f64 {
    let raw = (range / ticks as f64).max(1e-9);
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    let n = if f <= 1.0 { 1.0 } else if f <= 2.0 { 2.0 } else if f <= 5.0 { 5.0 } else { 10.0 };
    n * mag
}

fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 { format!("{}", v.round() as i64) } else { format!("{:.2}", v).trim_end_matches('0').trim_end_matches('.').to_string() }
}

/// Lays the chart out in a `w`×`h` box. `fg`/`grid` are the text and grid colours.
pub fn layout(s: &Spec, w: f32, h: f32, fg: Rgba, grid: Rgba) -> Vec<Prim> {
    let mut out = Vec::new();
    let font = (h / 22.0).clamp(7.0, 12.0);
    // legend
    let legend_h = if s.series.iter().any(|x| !x.title.is_empty()) { font * 2.0 } else { 0.0 };
    let mut lx = w / 2.0 - s.series.iter().map(|x| x.title.len() as f32 * font * 0.55 + font * 2.5).sum::<f32>() / 2.0;
    for (i, ser) in s.series.iter().enumerate() {
        let (r, g, b) = PALETTE[i % PALETTE.len()];
        out.push(Prim::Rect { x: lx, y: font * 0.4, w: font * 1.6, h: font, fill: Rgba(r, g, b, 0.25), stroke: Some(Rgba(r, g, b, 1.0)) });
        out.push(Prim::Text { x: lx + font * 2.0, y: font * 0.2, text: ser.title.clone(), size: font, color: fg, align: Align::Left });
        lx += ser.title.len() as f32 * font * 0.55 + font * 2.5;
    }
    // value range and ticks
    let vals: Vec<f64> = s.series.iter().flat_map(|x| x.data.iter().copied()).filter(|v| v.is_finite()).collect();
    let (mut lo, mut hi) = vals.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    if vals.is_empty() {
        (lo, hi) = (0.0, 1.0);
    }
    if s.begin_at_zero || s.kind == "bar" {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    if hi - lo < 1e-9 {
        hi = lo + 1.0;
    }
    let step = nice_step(hi - lo, 5);
    let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
    let ticks: Vec<f64> = (0..=((hi - lo) / step).round() as usize).map(|i| lo + i as f64 * step).collect();
    let left = ticks.iter().map(|t| fmt_num(*t).len()).max().unwrap_or(1) as f32 * font * 0.6 + font;
    let (top, bottom) = (legend_h + font * 0.5, h - font * 2.0);
    let (x0, x1) = (left, w - font * 0.5);
    let y_of = |v: f64| bottom - ((v - lo) / (hi - lo)) as f32 * (bottom - top);
    for t in &ticks {
        let y = y_of(*t);
        out.push(Prim::Line { pts: vec![(x0, y), (x1, y)], color: grid, width: 0.6 });
        out.push(Prim::Text { x: x0 - font * 0.4, y: y - font * 0.6, text: fmt_num(*t), size: font, color: fg, align: Align::Right });
    }
    let n = s.labels.len().max(s.series.iter().map(|x| x.data.len()).max().unwrap_or(0)).max(1);
    let slot = (x1 - x0) / n as f32;
    for i in 0..n {
        let label = s.labels.get(i).cloned().unwrap_or_default();
        out.push(Prim::Text { x: x0 + slot * (i as f32 + 0.5), y: bottom + font * 0.4, text: label, size: font, color: fg, align: Align::Center });
    }
    match s.kind.as_str() {
        "bar" => {
            let k = s.series.len().max(1) as f32;
            let bw = slot * 0.8 / k;
            for (si, ser) in s.series.iter().enumerate() {
                for (i, v) in ser.data.iter().enumerate().filter(|(_, v)| v.is_finite()) {
                    let (r, g, b) = if s.label_colors && s.series.len() == 1 { PALETTE[i % PALETTE.len()] } else { PALETTE[si % PALETTE.len()] };
                    let x = x0 + slot * i as f32 + slot * 0.1 + bw * si as f32;
                    let (ya, yb) = (y_of(*v), y_of(0f64.clamp(lo, hi)));
                    out.push(Prim::Rect { x, y: ya.min(yb), w: bw, h: (yb - ya).abs(), fill: Rgba(r, g, b, 0.25), stroke: Some(Rgba(r, g, b, 1.0)) });
                }
            }
        }
        _ => {
            for (si, ser) in s.series.iter().enumerate() {
                let (r, g, b) = PALETTE[si % PALETTE.len()];
                let pts: Vec<(f32, f32)> = ser.data.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, v)| (x0 + slot * (i as f32 + 0.5), y_of(*v))).collect();
                if s.fill && pts.len() > 1 {
                    let base = y_of(lo.max(0f64.min(hi)));
                    let mut poly = pts.clone();
                    poly.push((pts[pts.len() - 1].0, base));
                    poly.push((pts[0].0, base));
                    out.push(Prim::Polygon { pts: poly, fill: Rgba(r, g, b, 0.25) });
                }
                out.push(Prim::Line { pts: pts.clone(), color: Rgba(r, g, b, 1.0), width: 2.0 });
                for (x, y) in &pts {
                    out.push(Prim::Rect { x: x - 2.5, y: y - 2.5, w: 5.0, h: 5.0, fill: Rgba(r, g, b, 1.0), stroke: None });
                }
            }
        }
    }
    if s.best_fit {
        if let Some(ser) = s.series.first() {
            let pts: Vec<(f64, f64)> = ser.data.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, v)| (i as f64, *v)).collect();
            if pts.len() > 1 {
                let m = pts.len() as f64;
                let (sx, sy) = pts.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
                let sxx: f64 = pts.iter().map(|(x, _)| x * x).sum();
                let sxy: f64 = pts.iter().map(|(x, y)| x * y).sum();
                let slope = (m * sxy - sx * sy) / (m * sxx - sx * sx);
                let icpt = (sy - slope * sx) / m;
                let at = |i: f64| (x0 + slot * (i as f32 + 0.5), y_of(icpt + slope * i));
                out.push(Prim::Line { pts: vec![at(0.0), at((n - 1) as f64)], color: Rgba(120, 120, 120, 1.0), width: 1.5 });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{layout, parse, Charts};
    use tephra_plugin_api::{Figure, BlockRequest, Colors, Output, Plugin as _, Prim, Rgba};

    #[test]
    fn parses_the_plugins_syntax() {
        let s = parse("type: bar\nlabels: [Mon, \"Tue, late\", Wed]\nseries:\n  - title: A\n    data: [1, 2.5, 3]\n  - title: B\n    data: [3,2,1]\ntension: 0.2\nwidth: 80%\nbeginAtZero: true\nbestFit: false\nbestFitTitle: undefined\n").unwrap();
        assert_eq!(s.kind, "bar");
        assert_eq!(s.labels, vec!["Mon", "Tue, late", "Wed"]);
        assert_eq!(s.series.len(), 2);
        assert_eq!(s.series[0].data, vec![1.0, 2.5, 3.0]);
        assert_eq!(s.series[1].title, "B");
        assert!((s.width - 0.8).abs() < 1e-6 && s.begin_at_zero && !s.best_fit);
        let b = parse("type: line\nlabels:\n  - x\n  - y\nseries:\n  - data: [1, 2]\n").unwrap();
        assert_eq!(b.labels, vec!["x", "y"]);
        assert!(parse("labels: [a]").is_err());
        // a block indented as a whole, tabs and all
        let t = parse("\ttype: bar\n\tlabels: [1, 2]\n\tseries:\n\t\t- title: s\n\t\t  data: [0, 3]\n").unwrap();
        assert_eq!((t.kind.as_str(), t.labels.len(), t.series[0].data.clone()), ("bar", 2, vec![0.0, 3.0]));
    }

    #[test]
    fn layout_draws_every_value() {
        let s = parse("type: bar\nlabels: [a, b]\nseries:\n  - title: S\n    data: [1, 4]\n  - title: T\n    data: [2, 3]\n").unwrap();
        let p = layout(&s, 400.0, 200.0, Rgba(0, 0, 0, 1.0), Rgba(200, 200, 200, 1.0));
        let bars: Vec<&Prim> = p.iter().filter(|x| matches!(x, Prim::Rect { stroke: Some(_), w, .. } if *w > 20.0)).collect();
        assert_eq!(bars.len(), 4, "two series × two labels");
        // taller value, taller bar
        let height = |i: usize| if let Prim::Rect { h, .. } = bars[i] { *h } else { 0.0 };
        assert!(height(1) > height(0));
        assert!(p.iter().any(|x| matches!(x, Prim::Text { text, .. } if text == "a")), "labels");
        let l = parse("type: line\nlabels: [a, b, c]\nseries:\n  - title: S\n    data: [1, 2, 3]\nfill: true\nbestFit: true\n").unwrap();
        let p = layout(&l, 400.0, 200.0, Rgba(0, 0, 0, 1.0), Rgba(200, 200, 200, 1.0));
        assert!(p.iter().any(|x| matches!(x, Prim::Polygon { .. })), "fill");
    }

    #[test]
    fn a_block_becomes_a_figure_or_a_message() {
        let colors = Colors { text: Rgba(0, 0, 0, 1.0), muted: Rgba(90, 90, 90, 1.0), line: Rgba(200, 200, 200, 1.0), background: Rgba(255, 255, 255, 1.0) };
        let render = |code: &str| Charts::render_block(&BlockRequest { language: "chart".into(), code: code.into(), width: 600.0, colors, settings: Default::default() });
        assert!(matches!(render("type: bar\nwidth: 50%\n"), Output::Figure(Figure { width, height, .. }) if width == 300.0 && height == 150.0));
        assert!(matches!(render("type: pie\n"), Output::Message { error: false, .. }));
        assert!(matches!(render("labels: [a]\n"), Output::Message { error: true, .. }));
    }
}
