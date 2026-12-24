//! Word count (Obsidian core plugin): words and characters of the active note in the status line.

use std::rc::Rc;

use serde_json::{Map, Value};

use super::api::*;

pub struct WordCount {
    manifest: PluginManifest,
}

impl WordCount {
    pub fn new() -> Self {
        Self {
            manifest: PluginManifest {
                id: "word-count",
                name: "Word count",
                version: "0.1.0",
                description: "Shows the word and character count in the status line.",
                group: PluginGroup::Writing,
                enabled_by_default: true,
                settings: vec![],
                code_languages: &[],
            },
        }
    }
}

/// Words (whitespace-separated runs containing a letter or digit) and characters.
pub fn count(text: &str) -> (usize, usize) {
    let words = text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    (words, text.chars().count())
}

/// `1234567` → `1,234,567`.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

impl Plugin for WordCount {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, _: &Map<String, Value>, reg: &mut Registrar) {
        reg.status_item(StatusItem {
            id: "words".into(),
            text: Rc::new(|e| {
                let e = e?;
                let sel = e.doc.selection();
                let text = if sel.is_empty() { e.doc.text() } else { e.doc.slice(sel.range()) };
                let (w, c) = count(&text);
                let plural = |n: usize, s: &str| format!("{} {s}{}", grouped(n), if n == 1 { "" } else { "s" });
                let what = if sel.is_empty() { "" } else { " selected" };
                Some(format!("{}\u{2003}{}{what}", plural(w, "word"), plural(c, "character")).into())
            }),
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts() {
        assert_eq!(super::count("a b  c\n- d $x$"), (5, 14));
        assert_eq!(super::count(""), (0, 0));
    }

    #[test]
    fn long_counts_are_grouped() {
        assert_eq!([0, 999, 1000, 1234567].map(super::grouped), ["0", "999", "1,000", "1,234,567"]);
    }
}
