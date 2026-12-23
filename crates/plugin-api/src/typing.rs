//! What a plugin with `"typing": true` in its manifest can do while a note is typed in.
//!
//! The plugin says once when it wants to be asked ([`TypingRules`]). The app checks that itself on
//! every key, so keys that concern no plugin cost next to nothing. When a [`Trigger`] fires, the
//! plugin gets the text around the caret ([`Typed`]) and answers with edits ([`Reply`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// What the plugin has to work with when it starts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TypingSetup {
    pub settings: Map<String, Value>,
    /// The text of the files named by settings of the type `file`, by the setting's key. A file
    /// that can't be read is missing.
    pub files: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TypingRules {
    pub triggers: Vec<Trigger>,
    /// Shows the inline formula the caret is in, typeset, beside its line.
    pub formula_preview: Option<Side>,
    /// Lines for the plugin's settings page: what was loaded, and mistakes in the user's files.
    pub status: Vec<Status>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Above,
    Below,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub text: String,
    pub error: bool,
}

/// When the plugin is asked. All the conditions have to hold.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Trigger {
    /// None: any typed character, which then counts as the end of the text before the caret.
    pub key: Option<Key>,
    /// What the text before the caret ends with.
    pub before: Before,
    /// None: anywhere.
    pub places: Option<Vec<Place>>,
    pub selection: Selected,
    /// Also wherever there are tabstops to move between, whatever `places` says.
    pub in_snippet: bool,
    /// The plugin needs the whole note, not only the text around the caret.
    pub whole_note: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Key {
    Char(String),
    Tab,
    ShiftTab,
    Enter,
    ShiftEnter,
    Backspace,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Before {
    #[default]
    Anything,
    Text(String),
    /// A regular expression in the syntax of the Rust crate `fancy-regex`, tried on the caret's line
    /// and the one before it. It has to end with `$`. One that is not valid counts as fulfilled,
    /// and its [`Hit`] says that it was not checked.
    Pattern(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// Outside formulas and code blocks.
    Text,
    InlineCode,
    /// `$…$`.
    InlineFormula,
    /// `$$…$$`.
    DisplayFormula,
    /// A fenced code block. As a condition, None means any language.
    CodeBlock(Option<String>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Selected {
    #[default]
    Nothing,
    Something,
    Either,
}

/// A key pressed where a trigger fired. Positions are byte offsets into `text`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Typed {
    pub event: Event,
    /// The triggers that fired, in the order of [`TypingRules::triggers`].
    pub hits: Vec<Hit>,
    /// The paragraph, formula or other block the caret is in, with a line before and after it; or
    /// the whole note, if one of the triggers needs it. The key is not in it yet.
    pub text: String,
    /// Where `text` starts in the note, counted in UTF-16 units.
    pub start_utf16: usize,
    pub anchor: usize,
    /// The caret.
    pub head: usize,
    /// InlineCode, like Text, has no `bounds`.
    pub place: Place,
    /// The formula or code block the caret is in.
    pub bounds: Option<Bounds>,
    /// With the whole note only: the paragraph, quote or whole list the caret is in.
    pub section: Option<(usize, usize)>,
    /// There are tabstops left from an earlier snippet.
    pub in_snippet: bool,
    /// [`Edit::NextStop`] has somewhere to go.
    pub next_stop: bool,
    /// [`Edit::PreviousStop`] has somewhere to go.
    pub previous_stop: bool,
    /// The user's local time, in milliseconds since the start of 1970.
    pub local_time: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Event {
    Key(Key),
    /// The edits of the last [`Reply`] were made; this is its `again`.
    Again(u32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// Its index in [`TypingRules::triggers`].
    pub trigger: usize,
    /// Where the match starts. None: the trigger has a pattern that the app can't use, so
    /// whether it matches is for the plugin to find out.
    pub start: Option<usize>,
    /// The pattern's groups, the whole match first.
    pub groups: Vec<Option<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bounds {
    pub inner_start: usize,
    pub inner_end: usize,
    /// With the delimiters.
    pub outer_start: usize,
    pub outer_end: usize,
}

/// What to do instead of what the key does otherwise.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reply {
    /// Made in this order; positions are in the text as the edits before left it. When the plugin
    /// fails, none of them is made.
    pub edits: Vec<Edit>,
    /// Ask again once the edits are made, with [`Event::Again`] and this number. Triggers for any
    /// typed character are tried on the changed text.
    pub again: Option<u32>,
    /// The key also does what it does otherwise.
    pub pass_on: bool,
    /// What went wrong in the user's files while the key was handled. The edits are made anyway.
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    /// Which of the user's definitions failed, counted from 0. The app's log gets only this number.
    pub definition: usize,
    /// For the terminal. It can quote the user's files, so it is kept out of the log.
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edit {
    /// The caret goes after the inserted text.
    Replace { start: usize, end: usize, text: String, undo: Undo },
    /// Replaces text and selects the first of the tabstops in it. `stops` are positions in `text`.
    Snippet { start: usize, end: usize, text: String, stops: Vec<Stop> },
    Select { anchor: usize, head: usize },
    NextStop,
    PreviousStop,
}

/// How an edit is undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Undo {
    /// Together with the characters typed before it.
    Typing,
    /// Together with the characters deleted before it.
    Deleting,
    /// On its own.
    Step,
}

/// A place Tab goes to. Stops with the same number are edited together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    pub number: usize,
    pub start: usize,
    pub end: usize,
}
