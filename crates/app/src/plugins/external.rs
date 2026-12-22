//! External plugins: WebAssembly modules loaded while the app runs. `tephra_plugin_api` defines
//! the interface; docs/external-plugins.md is the guide for plugin authors.
//!
//! They come from two folders, one subfolder each: the one shipped with the app (these are on by
//! default) and `plugins/` in the per-user config folder (off until turned on). A vault can't
//! bring plugins, so opening someone else's vault never runs their code.
//!
//! A module can't import anything, and runs with a limit on instructions and memory, so the worst
//! a plugin can do is draw nonsense in its own blocks.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use serde_json::{Map, Value};
use tephra_plugin_api::{self as wire, BlockRequest, Colors, Output, Request, API_VERSION};
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, TrapCode};

use super::api::*;
use super::draw::{canvas_of, rgba_of, to_typst, Prim, Rgba};

/// About a tenth of a second on the reference machine.
const FUEL: u64 = 100_000_000;
const MAX_MEMORY: usize = 64 << 20;
const MAX_MODULE: u64 = 16 << 20;
const MAX_OUTPUT: usize = 4 << 20;
/// Answers kept per plugin; a note rarely has more blocks of one kind.
const CACHED: usize = 64;
/// The editor's widest text column, in pixels (760 less its padding).
const READING_WIDTH: f32 = 696.0;

/// The folders with external plugins, and whether they came with the app.
fn folders() -> Vec<(PathBuf, bool)> {
    let exe = std::env::current_exe().and_then(std::fs::canonicalize).ok();
    let bin = exe.as_deref().and_then(Path::parent);
    // beside the program (Windows, development builds), or `<prefix>/share` (Linux packages)
    let shipped = bin.into_iter().flat_map(|b| [b.join("plugins"), b.join("../share/tephra/plugins")]).find(|d| d.is_dir());
    let user = crate::vaults::config_dir().map(|d| d.join("plugins"));
    shipped.map(|d| (d, true)).into_iter().chain(user.map(|d| (d, false))).collect()
}

/// The external plugins, by id within each folder. A plugin whose id is taken is left out, so an
/// installed one can't replace one that came with the app.
pub fn discover(builtin: &[Box<dyn Plugin>]) -> Vec<Box<dyn Plugin>> {
    let taken = builtin.iter().map(|p| p.manifest().id.to_string()).collect();
    discover_in(&folders(), taken).into_iter().map(|p| Box::new(p) as Box<dyn Plugin>).collect()
}

fn discover_in(folders: &[(PathBuf, bool)], mut taken: std::collections::HashSet<String>) -> Vec<External> {
    taken.insert(crate::commands::APP.into());
    let mut found = Vec::new();
    for (folder, shipped) in folders {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("plugin.json").is_file()).collect();
        dirs.sort();
        for dir in dirs {
            match read_manifest(&dir) {
                Ok(m) if !taken.insert(m.id.clone()) => log::warn!("plugin in {} left out: the id {} is taken", dir.display(), m.id),
                Ok(m) => found.push(External::new(m, dir.join("plugin.wasm"), *shipped)),
                Err(e) => log::warn!("plugin in {} left out: {e}", dir.display()),
            }
        }
    }
    found
}

fn read_manifest(dir: &Path) -> Result<wire::Manifest, String> {
    let text = std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| e.to_string())?;
    // the version first: a later interface may have a manifest this one can't read
    let json: Value = serde_json::from_str(&text).map_err(|e| format!("plugin.json: {e}"))?;
    match json["api"].as_u64() {
        Some(v) if v == API_VERSION as u64 => {}
        Some(v) => return Err(format!("it needs plugin interface {v}, this version has {API_VERSION}")),
        None => return Err("plugin.json has no \"api\" version".into()),
    }
    let m: wire::Manifest = serde_json::from_value(json).map_err(|e| format!("plugin.json: {e}"))?;
    // the id names files and commands
    if m.id.is_empty() || m.id.len() > 64 || !m.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Err("its id may only have lowercase letters, digits and hyphens".into());
    }
    if dir.file_name().and_then(|n| n.to_str()) != Some(m.id.as_str()) {
        return Err(format!("its folder must be named {}", m.id));
    }
    Ok(m)
}

/// Plugins are found once per run, so their names are never freed.
fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

pub struct External {
    manifest: PluginManifest,
    wasm: PathBuf,
}

