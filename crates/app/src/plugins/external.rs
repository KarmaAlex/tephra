//! External plugins: WebAssembly modules loaded while the app runs. `tephra_plugin_api` defines
//! the interface; docs/external-plugins.md is the guide for plugin authors.
//!
//! They come from two folders, one subfolder each: the one shipped with the app (these are on by
//! default) and `plugins/` in the per-user config folder (off until turned on). A vault can't
//! bring plugins, so opening someone else's vault never runs their code.
//!
//! A module can't import anything, and runs with a limit on instructions or time and on memory, so
//! the worst a plugin can do is draw nonsense in its own blocks or, if it takes part in typing
//! (`external_typing`), make edits that can be undone.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use serde_json::{Map, Value};
use tephra_plugin_api::{self as wire, BlockRequest, Colors, Figure, Output, Request, API_VERSION};
use wasmi::{Config, Engine, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TrapCode, TypedFunc, TypedResumableCall};

use super::api::*;
use super::draw::{canvas_of, rgba_of, to_typst, Prim, Rgba};
use super::{external_notes, external_typing, picture_cache};

/// About half a second on the reference machine.
const FUEL: u64 = 1_000_000_000;
const MAX_MEMORY: usize = 64 << 20;
const MAX_DEPTH: usize = 10_000;
const MAX_MODULE: u64 = 24 << 20;
const MAX_OUTPUT: usize = 4 << 20;
/// How long a frame waits for a block; a slower one finishes on a thread and is drawn later.
const BUDGET: Duration = Duration::from_millis(8);
/// Answers kept per plugin; a note rarely has more blocks of one kind.
const CACHED: usize = 64;
/// Mistakes listed below a figure.
const MAX_ERRORS: usize = 20;
/// The editor's widest text column, in pixels (760 less its padding).
const READING_WIDTH: f32 = 696.0;

/// The folders with external plugins, and whether they came with the app.
fn folders() -> Vec<(PathBuf, bool)> {
    let shipped = crate::vaults::shipped_dir("plugins");
    let user = crate::vaults::config_dir().map(|d| d.join("plugins"));
    shipped.map(|d| (d, true)).into_iter().chain(user.map(|d| (d, false))).collect()
}

/// The external plugins, by id within each folder. A plugin whose id is taken is left out, so an
/// installed one can't replace one that came with the app.
pub fn discover(vault: &Path, builtin: &[Box<dyn Plugin>]) -> Vec<Box<dyn Plugin>> {
    let taken = builtin.iter().map(|p| p.manifest().id.to_string()).collect();
    discover_in(vault, &folders(), taken).into_iter().map(|p| Box::new(p) as Box<dyn Plugin>).collect()
}

