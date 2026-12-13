//! The obsidian-desmos graph cache, kept so Obsidian shows the same graphs instantly and
//! offline. That plugin looks for `<folder>/desmos-graph-<sha256>.svg`, hashing
//! `JSON.stringify({equations, settings})` of the parsed block, before it loads Desmos. Writing
//! that file under the same name lets Obsidian use it; deleting the files of graphs that no
//! longer exist keeps the folder from filling up with old revisions.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::super::draw::{Align, Prim, Rgba};
use super::syntax::{self, GraphSpec, LineStyle, PointStyle, SettingValue, Style};
use super::{layout, Palette};

const PREFIX: &str = "desmos-graph-";
const DEFAULT_FOLDER: &str = "desmos-graphs";

/// A number as JavaScript prints it.
fn js_num(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if v.fract() == 0.0 && v.abs() < 1e21 {
        return format!("{}", v as i128);
    }
    if v.abs() < 1e-6 {
        return format!("{v:e}");
    }
    format!("{v}")
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// The text upstream hashes, key for key and in the same order.
pub fn cache_key(spec: &GraphSpec) -> String {
    let eqs: Vec<String> = spec
        .equations
        .iter()
        .map(|e| {
            let mut fields = vec![format!("\"equation\":{}", js_str(&e.source))];
            for k in &e.order {
                let v = match *k {
                    "hidden" => "true".to_string(),
                    "line" => "false".to_string(),
                    "style" => js_str(match e.style {
                        Some(Style::Line(LineStyle::Solid)) => "SOLID",
                        Some(Style::Line(LineStyle::Dashed)) => "DASHED",
                        Some(Style::Line(LineStyle::Dotted)) => "DOTTED",
                        Some(Style::Point(PointStyle::Point)) => "POINT",
                        Some(Style::Point(PointStyle::Open)) => "OPEN",
                        Some(Style::Point(PointStyle::Cross)) => "CROSS",
                        None => "",
                    }),
                    "color" => js_str(e.color.as_deref().unwrap_or_default()),
                    "label" => js_str(e.label.as_deref().unwrap_or_default()),
                    _ => format!("[{}]", e.restrictions.iter().map(|r| js_str(r)).collect::<Vec<_>>().join(",")),
                };
                fields.push(format!("\"{k}\":{v}"));
            }
            format!("{{{}}}", fields.join(","))
        })
        .collect();
    let settings: Vec<String> = spec
        .settings
        .raw
        .iter()
        .map(|(k, v)| {
            let v = match v {
                SettingValue::Number(n) => js_num(*n),
                SettingValue::Bool(b) => b.to_string(),
                SettingValue::Text(t) => js_str(t),
            };
            format!("{}:{v}", js_str(k))
        })
        .collect();
    format!("{{\"equations\":[{}],\"settings\":{{{}}}}}", eqs.join(","), settings.join(","))
}

pub fn file_name(spec: &GraphSpec) -> String {
    let hash = Sha256::digest(cache_key(spec).as_bytes());
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    format!("{PREFIX}{hex}.svg")
}

/// The contents of every ```` ```desmos-graph ```` block in a note, as Obsidian passes them.
pub fn blocks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut open: Option<(String, Vec<&str>)> = None;
    for line in text.lines() {
        let t = line.trim_start();
        match &mut open {
            None => {
                let fence: String = t.chars().take_while(|c| *c == '`' || *c == '~').collect();
                if fence.len() >= 3 && t[fence.len()..].trim() == "desmos-graph" {
                    open = Some((fence, Vec::new()));
                }
            }
            Some((fence, body)) => {
                if t.starts_with(fence.as_str()) && t.trim_end().chars().all(|c| c == fence.chars().next().unwrap()) {
                    out.push(body.join("\n"));
                    open = None;
                } else {
                    body.push(line);
                }
            }
        }
    }
    out
}

/// Cache file names for the graphs of a note (blocks that don't parse have none).
pub fn names_in(text: &str) -> Vec<(String, GraphSpec)> {
    blocks(text).iter().filter_map(|b| syntax::parse(b).ok()).map(|s| (file_name(&s), s)).collect()
}