impl External {
    fn new(m: wire::Manifest, wasm: PathBuf, shipped: bool) -> Self {
        let settings = m
            .settings
            .into_iter()
            .map(|s| {
                let (kind, default) = match s.kind {
                    wire::SettingKind::Toggle { default } => (SettingKind::Toggle, default.into()),
                    wire::SettingKind::Text { default } => (SettingKind::Text, default.into()),
                    wire::SettingKind::Number { default } => (SettingKind::Number, default.into()),
                    wire::SettingKind::Choice { default, options } => (SettingKind::Choice(options.into_iter().map(|o| (leak(o.value), leak(o.label))).collect()), default.into()),
                };
                SettingSpec { key: leak(s.key), label: leak(s.label), description: leak(s.description), kind, default }
            })
            .collect();
        let languages: Vec<&'static str> = m.code_languages.into_iter().map(leak).collect();
        let manifest = PluginManifest {
            id: leak(m.id),
            name: leak(m.name),
            version: leak(m.version),
            description: leak(m.description),
            group: if shipped { PluginGroup::Study } else { PluginGroup::Installed },
            enabled_by_default: shipped,
            settings,
            code_languages: languages.leak(),
        };
        Self { manifest, wasm }
    }
}

impl Plugin for External {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, settings: &Map<String, Value>, reg: &mut Registrar) {
        let blocks = Rc::new(Blocks { id: self.manifest.id, wasm: self.wasm.clone(), module: OnceCell::new(), settings: settings.clone(), cache: RefCell::default() });
        for language in self.manifest.code_languages {
            reg.code_block_renderer(language, Block { language, blocks: blocks.clone() });
        }
    }
}

type Answer = Rc<Result<Figure, (String, bool)>>;

struct Figure {
    width: f32,
    height: f32,
    prims: Rc<Vec<Prim>>,
}

/// What a plugin's code blocks share.
struct Blocks {
    id: PluginId,
    wasm: PathBuf,
    /// Compiled for the first block that is drawn.
    module: OnceCell<Result<Module, String>>,
    settings: Map<String, Value>,
    /// Answers by request: blocks are drawn far more often than they change.
    cache: RefCell<HashMap<String, Answer>>,
}

impl Blocks {
    fn answer(&self, language: &str, code: &str, width: f32, colors: Colors) -> Answer {
        let request = Request::RenderBlock(BlockRequest { language: language.into(), code: code.into(), width, colors, settings: self.settings.clone() });
        let request = serde_json::to_string(&request).expect("a request is always valid JSON");
        if let Some(a) = self.cache.borrow().get(&request) {
            return a.clone();
        }
        let module = self.module.get_or_init(|| compile(&self.wasm));
        let answer = module.as_ref().map_err(String::clone).and_then(|m| call(m, request.as_bytes())).and_then(|o| check(o, width));
        let answer = Rc::new(answer.unwrap_or_else(|e| {
            log::warn!("plugin {}: {e}", self.id);
            Err((format!("The plugin \"{}\" could not draw this block: {e}.", self.id), true))
        }));
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= CACHED {
            cache.clear();
        }
        cache.insert(request, answer.clone());
        answer
    }
}

fn compile(wasm: &Path) -> Result<Module, String> {
    let size = std::fs::metadata(wasm).map_err(|e| format!("plugin.wasm: {e}"))?.len();
    if size > MAX_MODULE {
        return Err("plugin.wasm is too large".into());
    }
    let bytes = std::fs::read(wasm).map_err(|e| format!("plugin.wasm: {e}"))?;
    module(&bytes)
}

fn module(bytes: &[u8]) -> Result<Module, String> {
    let mut config = Config::default();
    config.consume_fuel(true);
    Module::new(&Engine::new(&config), bytes).map_err(|e| format!("plugin.wasm is not valid: {e}"))
}

/// Runs one request in a new instance.
fn call(module: &Module, request: &[u8]) -> Result<Output, String> {
    let failed = |e: wasmi::Error| match e.as_trap_code() {
        Some(TrapCode::OutOfFuel) => "it took too long".to_string(),
        Some(_) => "it stopped with an error".to_string(),
        None => e.to_string(),
    };
    let limits = StoreLimitsBuilder::new().memory_size(MAX_MEMORY).trap_on_grow_failure(true).build();
    let mut store: Store<StoreLimits> = Store::new(module.engine(), limits);
    store.limiter(|l| l);
    store.set_fuel(FUEL).map_err(failed)?;
    let instance = Linker::new(module.engine()).instantiate_and_start(&mut store, module).map_err(failed)?;
    let memory = instance.get_memory(&store, "memory").ok_or("it exports no memory")?;
    let alloc = instance.get_typed_func::<u32, u32>(&store, "tephra_alloc").map_err(failed)?;
    let run = instance.get_typed_func::<(u32, u32), u64>(&store, "tephra_call").map_err(failed)?;
    let len = request.len() as u32;
    let at = alloc.call(&mut store, len).map_err(failed)?;
    memory.write(&mut store, at as usize, request).map_err(|_| "it gave a wrong address")?;
    let out = run.call(&mut store, (at, len)).map_err(failed)?;
    let (at, len) = ((out >> 32) as usize, out as u32 as usize);
    if len > MAX_OUTPUT {
        return Err("its answer is too large".into());
    }
    let bytes = memory.data(&store).get(at..at + len).ok_or("it gave a wrong address")?;
    serde_json::from_slice(bytes).map_err(|_| "its answer can't be read".into())
}

