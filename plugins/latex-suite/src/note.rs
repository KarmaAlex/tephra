//! The text around the caret, and the edits to it that make up the answer.

use std::ops::Range;

use tephra_plugin_api::{Edit, Stop, Typed, Undo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// Edits are made here as well as listed, so that what follows sees their result.
pub struct Note {
    text: String,
    selection: Selection,
    in_snippet: bool,
    pub edits: Vec<Edit>,
}

impl Note {
    pub fn new(t: &Typed) -> Self {
        Self { text: t.text.clone(), selection: Selection { anchor: t.anchor, head: t.head }, in_snippet: t.in_snippet, edits: Vec::new() }
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    pub fn has_tabstops(&self) -> bool {
        self.in_snippet
    }

    pub fn select(&mut self, anchor: usize, head: usize) {
        self.selection = Selection { anchor, head };
        self.edits.push(Edit::Select { anchor, head });
    }

    pub fn set_caret(&mut self, at: usize) {
        self.select(at, at);
    }

    pub fn replace(&mut self, r: Range<usize>, text: &str, undo: Undo) {
        self.text.replace_range(r.clone(), text);
        let caret = r.start + text.len();
        self.selection = Selection { anchor: caret, head: caret };
        self.edits.push(Edit::Replace { start: r.start, end: r.end, text: text.into(), undo });
    }

    /// Replaces `r` with a snippet. `stops` are (number, range within `text`).
    pub fn insert_snippet(&mut self, r: Range<usize>, text: &str, stops: &[(usize, Range<usize>)]) {
        self.text.replace_range(r.clone(), text);
        let first = stops.iter().min_by_key(|(n, _)| *n).map_or(text.len()..text.len(), |(_, s)| s.clone());
        self.selection = Selection { anchor: r.start + first.start, head: r.start + first.end };
        let stops = stops.iter().map(|(number, s)| Stop { number: *number, start: s.start, end: s.end }).collect();
        self.edits.push(Edit::Snippet { start: r.start, end: r.end, text: text.into(), stops });
    }
}
