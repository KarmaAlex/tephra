//! The pictures that a community plugin for Obsidian keeps of its blocks, kept up to date so that
//! Obsidian shows the same blocks at once and offline (obsidian-desmos and its graphs, for
//! example). That plugin looks for `<folder>/<prefix><sha256>.svg` before it draws. An external
//! plugin says what is hashed and draws the figure; the files are written and removed here.
//! Removing those of blocks that no longer exist keeps old revisions from filling the folder.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::App;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use tephra_plugin_api::{Colors, Figure, ObsidianCache, Output};

use super::api::*;
use super::draw::{Align, Prim, Rgba};
use super::external::Wasm;

/// A block is drawn at the size it asks for, not to fit a column.
const ANY_WIDTH: f32 = 100_000.0;

/// The settings of a plugin with a picture cache.
pub fn settings() -> [SettingSpec; 2] {
    [
        SettingSpec {
            key: "obsidianCache",
            label: "Save graphs for Obsidian",
            description: "Save an image of each graph for the Desmos plugin in Obsidian, so it can be shown there at once and offline. Images of edited or deleted graphs are moved to the trash. With Automatic, images are saved if the Desmos plugin is set to cache graphs in the filesystem.",
            kind: SettingKind::Choice(vec![("auto", "Automatic"), ("on", "On"), ("off", "Off")]),
            default: Value::from("auto"),
        },
        SettingSpec {
            key: "cacheFolder",
            label: "Graph cache folder",
            description: "Where these images are saved, relative to the vault. Leave empty to use the folder set in the Desmos plugin, or desmos-graphs if none is set.",
            kind: SettingKind::Text,
            default: Value::from(""),
        },
    ]
}

/// Keeps the cache of `spec` while the plugin is on, unless it is off in the settings.
pub fn register(reg: &mut Registrar, vault: &Path, spec: &ObsidianCache, wasm: &Arc<Wasm>, languages: &'static [&'static str], settings: &Map<String, Value>) {
    let text = |k: &str| settings.get(k).and_then(Value::as_str).unwrap_or_default();
    let Some(cache) = Cache::resolve(vault, spec, text("obsidianCache"), text("cacheFolder"), wasm.clone(), languages) else { return };
    reg.vault_listener(Rc::new(Keeper(cache.clone())));
    reg.command(Command {
        id: "clean-graph-cache".into(),
        name: "Plots: Remove unused graphs from the Obsidian cache folder".into(),
        hotkey: None,
        run: Rc::new(move |a: &mut ActionCtx| {
            let folder = &cache.folder;
            let msg = match cache.remove_orphans() {
                Err(e) => format!("Nothing was removed: {e}."),
                Ok((0, _)) => format!("No unused graphs in {folder}."),
                Ok((o, n)) if n == o => format!("Moved {} from {folder} to the trash.", crate::ui::counted(n, "unused graph")),
                Ok((o, n)) => format!("Moved {n} of {} from {folder} to the trash. The rest could not be removed.", crate::ui::counted(o, "unused graph")),
            };
            a.window.push_notification(msg, a.cx);
        }),
    });
}

struct Keeper(Cache);

impl VaultListener for Keeper {
    fn modified(&self, path: &str, old: Option<&str>, new: &str, external: bool, _cx: &mut App) {
        // Obsidian keeps its own cache when it is the one editing
        if external || !path.ends_with(".md") || !(self.0.concerns(new) || old.is_some_and(|o| self.0.concerns(o))) {
            return;
        }
        let (cache, old, new) = (self.0.clone(), old.map(String::from), new.to_string());
        std::thread::spawn(move || {
            if let Err(e) = cache.on_saved(old.as_deref(), &new) {
                log::warn!("picture cache: {e}");
            }
        });
    }
}