/// Makes an answer safe to draw: no larger than the room there is, and text on one line.
fn check(output: Output, room: f32) -> Result<Result<Figure, (String, bool)>, String> {
    let line = |s: String| s.replace(['\n', '\r'], " ");
    match output {
        Output::Message { text, error } => Ok(Err((line(text), error))),
        Output::Figure { width, height, mut prims } => {
            // `contains` is false for NaN and infinity
            if !(1.0..=room + 0.5).contains(&width) || !(1.0..=4.0 * READING_WIDTH).contains(&height) {
                return Err("its figure doesn't fit".into());
            }
            for p in &mut prims {
                if let Prim::Text { text, .. } = p {
                    *text = line(std::mem::take(text));
                }
            }
            Ok(Ok(Figure { width, height, prims: Rc::new(prims) }))
        }
    }
}

struct Block {
    language: &'static str,
    blocks: Rc<Blocks>,
}

impl CodeBlockRenderer for Block {
    fn render(&self, code: &str, _md: &MarkdownRenderer, _window: &mut Window, cx: &mut App) -> AnyElement {
        let width = crate::atoms::CONTENT_WIDTH.with(|c| c.get()).clamp(200.0, crate::atoms::MAX_IMAGE_WIDTH);
        let theme = cx.theme();
        let colors = Colors { text: rgba_of(theme.muted_foreground), line: rgba_of(theme.border) };
        match &*self.blocks.answer(self.language, code, width, colors) {
            Ok(f) => div().w_full().flex().justify_center().py_2().child(canvas_of(f.prims.clone(), theme.font_family.clone()).w(px(f.width)).h(px(f.height))).into_any_element(),
            Err((text, error)) => div().text_sm().text_color(if *error { theme.danger } else { theme.muted_foreground }).child(text.clone()).into_any_element(),
        }
    }

    fn export_typst(&self, code: &str, _md: &dyn Fn(&str) -> String) -> Option<String> {
        // drawn as the editor draws it in a full-width pane, 1 pt per pixel, then scaled to the
        // PDF's column at its text size (`u_`: a reading-view pixel)
        let colors = Colors { text: Rgba(0x5c, 0x5c, 0x5c, 1.0), line: Rgba(0xe0, 0xe0, 0xe0, 1.0) };
        let answer = self.blocks.answer(self.language, code, READING_WIDTH, colors);
        let f = answer.as_ref().as_ref().ok()?;
        Some(format!(
            "#block(width: 100%, inset: (y: 8 * u_), align(center, layout(size => scale(calc.min(size.width, {READING_WIDTH} * u_) * {:.3} / {:.1}pt * 100%, origin: top + left, reflow: true, {}))))",
            f.width / READING_WIDTH,
            f.width,
            to_typst(&f.prims, f.width, f.height)
        ))
    }
}

#[cfg(test)]
mod tests {
    // no `gpui_kit::*` glob here: its `test` macro would shadow the built-in one
    use super::{call, check, discover_in, module, Blocks, Block, CodeBlockRenderer as _, Plugin as _};
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use tephra_plugin_api::Output;

