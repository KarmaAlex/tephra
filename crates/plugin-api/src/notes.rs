//! What a plugin can say about a note's callouts, equations and references. The app finds them
//! and draws them; the plugin decides how they look and what they are called.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::environments::Environment;
use crate::Rgba;

/// The rules of a plugin with `callouts` in its manifest, asked for once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CalloutRules {
    pub callouts: Vec<Callout>,
    /// Hovering a link to a block shows the block.
    pub preview_references: bool,
    /// The deepest heading in the panel of a plugin with a `contentsPanel`.
    pub contents_depth: u8,
}

/// How the callouts of some types look and behave.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Callout {
    /// The types, in lowercase: `> [!type]`.
    pub kinds: Vec<String>,
    pub look: Look,
    /// The accent in light and dark themes.
    pub light: Rgba,
    pub dark: Rgba,
    /// Shown for the type until a [`Label`] replaces it.
    pub name: String,
    /// Shown at the end of the body, on the right.
    pub end_mark: Option<String>,
    /// The plugin draws the body ([`Plugin::callout_body`](crate::Plugin::callout_body)).
    pub draws_body: bool,
    /// Commands that open a statement in the body, with what closes it: `("IF", "\\ENDIF")`.
    /// Enter after `\IF{…}` adds the closing line.
    pub closers: Vec<(String, String)>,
    /// What the settings pages of a plugin with `environments` show of it. Without `kinds` it
    /// stands for the note's formulas.
    pub environment: Option<Environment>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// A bordered box with the name on a filled badge.
    #[default]
    Badge,
    /// An accent bar, and the name in italics on the first line.
    Soft,
    /// Rules above and below.
    Rules,
    /// Centred, with a caption.
    CaptionBelow,
    CaptionAbove,
}

/// What can be labelled in a note, in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Item {
    /// A heading, which has no label itself.
    Heading { level: u8 },
    /// `parent`: the position in the list of the callout around it.
    Callout { kind: String, parent: Option<usize> },
    /// A display formula. `tag`: from `\tag{…}`. `referenced`: some link points at it.
    Equation { tag: Option<String>, referenced: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Label {
    /// Shown on the item itself: "Theorem 1.2". Empty: nothing, it only has a reference.
    pub text: String,
    /// Shown by links to it: "thm 1.2". The app replaces `{title}` with the callout's title and
    /// `{file}` with the note's name.
    pub reference: String,
}

/// A callout's body to draw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BodyRequest {
    pub kind: String,
    /// What follows the type: `[!kind|meta]`.
    pub meta: String,
    /// The lines, without their quote marks.
    pub body: String,
    pub settings: Map<String, Value>,
}

/// A line of set text, wrapped below its own start when it is long.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// How many steps it is indented.
    pub depth: usize,
    pub number: Option<u32>,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// Shown as it is, never read as Markdown.
    Text(String),
    /// TeX.
    Math(String),
    /// Bold.
    Keyword(String),
    /// Small capitals.
    Name(String),
    /// Muted italics after ` // `.
    Comment(Vec<Part>),
    /// A line break.
    Break,
    Span(Style, Vec<Part>),
    Space,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    /// Relative to the text around it.
    pub size: Option<f32>,
    pub bold: bool,
    pub light: bool,
    pub italic: bool,
    pub smallcaps: bool,
    pub uppercase: bool,
    pub lowercase: bool,
    pub mono: bool,
}
