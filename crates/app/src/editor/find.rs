//! Find in the current note (Ctrl+F): a bar above the text, every match highlighted,
//! Enter / Shift+Enter to step through them.

use std::ops::Range;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::*;
use tephra_core::search::{build_regex, SearchOptions};

use super::{Editor, Find, FIND_CONTEXT};

thread_local! {
    /// Shared by every note's find bar for the rest of the session.
    static OPTIONS: std::cell::Cell<SearchOptions> = const { std::cell::Cell::new(SearchOptions { match_case: false, whole_word: false, regex: false }) };
}

pub struct FindBar {
    pub input: Entity<InputState>,
    pub matches: Vec<Range<usize>>,
    /// Index into `matches` of the selected one.
    pub current: Option<usize>,
    /// Why the query matches nothing it could (an invalid regular expression).
    pub error: Option<String>,
    /// The note version the matches were computed for.
    version: u64,
    _sub: Subscription,
}

/// Every non-empty occurrence of `needle` in `text`, not overlapping; Err for an invalid
/// regular expression.
pub fn find_all(text: &str, needle: &str, o: &SearchOptions) -> Result<Vec<Range<usize>>, String> {
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let re = build_regex(needle, o)?;
    Ok(re.find_iter(text).map(|m| m.range()).filter(|r| !r.is_empty()).collect())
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
            self.find = Some(FindBar { input, matches: Vec::new(), current: None, error: None, version: u64::MAX, _sub: sub });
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
        let opts = OPTIONS.with(|o| o.get());
        let weak = cx.entity().downgrade();
        let count = match (bar.current, bar.matches.len()) {
            _ if bar.error.is_some() => bar.error.clone().unwrap_or_default(),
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
                .capture_key_down(cx.listener(|e, ev: &KeyDownEvent, window, cx| {
                    if let Some(o) = crate::ui::toggle_for_key(OPTIONS.with(|o| o.get()), &ev.keystroke) {
                        cx.stop_propagation();
                        return e.set_find_options(o, cx);
                    }
                    match ev.keystroke.key.as_str() {
                        "escape" => {
                            cx.stop_propagation();
                            e.close_find(window, cx);
                        }
                        "enter" => {
                            cx.stop_propagation();
                            e.find_step(if ev.keystroke.modifiers.shift { -1 } else { 1 }, cx);
                        }
                        _ => {}
                    }
                }))
                .child(div().w(crate::ui::r(280.)).child(Input::new(&bar.input).small()))
                .child(crate::ui::search_toggles("find-opt", opts, cx, move |o, _, cx| {
                    let _ = weak.update(cx, |e, cx| e.set_find_options(o, cx));
                }))
                .child(div().text_xs().text_color(if bar.error.is_some() { theme.danger } else { theme.muted_foreground }).child(count))
                .into_any_element(),
        )
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn set_find_options(&mut self, o: SearchOptions, cx: &mut Context<Self>) {
        OPTIONS.with(|c| c.set(o));
        self.refresh_find(true, cx);
    }

    /// Recomputes the matches; `jump`: select the first one at or after the caret.
    pub fn refresh_find(&mut self, jump: bool, cx: &mut Context<Self>) {
        let version = self.doc.version();
        let Some(bar) = &mut self.find else { return };
        let needle = bar.input.read(cx).value().to_string();
        let found = find_all(&self.doc.text(), &needle, &OPTIONS.with(|o| o.get()));
        bar.error = found.as_ref().err().cloned();
        bar.matches = found.unwrap_or_default();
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
    use tephra_core::search::SearchOptions;

    fn find(text: &str, needle: &str, match_case: bool, whole_word: bool, regex: bool) -> Vec<String> {
        find_all(text, needle, &SearchOptions { match_case, whole_word, regex }).unwrap().into_iter().map(|r| text[r].to_string()).collect()
    }

    #[test]
    fn finds_every_occurrence_ignoring_case() {
        let o = SearchOptions::default();
        assert_eq!(find_all("Ab ab aB", "ab", &o).unwrap(), vec![0..2, 3..5, 6..8]);
        assert_eq!(find_all("aaaa", "aa", &o).unwrap(), vec![0..2, 2..4]);
        assert_eq!(find_all("x (y) z", "(y)", &o).unwrap(), vec![2..5], "the query is literal text");
        assert_eq!(find_all("Èlan èlan", "ÈLAN", &o).unwrap(), vec![0..5, 6..11]);
        assert!(find_all("abc", "", &o).unwrap().is_empty());
    }

    #[test]
    fn match_case() {
        assert_eq!(find("Ab ab aB", "ab", true, false, false), ["ab"]);
        assert_eq!(find("Èlan èlan", "Èlan", true, false, false), ["Èlan"]);
    }

    #[test]
    fn whole_word() {
        assert_eq!(find("cat concat Cat cats", "cat", false, true, false), ["cat", "Cat"]);
        assert_eq!(find("cat concat Cat cats", "cat", true, true, false), ["cat"]);
        assert_eq!(find("a.b a-b", "a.b", false, true, false), ["a.b"], "literal without regex");
    }

    #[test]
    fn regex() {
        assert_eq!(find("id-1 ID-22 idx", r"id-\d+", false, false, true), ["id-1", "ID-22"]);
        assert_eq!(find("id-1 ID-22 idx", r"id-\d+", true, false, true), ["id-1"]);
        assert_eq!(find("one\ntwo\nthree", "^t\\w+$", false, false, true), ["two", "three"], "anchors per line");
        assert_eq!(find("cat concat", "c.t", false, true, true), ["cat"]);
        assert_eq!(find("abc", "x*", false, false, true), Vec::<&str>::new(), "empty matches are skipped");
        assert!(find_all("abc", "(", &SearchOptions { regex: true, ..Default::default() }).is_err());
        assert_eq!(find("a(b", "(", false, false, false), ["("]);
    }
}