    /// A module whose `tephra_call` has this body; `data` is at address 0.
    fn wat(body: &str, data: &str, extra: &str) -> Vec<u8> {
        let data = data.replace('"', "\\22");
        wat::parse_str(format!(
            r#"(module {extra} (memory (export "memory") 1) (data (i32.const 0) "{data}")
              (func (export "tephra_alloc") (param i32) (result i32) i32.const 4096)
              (func (export "tephra_call") (param i32 i32) (result i64) {body}))"#
        ))
        .unwrap()
    }

    fn run(body: &str, data: &str) -> Result<Output, String> {
        call(&module(&wat(body, data, "")).unwrap(), b"{}")
    }

    #[test]
    fn a_plugin_answers_and_a_bad_one_is_stopped() {
        let hello = r#"{"message":{"text":"hi","error":false}}"#;
        assert_eq!(run(&format!("i64.const {}", hello.len()), hello), Ok(Output::Message { text: "hi".into(), error: false }));
        let err = |body: &str| run(body, "").unwrap_err();
        assert_eq!(err("(loop $l (br $l)) i64.const 0"), "it took too long");
        assert_eq!(err("unreachable"), "it stopped with an error");
        assert_eq!(err("i64.const 3"), "its answer can't be read");
        assert_eq!(err("i64.const 0xffff000000000010"), "it gave a wrong address");
        assert_eq!(err("i64.const 0xffffffff"), "its answer is too large");
        // 2,000 more pages are 125 MiB
        assert!(run("(drop (memory.grow (i32.const 2000))) i64.const 0", "").unwrap_err().len() > 0);
        assert!(call(&module(&wat("i64.const 0", "", r#"(import "env" "open" (func))"#)).unwrap(), b"").is_err(), "nothing can be imported");
        assert!(module(b"not wasm").is_err());
    }

    #[test]
    fn figures_that_do_not_fit_are_refused() {
        let figure = |width, height| check(Output::Figure { width, height, prims: vec![] }, 600.0);
        assert!(figure(600.0, 300.0).is_ok());
        for (w, h) in [(700.0, 300.0), (0.0, 10.0), (f32::NAN, 10.0), (10.0, f32::INFINITY)] {
            assert!(figure(w, h).is_err(), "{w} x {h}");
        }
    }

    #[test]
    fn plugins_are_found_by_folder() {
        let dir = std::env::temp_dir().join(format!("tephra-external-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let add = |folder: &str, name: &str, manifest: serde_json::Value| {
            let d = dir.join(folder).join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("plugin.json"), manifest.to_string()).unwrap();
        };
        let manifest = |id: &str, api: u32| json!({"api": api, "id": id, "name": id, "version": "1"});
        add("app", "one", manifest("one", 1));
        add("user", "one", manifest("one", 1)); // can't replace the shipped one
        add("user", "built-in", manifest("built-in", 1));
        add("user", "future", manifest("future", 2));
        add("user", "folder", manifest("other-name", 1));
        add("user", "Bad", manifest("Bad", 1));
        let mut two = manifest("two", 1);
        two["settings"] = json!([
            {"key": "a", "label": "A", "type": "toggle", "default": true},
            {"key": "b", "label": "B", "type": "choice", "default": "x", "options": [{"value": "x", "label": "X"}]}
        ]);
        add("user", "two", two);
        let found = discover_in(&[(dir.join("app"), true), (dir.join("user"), false), (dir.join("none"), false)], ["built-in".to_string()].into());
        let got: Vec<_> = found.iter().map(|p| (p.manifest().id, p.manifest().enabled_by_default)).collect();
        assert_eq!(got, [("one", true), ("two", false)], "installed plugins start off");
        assert_eq!(found[1].manifest().settings[1].default, "x");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The plugins built by `make plugins`; skipped when they aren't there.
    #[test]
    fn shipped_plugins_run() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release/plugins");
        if !folder.is_dir() {
            eprintln!("skipped: no {}", folder.display());
            return;
        }
        let found = discover_in(&[(folder.clone(), true)], Default::default());
        assert_eq!(found.iter().map(|p| p.manifest().id).collect::<Vec<_>>(), ["charts"]);
        let block = |wasm: PathBuf| Block { language: "chart", blocks: Rc::new(Blocks { id: "charts", wasm, module: Default::default(), settings: Default::default(), cache: Default::default() }) };
        let charts = block(folder.join("charts/plugin.wasm"));
        let typst = |b: &Block, code: &str| b.export_typst(code, &|_| String::new());
        let code = "type: bar\nlabels: [a, b]\nwidth: 50%\nseries:\n  - title: S\n    data: [1, 4]\n";
        let t = typst(&charts, code).expect("a chart");
        assert!(t.contains("* 0.500 / 348.0pt") && t.contains("rect(") && t.contains("\"a\""), "{t}");
        assert_eq!(typst(&charts, "type: pie"), None, "a message is not exported");
        assert_eq!(typst(&block(folder.join("missing.wasm")), code), None);
        // a long line chart stays well inside the limit
        let data: Vec<String> = (0..5000).map(|i| (i % 97).to_string()).collect();
        let t0 = std::time::Instant::now();
        assert!(typst(&charts, &format!("type: line\nseries:\n  - data: [{}]\n", data.join(","))).is_some());
        println!("5,000 points: {:?}", t0.elapsed());
        let t0 = std::time::Instant::now();
        typst(&charts, "type: bar\nseries:\n  - data: [1, 2, 3]\n");
        println!("small chart: {:?}", t0.elapsed());
    }
}
