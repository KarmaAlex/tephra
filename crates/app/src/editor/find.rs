//! Find in the current note (Ctrl+F): a bar above the text, every match highlighted,
//! Enter / Shift+Enter to step through them.

use std::ops::Range;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::*;

use super::{Editor, Find, FIND_CONTEXT};

pub struct FindBar {
    pub input: Entity<InputState>,
    pub matches: Vec<Range<usize>>,
    /// Index into `matches` of the selected one.
    pub current: Option<usize>,
    /// The note version the matches were computed for.
    version: u64,
    _sub: Subscription,
}

/// Every occurrence of `needle` in `text`, ignoring case, not overlapping.
pub fn find_all(text: &str, needle: &str) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }
    let Ok(re) = regex::RegexBuilder::new(&regex::escape(needle)).case_insensitive(true).build() else { return Vec::new() };
    re.find_iter(text).map(|m| m.range()).collect()
}

impl Editor {
    /// Opens the bar (or focuses it again), seeded with the selected text when there is any.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.doc.selection().range();
        let seed = (!sel.is_empty() && sel.len() < 200).then(|| self.doc.slice(sel)).filter(|s| !s.contains('\n'));
        if self.find.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in note…"));
            let sub = cx.subscribe_in(&input, window, |e, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    e.refresh_find(true, cx);
                }
            });
            self.find = Some(FindBar { input, matches: Vec::new(), current: None, version: u64::MAX, _sub: sub });
        }
        let Some(bar) = &self.find else { return };
        let input = bar.input.clone();
        input.update(cx, |s, cx| {
            if let Some(seed) = seed {
                s.set_value(seed, window, cx);
            }
            s.select_all(window, cx);
        });
        let focus = input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.refresh_find(true, cx);
    }

    pub(super) fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bar = self.find.as_ref()?;
        let theme = cx.theme();
        let count = match (bar.current, bar.matches.len()) {
            (_, 0) if bar.input.read(cx).value().is_empty() => String::new(),
            (_, 0) => "No results".to_string(),
            (Some(c), n) => format!("{} of {n}", c + 1),
            (None, n) => format!("{n} results"),
        };
        Some(
            div()
                .key_context(FIND_CONTEXT)
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .on_action(cx.listener(|e, _: &Find, window, cx| e.open_find(window, cx)))
                .capture_key_down(cx.listener(|e, ev: &KeyDownEvent, window, cx| match ev.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        e.close_find(window, cx);
                    }
                    "enter" => {
                        cx.stop_propagation();
                        e.find_step(if ev.keystroke.modifiers.shift { -1 } else { 1 }, cx);
                    }
                    _ => {}
                }))
                .child(div().w(crate::ui::r(280.)).child(Input::new(&bar.input).small()))
                .child(div().text_xs().text_color(theme.muted_foreground).child(count))
                .into_any_element(),
        )
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Recomputes the matches; `jump`: select the first one at or after the caret.
    pub fn refresh_find(&mut self, jump: bool, cx: &mut Context<Self>) {
        let version = self.doc.version();
        let Some(bar) = &mut self.find else { return };
        let needle = bar.input.read(cx).value().to_string();
        bar.matches = find_all(&self.doc.text(), &needle);
        bar.version = version;
        bar.current = None;
        if jump && !bar.matches.is_empty() {
            let at = self.doc.selection().range().start;
            let ix = bar.matches.iter().position(|m| m.start >= at).unwrap_or(0);
            self.select_match(ix, cx);
        }
        cx.notify();
    }

    /// Matches for the current text (recomputed after an edit).
    pub fn find_matches(&mut self, cx: &mut Context<Self>) -> Option<&FindBar> {
        if self.find.as_ref().is_some_and(|b| b.version != self.doc.version()) {
            self.refresh_find(false, cx);
        }
        self.find.as_ref()
    }

    /// Selects the next (`dir` 1) or previous (-1) match, wrapping around.
    pub fn find_step(&mut self, dir: isize, cx: &mut Context<Self>) {
        if self.find.as_ref().is_some_and(|b| b.version != self.doc.version()) {
            self.refresh_find(false, cx);
        }
        let Some(bar) = &self.find else { return };
        let n = bar.matches.len();
        if n == 0 {
            return;
        }
        let ix = match bar.current {
            Some(c) => (c as isize + dir).rem_euclid(n as isize) as usize,
            None => {
                let at = self.doc.selection().range().start;
                let next = bar.matches.iter().position(|m| m.start >= at).unwrap_or(0);
                if dir < 0 { (next + n - 1) % n } else { next }
            }
        };
        self.select_match(ix, cx);
    }

    fn select_match(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else { return };
        let Some(m) = bar.matches.get(ix).cloned() else { return };
        bar.current = Some(ix);
        self.set_selection(tephra_core::Selection::new(m.start, m.end), false, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::find_all;

    #[test]
    fn finds_every_occurrence_ignoring_case() {
        assert_eq!(find_all("Ab ab aB", "ab"), vec![0..2, 3..5, 6..8]);
        assert_eq!(find_all("aaaa", "aa"), vec![0..2, 2..4]);
        assert_eq!(find_all("x (y) z", "(y)"), vec![2..5], "the query is literal text");
        assert_eq!(find_all("Èlan èlan", "ÈLAN"), vec![0..5, 6..11]);
        assert!(find_all("abc", "").is_empty());
    }
}
