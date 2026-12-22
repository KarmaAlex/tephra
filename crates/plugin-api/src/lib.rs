//! The interface between Tephra and its WebAssembly plugins, used by both sides.
//!
//! A plugin is a folder with a [`Manifest`] (`plugin.json`) and a module (`plugin.wasm`). The
//! module exports its memory and two functions, which [`export_plugin!`] writes:
//!
//! - `tephra_alloc(len) -> ptr` reserves room for a request;
//! - `tephra_call(ptr, len) -> ptr << 32 | len` takes a [`Request`] as JSON and returns the
//!   address and length of an [`Output`] as JSON.
//!
//! A module can't import anything: it has no files, no network and no clock. Every call runs in a
//! new instance, so nothing is remembered from one call to the next.

mod draw;

pub use draw::{Align, Prim, Rgba};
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
}

/// A row of the plugin's settings page. The current values arrive with every request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(flatten)]
    pub kind: SettingKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SettingKind {
    Toggle { default: bool },
    Text { default: String },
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
    pub line: Rgba,
}

/// What a plugin answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Output {
    /// A drawing, centred in the note.
    Figure { width: f32, height: f32, prims: Vec<Prim> },
    /// A line of text in place of the block.
    Message { text: String, error: bool },
}

/// What a plugin does. Implement it and pass the type to [`export_plugin!`].
pub trait Plugin {
    fn render_block(request: &BlockRequest) -> Output;
}

/// Answers a request given as JSON; [`export_plugin!`] calls it.
pub fn respond<P: Plugin>(request: &[u8]) -> Vec<u8> {
    let output = match serde_json::from_slice(request) {
        Ok(Request::RenderBlock(r)) => P::render_block(&r),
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
            #[no_mangle]
            extern "C" fn tephra_alloc(len: u32) -> u32 {
                Box::leak(vec![0u8; len as usize].into_boxed_slice()).as_mut_ptr() as u32
            }

            /// # Safety
            /// `ptr` and `len` describe a request written to memory from `tephra_alloc`.
            #[no_mangle]
            unsafe extern "C" fn tephra_call(ptr: u32, len: u32) -> u64 {
                let request = std::slice::from_raw_parts(ptr as *const u8, len as usize);
                let output = Box::leak($crate::respond::<$plugin>(request).into_boxed_slice());
                (output.as_ptr() as u64) << 32 | output.len() as u64
            }
        };
    };
}