fn hex(c: &Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The graph as a standalone SVG at its own width and height, on white as Desmos draws it.
pub fn svg(spec: &GraphSpec) -> String {
    let (w, h) = (spec.settings.width as f32, spec.settings.height as f32);
    let pal = Palette { fg: Rgba(0, 0, 0, 1.0), bg: Rgba(255, 255, 255, 1.0) };
    let (prims, _) = layout(spec, w, h, pal);
    let pts = |p: &[(f32, f32)]| p.iter().map(|(x, y)| format!("{x:.2},{y:.2}")).collect::<Vec<_>>().join(" L ");
    let mut s = format!("<svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\"><rect width=\"{w}\" height=\"{h}\" fill=\"white\"/>");
    for prim in &prims {
        match prim {
            Prim::Rect { x, y, w, h, fill, stroke } => {
                let st = stroke.map(|k| format!(" stroke=\"{}\"", hex(&k))).unwrap_or_default();
                s += &format!("<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"{}\" fill-opacity=\"{}\"{st}/>", hex(fill), fill.3);
            }
            Prim::Line { pts: p, color, width } | Prim::Path { pts: p, color, width, .. } => {
                if p.len() < 2 {
                    continue;
                }
                let dash = match prim {
                    Prim::Path { dash: Some((on, off)), .. } => format!(" stroke-dasharray=\"{on} {off}\""),
                    _ => String::new(),
                };
                s += &format!("<path d=\"M {}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{}\" stroke-width=\"{width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{dash}/>", pts(p), hex(color), color.3);
            }
            Prim::Polygon { pts: p, fill } => {
                s += &format!("<path d=\"M {} Z\" fill=\"{}\" fill-opacity=\"{}\"/>", pts(p), hex(fill), fill.3);
            }
            Prim::Area { rings, fill } => {
                let d: Vec<String> = rings.iter().filter(|r| r.len() > 2).map(|r| format!("M {} Z", pts(r))).collect();
                s += &format!("<path d=\"{}\" fill=\"{}\" fill-opacity=\"{}\" fill-rule=\"evenodd\"/>", d.join(" "), hex(fill), fill.3);
            }
            Prim::Text { x, y, text, size, color, align } => {
                let anchor = match align {
                    Align::Left => "start",
                    Align::Center => "middle",
                    Align::Right => "end",
                };
                s += &format!(
                    "<text x=\"{x}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{size}\" fill=\"{}\" fill-opacity=\"{}\" text-anchor=\"{anchor}\" dominant-baseline=\"central\">{}</text>",
                    y + size * 0.65,
                    hex(color),
                    color.3,
                    esc(text)
                );
            }
        }
    }
    s += "</svg>";
    s
}

/// Where the cache lives and whether it is kept.
#[derive(Clone, Debug)]
pub struct Config {
    pub vault: PathBuf,
    pub folder: String,
}

impl Config {
    /// `mode`: "on", "off" or "auto" (keep it when obsidian-desmos is set to cache graphs in
    /// the filesystem). `folder`: empty = the folder obsidian-desmos is set to use.
    pub fn resolve(vault: &Path, mode: &str, folder: &str) -> Option<Config> {
        let upstream = std::fs::read_to_string(vault.join(".obsidian/plugins/obsidian-desmos/data.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
        let cache = upstream.as_ref().and_then(|v| v.get("cache"));
        let upstream_on = cache.is_some_and(|c| c.get("enabled").and_then(|v| v.as_bool()) != Some(false) && c.get("location").and_then(|v| v.as_str()) == Some("Filesystem"));
        let on = match mode {
            "on" => true,
            "off" => false,
            _ => upstream_on,
        };
        if !on {
            return None;
        }
        let folder = Some(folder.trim().trim_matches('/'))
            .filter(|f| !f.is_empty())
            .map(String::from)
            .or_else(|| cache.and_then(|c| c.get("directory")).and_then(|v| v.as_str()).map(|s| s.trim().trim_matches('/').to_string()).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| DEFAULT_FOLDER.to_string());
        // never inside the app folders, never outside the vault
        if folder.split('/').any(|p| p == ".." || p == ".obsidian" || p == ".tephra") {
            return None;
        }
        Some(Config { vault: vault.to_path_buf(), folder })
    }

    fn dir(&self) -> PathBuf {
        self.vault.join(&self.folder)
    }

    /// Writes the graphs of `text` that have no file yet.
    pub fn write_missing(&self, text: &str) -> std::io::Result<usize> {
        let mut n = 0;
        for (name, spec) in names_in(text) {
            let path = self.dir().join(&name);
            if path.exists() {
                continue;
            }
            std::fs::create_dir_all(self.dir())?;
            let tmp = path.with_extension("svg.tephra-tmp");
            std::fs::write(&tmp, svg(&spec))?;
            std::fs::rename(&tmp, &path)?;
            n += 1;
        }
        Ok(n)
    }

    /// Cache file names that some note in the vault still uses.
    pub fn referenced(&self) -> HashSet<String> {
        let mut used = HashSet::new();
        let mut stack = vec![self.vault.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if e.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "md") {
                    if let Ok(t) = std::fs::read_to_string(&p) {
                        if t.contains("desmos-graph") {
                            used.extend(names_in(&t).into_iter().map(|(n, _)| n));
                        }
                    }
                }
            }
        }
        used
    }

    /// Moves the given cache files to the trash unless a note still uses them. Only names of
    /// the cache's own form are touched.
    pub fn remove_unused(&self, names: &[String]) -> usize {
        if names.is_empty() {
            return 0;
        }
        let used = self.referenced();
        names.iter().filter(|n| is_cache_name(n) && !used.contains(*n)).filter(|n| trash_file(&self.dir().join(n))).count()
    }

    /// Every cache file no note uses.
    pub fn orphans(&self) -> Vec<String> {
        let used = self.referenced();
        let mut out: Vec<String> = std::fs::read_dir(self.dir()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| is_cache_name(n) && !used.contains(n)).collect();
        out.sort();
        out
    }

    pub fn remove(&self, names: &[String]) -> usize {
        names.iter().filter(|n| is_cache_name(n)).filter(|n| trash_file(&self.dir().join(n))).count()
    }
}

fn trash_file(p: &Path) -> bool {
    p.is_file() && trash::delete(p).is_ok()
}

fn is_cache_name(n: &str) -> bool {
    n.strip_prefix(PREFIX).and_then(|r| r.strip_suffix(".svg")).is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// After a note is saved: write files for its new graphs and remove those of the graphs that
/// were edited away (unless another note has the same graph).
pub fn on_saved(cfg: &Config, old: Option<&str>, new: &str) -> std::io::Result<()> {
    cfg.write_missing(new)?;
    if let Some(old) = old {
        let now: HashSet<String> = names_in(new).into_iter().map(|(n, _)| n).collect();
        let gone: Vec<String> = names_in(old).into_iter().map(|(n, _)| n).filter(|n| !now.contains(n)).collect();
        cfg.remove_unused(&gone);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_matches_upstreams_json() {
        let s = syntax::parse("left=-2; right=2;\ntop=2; bottom=-0.5;\n---\ny=0|x<0|red\ny=2x|dashed|x\\geq 0|label:f\n").unwrap();
        assert_eq!(
            cache_key(&s),
            r##"{"equations":[{"equation":"y=0","restrictions":["x<0"],"color":"#ff0000"},{"equation":"y=2x","style":"DASHED","restrictions":["x\\geq 0"],"label":"f"}],"settings":{"left":-2,"right":2,"top":2,"bottom":-0.5}}"##
        );
        assert_eq!(cache_key(&syntax::parse("y=x").unwrap()), r#"{"equations":[{"equation":"y=x"}],"settings":{}}"#);
        assert!(is_cache_name(&file_name(&s)));
    }

    #[test]
    fn finds_blocks_and_writes_svg() {
        let t = "a\n```desmos-graph\nleft=0\n---\ny=x\n```\n````desmos-graph\ny<x\n````\n```python\nx\n```\n";
        assert_eq!(blocks(t), vec!["left=0\n---\ny=x".to_string(), "y<x".to_string()]);
        let s = svg(&syntax::parse("y<x|dashed\n(1,2)|label").unwrap());
        assert!(s.starts_with("<svg") && s.contains("fill-rule=\"evenodd\"") && s.contains("stroke-dasharray") && s.contains("(1, 2)"), "{s}");
    }

    #[test]
    fn saving_replaces_the_edited_graphs_file() {
        let dir = std::env::temp_dir().join(format!("tephra-plots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Config::resolve(&dir, "on", "").unwrap();
        assert_eq!(cfg.folder, "desmos-graphs");
        let v1 = "```desmos-graph\ny=x\n```\n";
        let v2 = "```desmos-graph\ny=2x\n```\n";
        std::fs::write(dir.join("n.md"), v1).unwrap();
        on_saved(&cfg, None, v1).unwrap();
        let f1 = cfg.dir().join(&names_in(v1)[0].0);
        assert!(f1.is_file());
        std::fs::write(dir.join("n.md"), v2).unwrap();
        on_saved(&cfg, Some(v1), v2).unwrap();
        assert!(!f1.exists(), "old revision removed");
        assert!(cfg.dir().join(&names_in(v2)[0].0).is_file());
        // a graph another note still uses is kept
        std::fs::write(dir.join("other.md"), v2).unwrap();
        std::fs::write(dir.join("n.md"), v1).unwrap();
        on_saved(&cfg, Some(v2), v1).unwrap();
        assert!(cfg.dir().join(&names_in(v2)[0].0).is_file());
        assert!(Config::resolve(&dir, "off", "").is_none());
        assert!(Config::resolve(&dir, "auto", "").is_none(), "no obsidian-desmos settings");
        assert!(Config::resolve(&dir, "on", "../x").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Unedited graphs in the fixture vault hash to the files Obsidian already wrote.
    #[test]
    fn hashes_match_obsidians_cache() {
        let root = std::env::var("VAULT").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("dev/vault-fixture"));
        let Some(cfg) = Config::resolve(&root, "auto", "") else {
            eprintln!("no fixture vault with an obsidian-desmos filesystem cache; skipped");
            return;
        };
        let used = cfg.referenced();
        let found = used.iter().filter(|n| cfg.dir().join(n).is_file()).count();
        eprintln!("{found} of {} graphs have Obsidian's cache file", used.len());
        assert_eq!(found, used.len(), "every graph Obsidian has rendered has its file under the same name");
    }
}
