//! The interface between Tephra and its WebAssembly plugins, used by both sides.
//!
//! A plugin is a folder with a [`Manifest`] (`plugin.json`) and a module (`plugin.wasm`). The
//! module exports its memory and two functions, which [`export_plugin!`] writes:
//!
//! - `tephra_alloc(len) -> ptr` reserves room for a request;
//! - `tephra_call(ptr, len) -> ptr << 32 | len` takes a [`Request`] as JSON, frees its room, and
//!   returns the address and length of an [`Output`] as JSON, which stays until the next call.
//!
//! A module can't import anything: it has no files, no network and no clock. Every call runs in a
//! new instance, so nothing is remembered from one call to the next. The exception are the calls of
//! a plugin that takes part in typing, which share an instance: see [`Plugin::typing_rules`].

mod draw;
pub mod environments;
mod notes;
mod typing;

pub use draw::{Align, Prim, Rgba};
pub use notes::{BodyRequest, Callout, CalloutRules, Item, Label, Line, Look, Part, Style};
pub use typing::{Before, Bounds, Edit, Event, Hit, Key, Place, Problem, Reply, Selected, Side, Status, Stop, Trigger, Typed, TypingRules, TypingSetup, Undo};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The interface version. It changes when plugins built for an earlier one would stop working.
pub const API_VERSION: u32 = 1;

/// `plugin.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    /// The [`API_VERSION`] the plugin was built for.
    pub api: u32,
    /// Lowercase letters, digits and hyphens; also the name of the plugin's folder.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// Languages of the fenced code blocks the plugin draws.
    #[serde(default)]
    pub code_languages: Vec<String>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    /// The plugin has a say in callouts, their numbers and the links to them.
    #[serde(default)]
    pub callouts: bool,
    /// People can change the plugin's callouts and add their own, on pages of its settings. The
    /// plugin reads what they set through [`environments`], and its rules say what can be changed
    /// ([`Callout::environment`]).
    #[serde(default)]
    pub environments: bool,
    /// Adds a sidebar panel "Contents" with the note's headings and labelled callouts.
    #[serde(default)]
    pub contents_panel: bool,
    /// The plugin takes part in typing.
    #[serde(default)]
    pub typing: bool,
    /// The id of a community plugin for Obsidian whose settings of the same names, if the vault
    /// has them, are the defaults of this one's.
    #[serde(default)]
    pub obsidian_settings: Option<String>,
    /// Only for plugins that ship with the app.
    #[serde(default)]
    pub obsidian_cache: Option<ObsidianCache>,
}

/// Pictures that a community plugin for Obsidian keeps in the vault, so that it needn't draw its
/// blocks again. The app writes and removes them; the plugin draws them and identifies each by
/// [`Plugin::cache_key`].
///
/// A picture is `<folder>/<prefix><SHA-256 of the key>.svg`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObsidianCache {
    /// The community plugin's id. Its `cache` setting says whether pictures are kept, and where.
    pub plugin: String,
    /// The folder when that plugin names none.
    pub folder: String,
    pub prefix: String,
}

/// A row of the plugin's settings page. The current values arrive with every request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// Not on the settings page: for values that come from Obsidian.
    #[serde(default)]
    pub hidden: bool,
    /// A setting of the community plugin that has to be true for its value of this one to count.
    #[serde(default)]
    pub obsidian_switch: Option<String>,
    #[serde(flatten)]
    pub kind: SettingKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SettingKind {
    Toggle { default: bool },
    Text { default: String },
    /// The path of a file in the vault. A plugin that takes part in typing gets its text.
    File { default: String },
    Number { default: f64 },
    Choice { default: String, options: Vec<Choice> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Request {
    RenderBlock(BlockRequest),
    CacheKey(BlockRequest),
    CalloutRules { settings: Map<String, Value> },
    Labels { items: Vec<Item>, settings: Map<String, Value> },
    CalloutBody(BodyRequest),
    TypingRules(TypingSetup),
    Typed(Typed),
}

/// A fenced code block to draw, on screen or in a PDF.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlockRequest {
    pub language: String,
    pub code: String,
    /// The room there is, in pixels.
    pub width: f32,
    pub colors: Colors,
    pub settings: Map<String, Value>,
}

/// Colours of the theme in use.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Colors {
    pub text: Rgba,
    /// Less prominent text, such as the numbers on an axis.
    pub muted: Rgba,
    /// Rules and grid lines.
    pub line: Rgba,
    pub background: Rgba,
}