/// The contents of every fenced code block of `language` in a note, as Obsidian passes them.
fn blocks(text: &str, language: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut open: Option<(String, Vec<&str>)> = None;
    for line in text.lines() {
        let t = line.trim_start();
        match &mut open {
            None => {
                let fence: String = t.chars().take_while(|c| *c == '`' || *c == '~').collect();
                if fence.len() >= 3 && t[fence.len()..].trim() == language {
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

fn hex(c: &Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The figure as a standalone SVG, on white.
fn svg(figure: &Figure) -> String {
    let (w, h, prims) = (figure.width, figure.height, &figure.prims);
    let pts = |p: &[(f32, f32)]| p.iter().map(|(x, y)| format!("{x:.2},{y:.2}")).collect::<Vec<_>>().join(" L ");
    let mut s = format!("<svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\"><rect width=\"{w}\" height=\"{h}\" fill=\"white\"/>");
    for prim in prims {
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

/// Where the cache lives, and what draws its pictures.
#[derive(Clone)]
struct Cache {
    vault: PathBuf,
    folder: String,
    prefix: String,
    languages: &'static [&'static str],
    wasm: Arc<Wasm>,
}

impl Cache {
    /// `mode`: "on", "off" or "auto" (keep it when the community plugin is set to cache in the
    /// filesystem). `folder`: empty = the folder that plugin is set to use.
    fn resolve(vault: &Path, spec: &ObsidianCache, mode: &str, folder: &str, wasm: Arc<Wasm>, languages: &'static [&'static str]) -> Option<Cache> {
        let upstream = std::fs::read_to_string(vault.join(".obsidian/plugins").join(&spec.plugin).join("data.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let cache = upstream.as_ref().and_then(|v| v.get("cache"));
        let upstream_on = cache.is_some_and(|c| c.get("enabled").and_then(Value::as_bool) != Some(false) && c.get("location").and_then(Value::as_str) == Some("Filesystem"));
        let on = match mode {
            "on" => true,
            "off" => false,
            _ => upstream_on,
        };
        if !on {
            return None;
        }
        let name = |s: &str| Some(s.trim().trim_matches('/').to_string()).filter(|s| !s.is_empty());
        let folder = name(folder).or_else(|| cache.and_then(|c| c.get("directory")).and_then(Value::as_str).and_then(name)).unwrap_or_else(|| spec.folder.clone());
        // never inside the app folders, never outside the vault
        if folder.split('/').any(|p| p == ".." || p == ".obsidian" || p == ".tephra") {
            return None;
        }
        Some(Cache { vault: vault.to_path_buf(), folder, prefix: spec.prefix.clone(), languages, wasm })
    }

    fn dir(&self) -> PathBuf {
        self.vault.join(&self.folder)
    }

    fn concerns(&self, text: &str) -> bool {
        self.languages.iter().any(|l| text.contains(l))
    }

    /// The file name, language and code of each picture in a note (a block with a mistake has
    /// none). An error means the plugin failed, so the list would be incomplete.
    fn pictures(&self, text: &str) -> Result<Vec<(String, &'static str, String)>, String> {
        let mut out = Vec::new();
        for language in self.languages {
            for code in blocks(text, language) {
                match self.wasm.cache_key(language, &code)? {
                    Some(key) => {
                        let hash: String = Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
                        out.push((format!("{}{hash}.svg", self.prefix), *language, code));
                    }
                    None => {}
                }
            }
        }
        Ok(out)
    }

    fn names(&self, text: &str) -> Result<HashSet<String>, String> {
        Ok(self.pictures(text)?.into_iter().map(|(n, _, _)| n).collect())
    }

    /// Writes the pictures of `text` that have no file yet.
    fn write_missing(&self, text: &str) -> Result<(), String> {
        for (name, language, code) in self.pictures(text)? {
            let path = self.dir().join(&name);
            if path.exists() {
                continue;
            }
            let (black, white) = (Rgba(0, 0, 0, 1.0), Rgba(255, 255, 255, 1.0));
            let colors = Colors { text: black, muted: black, line: black, background: white };
            let Output::Figure(figure) = self.wasm.render_block(language, &code, ANY_WIDTH, colors)? else { continue };
            let write = || {
                std::fs::create_dir_all(self.dir())?;
                let tmp = path.with_extension("svg.tephra-tmp");
                std::fs::write(&tmp, svg(&figure))?;
                std::fs::rename(&tmp, &path)
            };
            write().map_err(|e: std::io::Error| e.to_string())?;
        }
        Ok(())
    }

    /// The names that some note in the vault still uses.
    fn referenced(&self) -> Result<HashSet<String>, String> {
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
                    if let Some(t) = tephra_core::file::read_text(&p).ok().filter(|t| self.concerns(t)) {
                        used.extend(self.names(&t)?);
                    }
                }
            }
        }
        Ok(used)
    }

    /// Moves every picture no note uses to the trash: (unused, moved).
    fn remove_orphans(&self) -> Result<(usize, usize), String> {
        let used = self.referenced()?;
        let orphans: Vec<String> = std::fs::read_dir(self.dir()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| self.is_name(n) && !used.contains(n)).collect();
        Ok((orphans.len(), orphans.iter().filter(|n| trash_file(&self.dir().join(n))).count()))
    }

    /// Whether a file name has the cache's own form; no other file is touched.
    fn is_name(&self, n: &str) -> bool {
        n.strip_prefix(&self.prefix).and_then(|r| r.strip_suffix(".svg")).is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
    }

    /// After a note is saved: writes files for its new blocks and removes those of the blocks
    /// that were edited away, unless another note has the same block.
    fn on_saved(&self, old: Option<&str>, new: &str) -> Result<(), String> {
        self.write_missing(new)?;
        let Some(old) = old else { return Ok(()) };
        let now = self.names(new)?;
        let gone: Vec<String> = self.names(old)?.into_iter().filter(|n| !now.contains(n)).collect();
        if !gone.is_empty() {
            let used = self.referenced()?;
            for n in gone.iter().filter(|n| !used.contains(*n)) {
                trash_file(&self.dir().join(n));
            }
        }
        Ok(())
    }
}

fn trash_file(p: &Path) -> bool {
    p.is_file() && trash::delete(p).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(vault: &Path, mode: &str, folder: &str) -> Option<Cache> {
        let spec = ObsidianCache { plugin: "obsidian-desmos".into(), folder: "desmos-graphs".into(), prefix: "desmos-graph-".into() };
        let wasm = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release/plugins/plots/plugin.wasm");
        Cache::resolve(vault, &spec, mode, folder, Arc::new(Wasm::new("plots", wasm, Default::default())), &["desmos-graph"])
    }

    /// Whether `make plugins` has run.
    fn built() -> bool {
        let there = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release/plugins/plots").is_dir();
        if !there {
            eprintln!("skipped: run `make plugins` first");
        }
        there
    }

    #[test]
    fn finds_blocks_and_draws_svg() {
        let t = "a\n```desmos-graph\nleft=0\n---\ny=x\n```\n````desmos-graph\ny<x\n````\n```python\nx\n```\n";
        assert_eq!(blocks(t, "desmos-graph"), ["left=0\n---\ny=x", "y<x"]);
        let c = Rgba(1, 2, 3, 0.5);
        let ring = vec![(0.0, 0.0), (5.0, 0.0), (5.0, 5.0)];
        let prims = vec![
            Prim::Area { rings: vec![ring.clone()], fill: c },
            Prim::Path { pts: ring, color: c, width: 1.0, dash: Some((10.0, 6.0)) },
            Prim::Text { x: 0.0, y: 0.0, text: "a<b".into(), size: 11.0, color: c, align: Align::Left },
        ];
        let s = svg(&Figure { width: 10.0, height: 10.0, prims, ..Default::default() });
        assert!(s.starts_with("<svg") && s.contains("fill-rule=\"evenodd\"") && s.contains("stroke-dasharray") && s.contains("a&lt;b"), "{s}");
    }

    #[test]
    fn saving_replaces_the_edited_blocks_file() {
        if !built() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tephra-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let c = cache(&dir, "on", "").unwrap();
        assert_eq!(c.folder, "desmos-graphs");
        let v1 = "```desmos-graph\ny=x\n```\n";
        let v2 = "```desmos-graph\ny=2x\n```\n";
        let file = |t: &str| c.dir().join(&c.pictures(t).unwrap()[0].0);
        // the hash of {"equations":[{"equation":"y=x"}],"settings":{}}
        assert!(c.is_name(file(v1).file_name().unwrap().to_str().unwrap()));
        std::fs::write(dir.join("n.md"), v1).unwrap();
        c.on_saved(None, v1).unwrap();
        assert!(file(v1).is_file());
        std::fs::write(dir.join("n.md"), v2).unwrap();
        c.on_saved(Some(v1), v2).unwrap();
        assert!(!file(v1).exists(), "old revision removed");
        assert!(file(v2).is_file());
        // a graph another note still uses is kept
        std::fs::write(dir.join("other.md"), v2).unwrap();
        std::fs::write(dir.join("n.md"), v1).unwrap();
        c.on_saved(Some(v2), v1).unwrap();
        assert!(file(v2).is_file());
        // nothing is removed when the plugin can't say what is in use
        let broken = Cache { wasm: Arc::new(Wasm::new("plots", dir.join("missing.wasm"), Default::default())), ..c.clone() };
        assert!(broken.remove_orphans().is_err() && file(v2).is_file());
        assert!(cache(&dir, "off", "").is_none());
        assert!(cache(&dir, "auto", "").is_none(), "no obsidian-desmos settings");
        assert!(cache(&dir, "on", "../x").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Unedited graphs in the fixture vault hash to the files Obsidian already wrote.
    #[test]
    fn hashes_match_obsidians_cache() {
        let root = std::env::var("VAULT").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("dev/vault-fixture"));
        let Some(c) = cache(&root, "auto", "").filter(|_| built()) else {
            eprintln!("no fixture vault with an obsidian-desmos filesystem cache; skipped");
            return;
        };
        let used = c.referenced().unwrap();
        let found = used.iter().filter(|n| c.dir().join(n).is_file()).count();
        eprintln!("{found} of {} graphs have Obsidian's cache file", used.len());
        assert_eq!(found, used.len(), "every graph Obsidian has rendered has its file under the same name");
    }
}