pub(super) fn discover_in(vault: &Path, folders: &[(PathBuf, bool)], mut taken: std::collections::HashSet<String>) -> Vec<External> {
    taken.insert(crate::commands::APP.into());
    let mut found = Vec::new();
    for (folder, shipped) in folders {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("plugin.json").is_file()).collect();
        dirs.sort();
        for dir in dirs {
            match read_manifest(&dir) {
                Ok(m) if !taken.insert(m.id.clone()) => log::warn!("plugin in {} left out: the id {} is taken", dir.display(), m.id),
                Ok(m) => found.push(External::new(m, dir.join("plugin.wasm"), *shipped, vault)),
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
        Some(v) => return Err(format!("plugin interface {v} is required, but this version of Tephra supports {API_VERSION}")),
        None => return Err("plugin.json has no \"api\" version".into()),
    }
    let m: wire::Manifest = serde_json::from_value(json).map_err(|e| format!("plugin.json: {e}"))?;
    // the id names files and commands
    if m.id.is_empty() || m.id.len() > 64 || !m.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Err("the id can contain only lowercase letters, digits and hyphens".into());
    }
    if dir.file_name().and_then(|n| n.to_str()) != Some(m.id.as_str()) {
        return Err(format!("the plugin folder must be named {}", m.id));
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
    cache: Option<wire::ObsidianCache>,
    callouts: bool,
    contents_panel: bool,
    environments: bool,
    typing: bool,
    /// Keys of the settings that name a file in the vault.
    files: Vec<&'static str>,
    vault: PathBuf,
    module: Compiled,
}

impl External {
    fn new(m: wire::Manifest, wasm: PathBuf, shipped: bool, vault: &Path) -> Self {
        // it writes to the vault, which an installed plugin has no say in
        let cache = m.obsidian_cache.filter(|_| shipped);
        let theirs = m.obsidian_settings.as_deref().map(|id| obsidian_settings(vault, id)).unwrap_or_default();
        let mut files = Vec::new();
        let mut settings: Vec<SettingSpec> = m
            .settings
            .into_iter()
            .map(|s| {
                let is_file = matches!(s.kind, wire::SettingKind::File { .. });
                let (kind, default) = match s.kind {
                    wire::SettingKind::Toggle { default } => (SettingKind::Toggle, default.into()),
                    wire::SettingKind::Text { default } | wire::SettingKind::File { default } => (SettingKind::Text, default.into()),
                    wire::SettingKind::Number { default } => (SettingKind::Number, default.into()),
                    wire::SettingKind::Choice { default, options } => (SettingKind::Choice(options.into_iter().map(|o| (leak(o.value), leak(o.label))).collect()), default.into()),
                };
                let counts = s.obsidian_switch.is_none_or(|k| theirs.get(&k) == Some(&Value::Bool(true)));
                let default = theirs.get(&s.key).filter(|v| counts && fits(&kind, v)).cloned().unwrap_or(default);
                let kind = if s.hidden { SettingKind::Hidden } else { kind };
                let key = leak(s.key);
                if is_file {
                    files.push(key);
                }
                SettingSpec { key, label: leak(s.label), description: leak(s.description), kind, default }
            })
            .collect();
        if cache.is_some() {
            settings.extend(picture_cache::settings());
        }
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
        Self { manifest, wasm, cache, callouts: m.callouts, contents_panel: m.contents_panel, environments: m.environments, typing: m.typing, files, vault: vault.to_path_buf(), module: Arc::default() }
    }
}

/// The settings of a community plugin for Obsidian in this vault (read only).
fn obsidian_settings(vault: &Path, id: &str) -> Map<String, Value> {
    if id.contains(['/', '\\', '.']) {
        return Map::new();
    }
    match super::read_json(&vault.join(".obsidian/plugins").join(id).join("data.json")) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// Whether a value from elsewhere can be this setting's.
fn fits(kind: &SettingKind, v: &Value) -> bool {
    match kind {
        SettingKind::Toggle => v.is_boolean(),
        SettingKind::Number => v.is_number(),
        SettingKind::Choice(options) => options.iter().any(|(o, _)| v == o),
        _ => v.is_string(),
    }
}

#[cfg(test)]
impl External {
    /// The plugin's part in typing, with these settings.
    pub(super) fn typing(&self, settings: &Map<String, Value>) -> Arc<external_typing::Typing> {
        external_typing::Typing::new(Arc::new(Wasm::new(self.manifest.id, self.wasm.clone(), settings.clone())), &self.vault, &self.files, Refresher::default())
    }
}

impl Plugin for External {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, settings: &Map<String, Value>, reg: &mut Registrar) {
        let wasm = Arc::new(Wasm { module: self.module.clone(), ..Wasm::new(self.manifest.id, self.wasm.clone(), settings.clone()) });
        if let Some(c) = &self.cache {
            picture_cache::register(reg, &self.vault, c, &wasm, self.manifest.code_languages, settings);
        }
        if self.callouts {
            external_notes::register(reg, &wasm, self.contents_panel, self.environments);
        }
        if self.typing {
            external_typing::register(reg, &wasm, &self.vault, &self.files);
        }
        let blocks = Rc::new(Blocks::new(wasm));
        for language in self.manifest.code_languages {
            reg.code_block_renderer(language, Block { language, blocks: blocks.clone() });
        }
    }
}

/// Compiled for the first request, and kept while settings change.
type Compiled = Arc<OnceLock<Result<Module, String>>>;

/// A plugin's module and the settings it runs with.
pub struct Wasm {
    id: PluginId,
    path: PathBuf,
    module: Compiled,
    settings: Map<String, Value>,
}

impl Wasm {
    pub fn new(id: PluginId, path: PathBuf, settings: Map<String, Value>) -> Self {
        Self { id, path, module: Arc::default(), settings }
    }

    pub fn id(&self) -> PluginId {
        self.id
    }

    pub fn settings(&self) -> &Map<String, Value> {
        &self.settings
    }

    pub fn request(&self, request: &Request) -> Result<Output, String> {
        self.start()?.request(request, Limit::Fuel(FUEL))
    }

    /// An instance that answers any number of requests, and remembers what it likes between them.
    pub fn start(&self) -> Result<Instance, String> {
        Instance::new(self.module.get_or_init(|| compile(&self.path)).as_ref().map_err(String::clone)?)
    }

    fn block(&self, language: &str, code: &str, width: f32, colors: Colors) -> BlockRequest {
        BlockRequest { language: language.into(), code: code.into(), width, colors, settings: self.settings.clone() }
    }

    pub fn render_block(&self, language: &str, code: &str, width: f32, colors: Colors) -> Result<Output, String> {
        self.request(&Request::RenderBlock(self.block(language, code, width, colors)))
    }

    pub fn cache_key(&self, language: &str, code: &str) -> Result<Option<String>, String> {
        let unused = Rgba(0, 0, 0, 1.0);
        let colors = Colors { text: unused, muted: unused, line: unused, background: unused };
        match self.request(&Request::CacheKey(self.block(language, code, 0.0, colors)))? {
            Output::Key(k) => Ok(k),
            _ => Err("unexpected type of output".into()),
        }
    }
}

type Answer = Arc<Result<Drawing, (String, bool)>>;

#[derive(Debug)]
enum Drawing {
    Figure(Figure, Arc<Vec<Prim>>),
    Contents { title: String, depth: u8 },
}

/// What a plugin's code blocks share.
struct Blocks {
    wasm: Arc<Wasm>,
    answers: Arc<Mutex<Answers>>,
}

/// Blocks are drawn far more often than they change.
#[derive(Default)]
struct Answers {
    /// By block, width and colours.
    exact: HashMap<u64, Answer>,
    /// The last one of each block, shown while it is drawn for another width.
    last: HashMap<u64, Answer>,
    /// Blocks being drawn on a thread.
    running: HashSet<u64>,
}

impl Answers {
    fn keep(&mut self, block: u64, exact: u64, answer: &Answer) {
        if self.exact.len() >= CACHED {
            self.exact.clear();
            self.last.clear();
        }
        self.exact.insert(exact, answer.clone());
        self.last.insert(block, answer.clone());
    }
}

/// The keys of a request in [`Answers`]: the block's, and the block's with its width and colours.
fn keys(language: &str, code: &str, width: f32, colors: Colors) -> (u64, u64) {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (language, code).hash(&mut h);
    let block = h.finish();
    width.to_bits().hash(&mut h);
    for c in [colors.text, colors.muted, colors.line, colors.background] {
        (c.0, c.1, c.2, c.3.to_bits()).hash(&mut h);
    }
    (block, h.finish())
}

fn draw(wasm: &Wasm, language: &str, code: &str, width: f32, colors: Colors) -> Answer {
    let answer = wasm.render_block(language, code, width, colors).and_then(|o| check(o, width));
    Arc::new(answer.unwrap_or_else(|e| {
        log::warn!("plugin {}: {e}", wasm.id);
        Err((format!("The plugin \"{}\" could not draw this block: {e}.", wasm.id), true))
    }))
}

impl Blocks {
    fn new(wasm: Arc<Wasm>) -> Self {
        Self { wasm, answers: Arc::default() }
    }

    /// The answer, however long it takes.
    fn answer(&self, language: &str, code: &str, width: f32, colors: Colors) -> Answer {
        let (block, exact) = keys(language, code, width, colors);
        if let Some(a) = self.answers.lock().unwrap().exact.get(&exact) {
            return a.clone();
        }
        let answer = draw(&self.wasm, language, code, width, colors);
        self.answers.lock().unwrap().keep(block, exact, &answer);
        answer
    }

    /// The answer if it is there within `budget`. Err: it is being drawn; ask again on a later
    /// frame, and show the block's last answer, if it has one, until then.
    fn answer_within(&self, language: &str, code: &str, width: f32, colors: Colors, budget: Duration) -> Result<Answer, Option<Answer>> {
        let (block, exact) = keys(language, code, width, colors);
        {
            let mut a = self.answers.lock().unwrap();
            if let Some(a) = a.exact.get(&exact) {
                return Ok(a.clone());
            }
            if !a.running.insert(block) {
                return Err(a.last.get(&block).cloned());
            }
        }
        let (done, wait) = mpsc::channel();
        let (wasm, answers, language, code) = (self.wasm.clone(), self.answers.clone(), language.to_string(), code.to_string());
        std::thread::spawn(move || {
            let answer = draw(&wasm, &language, &code, width, colors);
            let mut a = answers.lock().unwrap();
            a.keep(block, exact, &answer);
            a.running.remove(&block);
            drop(a);
            let _ = done.send(answer);
        });
        wait.recv_timeout(budget).map_err(|_| self.answers.lock().unwrap().last.get(&block).cloned())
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
    // on the heap, and enough for an interpreter to find a runaway recursion before it is stopped
    config.set_max_recursion_depth(MAX_DEPTH);
    Module::new(&Engine::new(&config), bytes).map_err(|e| format!("plugin.wasm is not valid: {e}"))
}

/// How much an instance may do for one request.
#[derive(Clone, Copy, Debug)]
pub enum Limit {
    /// In units of `wasmi`, about one for an instruction. The same on every machine.
    Fuel(u64),
    /// For plugins that bring an interpreter. `wasmi` counts a loop's whole body each time around,
    /// which for a loop with a branch for every instruction of another language is thousands of
    /// times what runs.
    Time(Duration),
}

/// How much a request with a time limit may do before the clock is looked at: at most some
/// milliseconds.
const FUEL_SLICE: u64 = 10_000_000;
const TOO_LONG: &str = "timed out";

/// A running plugin. After an error it is in an unknown state, and must not be asked again.
pub struct Instance {
    store: Store<StoreLimits>,
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    run: TypedFunc<(u32, u32), u64>,
}

fn failed(e: wasmi::Error) -> String {
    match e.as_trap_code() {
        Some(TrapCode::OutOfFuel) => TOO_LONG.to_string(),
        Some(_) => "stopped with an error".to_string(),
        None => e.to_string(),
    }
}

impl Instance {
    fn new(module: &Module) -> Result<Self, String> {
        let limits = StoreLimitsBuilder::new().memory_size(MAX_MEMORY).trap_on_grow_failure(true).build();
        let mut store: Store<StoreLimits> = Store::new(module.engine(), limits);
        store.limiter(|l| l);
        store.set_fuel(FUEL).map_err(failed)?;
        let instance = Linker::new(module.engine()).instantiate_and_start(&mut store, module).map_err(failed)?;
        let memory = instance.get_memory(&store, "memory").ok_or("no exported memory")?;
        let alloc = instance.get_typed_func(&store, "tephra_alloc").map_err(failed)?;
        let run = instance.get_typed_func(&store, "tephra_call").map_err(failed)?;
        Ok(Self { store, memory, alloc, run })
    }

    pub fn request(&mut self, request: &Request, limit: Limit) -> Result<Output, String> {
        self.call(&serde_json::to_vec(request).expect("a request is always valid JSON"), limit)
    }

    fn call(&mut self, request: &[u8], limit: Limit) -> Result<Output, String> {
        let start = Instant::now();
        let store = &mut self.store;
        store.set_fuel(match limit {
            Limit::Fuel(fuel) => fuel,
            Limit::Time(_) => FUEL_SLICE,
        })
        .map_err(failed)?;
        let len = u32::try_from(request.len()).map_err(|_| "the request is too large")?;
        let at = self.alloc.call(&mut *store, len).map_err(failed)?;
        self.memory.write(&mut *store, at as usize, request).map_err(|_| "invalid memory address")?;
        let mut call = self.run.call_resumable(&mut *store, (at, len)).map_err(failed)?;
        let out = loop {
            call = match (call, limit) {
                (TypedResumableCall::Finished(out), _) => break out,
                (TypedResumableCall::OutOfFuel(c), Limit::Time(t)) if start.elapsed() < t => {
                    store.set_fuel(FUEL_SLICE.max(c.required_fuel())).map_err(failed)?;
                    c.resume(&mut *store).map_err(failed)?
                }
                (TypedResumableCall::OutOfFuel(_), _) => return Err(TOO_LONG.into()),
                (TypedResumableCall::HostTrap(_), _) => return Err("unsupported call to the app".into()),
            };
        };
        let (at, len) = ((out >> 32) as usize, out as u32 as usize);
        if len > MAX_OUTPUT {
            return Err("output too large".into());
        }
        let bytes = self.memory.data(&*store).get(at..at + len).ok_or("invalid memory address")?;
        serde_json::from_slice(bytes).map_err(|_| "unreadable output".into())
    }
}

/// Makes an answer safe to draw: no larger than the room there is, and text on one line.
fn check(output: Output, room: f32) -> Result<Result<Drawing, (String, bool)>, String> {
    let line = |s: String| s.replace(['\n', '\r'], " ");
    match output {
        Output::Message { text, error } => Ok(Err((line(text), error))),
        Output::Figure(mut f) => {
            // `contains` is false for NaN and infinity
            if !(1.0..=room + 0.5).contains(&f.width) || !(1.0..=4.0 * READING_WIDTH).contains(&f.height) {
                return Err("invalid figure size".into());
            }
            for p in &mut f.prims {
                if let Prim::Text { text, .. } = p {
                    *text = line(std::mem::take(text));
                }
            }
            f.errors = f.errors.into_iter().take(MAX_ERRORS).map(line).collect();
            let prims = Arc::new(std::mem::take(&mut f.prims));
            Ok(Ok(Drawing::Figure(f, prims)))
        }
        Output::Contents { title, depth } => Ok(Ok(Drawing::Contents { title: line(title), depth: depth.clamp(2, 6) })),
        _ => Err("unexpected type of output".into()),
    }
}

struct Block {
    language: &'static str,
    blocks: Rc<Blocks>,
}

impl CodeBlockRenderer for Block {
    fn render(&self, code: &str, md: &MarkdownRenderer, window: &mut Window, cx: &mut App) -> AnyElement {
        let width = crate::atoms::CONTENT_WIDTH.with(|c| c.get()).clamp(200.0, crate::atoms::MAX_IMAGE_WIDTH);
        let theme = cx.theme();
        let colors = Colors { text: rgba_of(theme.foreground), muted: rgba_of(theme.muted_foreground), line: rgba_of(theme.border), background: rgba_of(theme.background) };
        let answer = self.blocks.answer_within(self.language, code, width, colors, BUDGET).or_else(|last| {
            window.request_animation_frame();
            last.ok_or(())
        });
        let Ok(answer) = answer else {
            // about the height of a figure, so that the text below moves little when it is drawn
            return div().w_full().h(px(width / 2.0)).flex().items_center().justify_center().text_sm().text_color(theme.muted_foreground).child("Drawing…").into_any_element();
        };
        match &*answer {
            Ok(Drawing::Contents { title, depth }) => external_notes::render_contents(title, *depth, md, cx),
            Ok(Drawing::Figure(f, prims)) => {
                let canvas = canvas_of(prims.clone(), theme.font_family.clone()).w(px(f.width)).h(px(f.height));
                let figure = if f.frame { div().border_1().border_color(theme.border).rounded_sm().overflow_hidden().child(canvas).into_any_element() } else { canvas.into_any_element() };
                let errors = f.errors.iter().map(|e| div().text_sm().text_color(theme.danger).child(e.clone()));
                div().w_full().flex().flex_col().items_center().py_2().child(figure).children(errors).into_any_element()
            }
            Err((text, error)) => div().text_sm().text_color(if *error { theme.danger } else { theme.muted_foreground }).child(text.clone()).into_any_element(),
        }
    }

    fn export_typst(&self, code: &str, _md: &dyn Fn(&str) -> String) -> Option<String> {
        // drawn as the editor draws it in a full-width pane, 1 pt per pixel, then scaled to the
        // PDF's column at its text size (`u_`: a reading-view pixel), or to a page when it is taller
        let colors = Colors { text: Rgba(0x22, 0x22, 0x22, 1.0), muted: Rgba(0x5c, 0x5c, 0x5c, 1.0), line: Rgba(0xe0, 0xe0, 0xe0, 1.0), background: Rgba(255, 255, 255, 1.0) };
        let answer = self.blocks.answer(self.language, code, READING_WIDTH, colors);
        let (f, prims) = match answer.as_ref().as_ref().ok()? {
            Drawing::Contents { title, depth } => return Some(external_notes::contents_to_typst(title, *depth)),
            Drawing::Figure(f, prims) => (f, prims),
        };
        let drawing = to_typst(prims, f.width, f.height);
        let drawing = if f.frame { format!("box(stroke: 0.5pt + luma(200), {drawing})") } else { drawing };
        Some(format!(
            "#block(width: 100%, inset: (y: 8 * u_), align(center, layout(size => scale(calc.min(calc.min(size.width, {READING_WIDTH} * u_) * {:.3} / {:.1}pt, size.height / {:.1}pt) * 100%, origin: top + left, reflow: true, {drawing}))))",
            f.width / READING_WIDTH,
            f.width,
            f.height
        ))
    }
}

#[cfg(test)]
mod tests {
    // no `gpui_kit::*` glob here: its `test` macro would shadow the built-in one
    use super::{check, discover_in, module, Block, Blocks, Instance, Limit, FUEL, CodeBlockRenderer as _, Colors, Duration, Plugin as _, Wasm};
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use tephra_plugin_api::{Figure, Output};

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

    fn run_module(bytes: &[u8]) -> Result<Output, String> {
        Instance::new(&module(bytes).unwrap())?.call(b"{}", Limit::Fuel(FUEL))
    }

    fn run(body: &str, data: &str) -> Result<Output, String> {
        run_module(&wat(body, data, ""))
    }

    #[test]
    fn a_plugin_answers_and_a_bad_one_is_stopped() {
        let hello = r#"{"message":{"text":"hi","error":false}}"#;
        assert_eq!(run(&format!("i64.const {}", hello.len()), hello), Ok(Output::Message { text: "hi".into(), error: false }));
        let err = |body: &str| run(body, "").unwrap_err();
        assert_eq!(err("(loop $l (br $l)) i64.const 0"), "timed out");
        assert_eq!(err("unreachable"), "stopped with an error");
        assert_eq!(err("i64.const 3"), "unreadable output");
        assert_eq!(err("i64.const 0xffff000000000010"), "invalid memory address");
        assert_eq!(err("i64.const 0xffffffff"), "output too large");
        // a page is 64 KiB: 15 MiB more fit, 125 MiB don't
        let grow = |pages: usize| run(&format!("(drop (memory.grow (i32.const {pages}))) i64.const {}", hello.len()), hello);
        assert!(grow(250).is_ok());
        assert_eq!(grow(2000).unwrap_err(), "stopped with an error");
        assert!(run_module(&wat("i64.const 0", "", r#"(import "env" "open" (func))"#)).is_err(), "nothing can be imported");
        assert!(module(b"not wasm").is_err());
    }

    #[test]
    fn figures_that_do_not_fit_are_refused() {
        let figure = |width, height| check(Output::Figure(Figure { width, height, ..Default::default() }), 600.0);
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
        let found = discover_in(Path::new(""), &[(dir.join("app"), true), (dir.join("user"), false), (dir.join("none"), false)], ["built-in".to_string()].into());
        let got: Vec<_> = found.iter().map(|p| (p.manifest().id, p.manifest().enabled_by_default)).collect();
        assert_eq!(got, [("one", true), ("two", false)], "installed plugins start off");
        assert_eq!(found[1].manifest().settings[1].default, "x");
        // the vault's settings of a community plugin are the defaults, where they fit
        let mut three = manifest("three", 1);
        three["obsidianSettings"] = json!("their-id");
        three["settings"] = json!([
            {"key": "a", "label": "A", "type": "toggle", "default": true},
            {"key": "n", "label": "N", "type": "number", "default": 3},
            {"key": "b", "label": "B", "type": "choice", "default": "x", "options": [{"value": "x", "label": "X"}]}
        ]);
        add("more", "three", three);
        let theirs = dir.join("vault/.obsidian/plugins/their-id");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("data.json"), r#"{"a": false, "n": "4", "b": "y", "other": 1}"#).unwrap();
        let found = discover_in(&dir.join("vault"), &[(dir.join("more"), false)], Default::default());
        let defaults: Vec<_> = found[0].manifest().settings.iter().map(|s| s.default.clone()).collect();
        assert_eq!(defaults, [json!(false), json!(3.0), json!("x")]);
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
        let found = discover_in(Path::new(""), &[(folder.clone(), true)], Default::default());
        assert_eq!(found.iter().map(|p| p.manifest().id).collect::<Vec<_>>(), ["academic-notes", "charts", "dot-graphs", "latex-suite", "mermaid", "plots"]);
        let block = |language, wasm: PathBuf| Block { language, blocks: Rc::new(Blocks::new(Wasm::new("x", wasm, Default::default()).into())) };
        let charts = block("chart", folder.join("charts/plugin.wasm"));
        let typst = |b: &Block, code: &str| b.export_typst(code, &|_| String::new());
        let code = "type: bar\nlabels: [a, b]\nwidth: 50%\nseries:\n  - title: S\n    data: [1, 4]\n";
        let t = typst(&charts, code).expect("a chart");
        assert!(t.contains("* 0.500 / 348.0pt") && t.contains("rect(") && t.contains("\"a\""), "{t}");
        assert_eq!(typst(&charts, "type: pie"), None, "a message is not exported");
        assert_eq!(typst(&block("chart", folder.join("missing.wasm")), code), None);
        // a long line chart stays well inside the limit
        let data: Vec<String> = (0..5000).map(|i| (i % 97).to_string()).collect();
        let t0 = std::time::Instant::now();
        assert!(typst(&charts, &format!("type: line\nseries:\n  - data: [{}]\n", data.join(","))).is_some());
        println!("5,000 points: {:?}", t0.elapsed());
        let t0 = std::time::Instant::now();
        typst(&charts, "type: bar\nseries:\n  - data: [1, 2, 3]\n");
        println!("small chart: {:?}", t0.elapsed());
        let plots = block("desmos-graph", folder.join("plots/plugin.wasm"));
        let t = typst(&plots, "y<x\n").expect("a graph");
        assert!(t.contains("curve(fill:") && t.contains("even-odd") && t.contains("dash:") && t.contains("luma(200)"), "{t}");
        let dot = block("dot", folder.join("dot-graphs/plugin.wasm"));
        let t = typst(&dot, "graph { a -- b [style=dashed, label=\"1/3\"] }").expect("a graph");
        assert!(t.contains("dash:") && t.contains("\"1/3\""), "{t}");
        // the largest graphs stay inside the limit in every layout
        let edges: String = (0..1500).map(|i| format!("n{} -- n{}\n", i % 300, (i * 7 + i / 300 + 1) % 300)).collect();
        for engine in ["dot", "neato", "circo", "twopi"] {
            let t0 = std::time::Instant::now();
            assert!(typst(&dot, &format!("graph {{ layout={engine}\n{edges} }}")).is_some(), "{engine}");
            println!("300 nodes, 1,500 edges with {engine}: {:?}", t0.elapsed());
        }
        let mermaid = block("mermaid", folder.join("mermaid/plugin.wasm"));
        let links: String = (0..150).map(|i| format!("n{i}[Node {i}] --> n{}\n", (i * 7 + 3) % 150)).collect();
        let messages: String = (0..40).map(|i| format!("A->>B: Message {i}\n")).collect();
        for (code, label) in [
            ("flowchart LR\nA[Start] -->|yes| B{End}".to_string(), "\"yes\""),
            (format!("flowchart TD\n{links}"), "\"Node 149\""),
            // drawn from SVG, because of the actor
            (format!("sequenceDiagram\nactor A as Alice\n{messages}"), "\"Message 39\""),
        ] {
            let t0 = std::time::Instant::now();
            let t = typst(&mermaid, &code).expect("a diagram");
            println!("diagram of {} lines: {:?}", code.lines().count(), t0.elapsed());
            assert!(t.contains(label), "{label}");
        }
        assert_eq!(typst(&mermaid, "flowchart TD\nA[Start"), None, "a mistake is not exported");
        // a slow block doesn't hold up the frame, and is there on a later one
        let circles: String = (1..=12).map(|r| format!("x^2+y^2={r}\n")).collect();
        let c = tephra_plugin_api::Rgba(0, 0, 0, 1.0);
        let colors = Colors { text: c, muted: c, line: c, background: c };
        let ask = |width| plots.blocks.answer_within("desmos-graph", &circles, width, colors, Duration::ZERO);
        assert!(matches!(ask(600.0), Err(None)) && matches!(ask(600.0), Err(None)));
        let wait = |width| {
            let t0 = std::time::Instant::now();
            while ask(width).is_err() {
                assert!(t0.elapsed().as_secs() < 20, "never drawn");
                std::thread::sleep(Duration::from_millis(5));
            }
            println!("twelve circles: {:?}", t0.elapsed());
            assert!(ask(width).unwrap().is_ok());
        };
        wait(600.0);
        assert!(matches!(ask(500.0), Err(Some(_))), "the last drawing stays while another is made");
        wait(500.0);
    }
}