/// What a plugin answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Output {
    /// A drawing, centred in the note.
    Figure(Figure),
    /// A line of text in place of the block.
    Message { text: String, error: bool },
    /// The note's headings as links, from the second level down to `depth`. In a PDF they have
    /// page numbers.
    Contents { title: String, depth: u8 },
    /// See [`Plugin::cache_key`].
    Key(Option<String>),
    CalloutRules(CalloutRules),
    Labels(Vec<Option<Label>>),
    Lines(Vec<Line>),
    TypingRules(TypingRules),
    Typed(Option<Reply>),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Figure {
    pub width: f32,
    pub height: f32,
    pub prims: Vec<Prim>,
    /// Draws a thin border around it.
    pub frame: bool,
    /// Mistakes in the block, listed below the figure on screen.
    pub errors: Vec<String>,
}

/// What a plugin does. Implement the parts its manifest names, and pass the type to
/// [`export_plugin!`].
pub trait Plugin {
    /// Draws a block in one of the manifest's `codeLanguages`: a figure, contents or a message.
    fn render_block(_request: &BlockRequest) -> Output {
        Output::Message { text: "This plugin draws no blocks.".into(), error: true }
    }

    /// What identifies the block's picture in the [`ObsidianCache`]. None: it has no picture,
    /// because of a mistake in the block, for example.
    fn cache_key(_request: &BlockRequest) -> Option<String> {
        None
    }

    fn callout_rules(_settings: &Map<String, Value>) -> CalloutRules {
        CalloutRules::default()
    }

    /// The label of each item, in the same order. Asked again only when the items change, not
    /// when other text does.
    fn labels(items: &[Item], _settings: &Map<String, Value>) -> Vec<Option<Label>> {
        vec![None; items.len()]
    }

    /// The body of a callout whose rules say `draws_body`: lines, or a message.
    fn callout_body(_request: &BodyRequest) -> Output {
        Output::Lines(Vec::new())
    }

    /// When to call [`typed`](Self::typed). Asked once for each instance, before anything else, so
    /// this is where to load what `typed` needs into a `thread_local!`. The instance lives until
    /// the settings change or a call fails; then a new one starts here.
    fn typing_rules(_setup: &TypingSetup) -> TypingRules {
        TypingRules::default()
    }

    /// A key was pressed where a trigger fired. None: the key does what it does otherwise.
    fn typed(_typed: &Typed) -> Option<Reply> {
        None
    }
}

/// Answers a request given as JSON; [`export_plugin!`] calls it.
pub fn respond<P: Plugin>(request: &[u8]) -> Vec<u8> {
    let output = match serde_json::from_slice(request) {
        Ok(Request::RenderBlock(r)) => P::render_block(&r),
        Ok(Request::CacheKey(r)) => Output::Key(P::cache_key(&r)),
        Ok(Request::CalloutRules { settings }) => Output::CalloutRules(P::callout_rules(&settings)),
        Ok(Request::Labels { items, settings }) => Output::Labels(P::labels(&items, &settings)),
        Ok(Request::CalloutBody(r)) => P::callout_body(&r),
        Ok(Request::TypingRules(s)) => Output::TypingRules(P::typing_rules(&s)),
        Ok(Request::Typed(t)) => Output::Typed(P::typed(&t)),
        Err(e) => Output::Message { text: format!("unknown request: {e}"), error: true },
    };
    serde_json::to_vec(&output).expect("an output is always valid JSON")
}

/// Exports a [`Plugin`] from a WebAssembly module. Does nothing on other targets, where the
/// plugin's unit tests run.
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        #[cfg(target_arch = "wasm32")]
        const _: () = {
            std::thread_local! {
                /// The last answer, until the app has read it.
                static OUTPUT: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
            }

            #[no_mangle]
            extern "C" fn tephra_alloc(len: u32) -> u32 {
                Box::leak(vec![0u8; len as usize].into_boxed_slice()).as_mut_ptr() as u32
            }

            /// # Safety
            /// `ptr` and `len` describe a request written to memory from `tephra_alloc`, which is
            /// freed here.
            #[no_mangle]
            unsafe extern "C" fn tephra_call(ptr: u32, len: u32) -> u64 {
                let request = Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr as *mut u8, len as usize));
                let output = $crate::respond::<$plugin>(&request);
                let at = (output.as_ptr() as u64) << 32 | output.len() as u64;
                OUTPUT.with(|o| *o.borrow_mut() = output);
                at
            }
        };
    };
}
