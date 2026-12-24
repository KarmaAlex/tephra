//! Find in the current note (Ctrl+F): a bar above the text, every match highlighted,
//! Enter / Shift+Enter to step through them. Ctrl+H adds a row to replace the selected match
//! (Enter) or all of them (Ctrl+Enter); see `tephra_core::replace` for what a replacement can say.

use std::ops::Range;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::*;
use tephra_core::replace::{Edits, Replacer};
use tephra_core::search::{build_regex, SearchOptions};
use tephra_core::EditKind;

use super::{Editor, Find, ViewMode, FIND_CONTEXT};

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
    replacement: Entity<InputState>,
    /// Whether the row with the replacement is shown.
    replacing: bool,
    /// How many matches "Replace all" replaced, until the next search.
    replaced: Option<usize>,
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

fn row() -> Div {
    div().flex().items_center().gap_2()
}

/// Around a text field: both fields are equally wide, and narrower where the note is.
fn field() -> Div {
    div().flex_1().min_w_0().max_w(crate::ui::r(280.))
}

impl Editor {
    /// Opens the bar (or focuses it again), seeded with the selected text when there is any;
    /// `replace`: with the row for the replacement.
    pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.doc.selection().range();
        let seed = (!sel.is_empty() && sel.len() < 200).then(|| self.doc.slice(sel)).filter(|s| !s.contains('\n'));
        if self.find.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in note…"));
            let sub = cx.subscribe_in(&input, window, |e, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    e.refresh_find(true, cx);
                }
            });
            let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("Replace with…"));
            self.find = Some(FindBar { input, matches: Vec::new(), current: None, error: None, version: u64::MAX, replacement, replacing: false, replaced: None, _sub: sub });
        }
        let Some(bar) = &mut self.find else { return };
        bar.replacing |= replace;
        let (input, replacement) = (bar.input.clone(), bar.replacement.clone());
        input.update(cx, |s, cx| {
            if let Some(seed) = seed {
                s.set_value(seed, window, cx);
            }
            s.select_all(window, cx);
        });
        // with something to find already, what is missing is its replacement
        let next = if replace && !input.read(cx).value().is_empty() { replacement } else { input };
        let focus = next.read(cx).focus_handle(cx);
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
            _ if bar.replaced.is_some() => format!("{} replaced", bar.replaced.unwrap_or_default()),
            (_, 0) if bar.input.read(cx).value().is_empty() => String::new(),
            (_, 0) => "No matches".to_string(),
            (Some(c), n) => format!("{} of {n}", c + 1),
            (None, n) => format!("{n} matches"),
        };
        let reading = self.mode == ViewMode::Reading;
        let replace_row = bar.replacing.then(|| {
            let button = |id: &'static str, label: &'static str, tip: &'static str| {
                let tip = match () {
                    _ if reading => "Not available in reading view",
                    _ if bar.matches.is_empty() => "Nothing to replace",
                    _ => tip,
                };
                Button::new(id).ghost().small().h(crate::ui::r(30.)).label(label).tooltip(tip).disabled(reading || bar.matches.is_empty())
            };
            row()
                .pl(crate::ui::r(38.))
                .child(field().relative().child(Input::new(&bar.replacement).small().h(crate::ui::r(32.)).aria_label("Replace with")).children(crate::script::probe(|| "find-replacement".into(), cx)))
                .child(div().flex_none().relative().child(button("find-replace", "Replace", "Replace this match (Enter)").on_click(cx.listener(|e, _, _, cx| e.replace_current(cx)))).children(crate::script::probe(|| "find-replace".into(), cx)))
                .child(
                    div()
                        .flex_none()
                        .relative()
                        .child(button("find-replace-all", "Replace all", "Replace every match in this note (Ctrl+Enter)").on_click(cx.listener(|e, _, _, cx| e.replace_all(cx))))
                        .children(crate::script::probe(|| "find-replace-all".into(), cx)),
                )
        });
        let toggle = crate::ui::icon_button("find-replacing", Lucide::Replace).w(crate::ui::r(30.)).h(crate::ui::r(30.)).tooltip(crate::ui::tip("Replace", "app:replace-in-note", cx));
        Some(
            div()
                .key_context(FIND_CONTEXT)
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .on_action(cx.listener(|e, _: &Find, window, cx| e.open_find(false, window, cx)))
                .capture_key_down(cx.listener(|e, ev: &KeyDownEvent, window, cx| {
                    if let Some(o) = crate::ui::toggle_for_key(OPTIONS.with(|o| o.get()), &ev.keystroke) {
                        cx.stop_propagation();
                        return e.set_find_options(o, cx);
                    }
                    let Some(bar) = &e.find else { return };
                    let focused = |i: &Entity<InputState>, cx: &App| i.read(cx).focus_handle(cx).is_focused(window);
                    let (finding, replacing) = (focused(&bar.input, cx), focused(&bar.replacement, cx));
                    let m = ev.keystroke.modifiers;
                    match ev.keystroke.key.as_str() {
                        "escape" => {
                            cx.stop_propagation();
                            e.close_find(window, cx);
                        }
                        "enter" if replacing && m.control => {
                            cx.stop_propagation();
                            e.replace_all(cx);
                        }
                        "enter" if replacing && !m.shift => {
                            cx.stop_propagation();
                            e.replace_current(cx);
                        }
                        // on a button, Enter presses it
                        "enter" if finding || replacing => {
                            cx.stop_propagation();
                            e.find_step(if m.shift { -1 } else { 1 }, cx);
                        }
                        _ => {}
                    }
                }))
                .child(
                    row()
                        .child(div().flex_none().relative().child(crate::ui::toggled(toggle, bar.replacing, cx).on_click(cx.listener(|e, _, window, cx| e.toggle_replacing(window, cx)))).children(crate::script::probe(|| "find-replacing".into(), cx)))
                        .child(field().child(Input::new(&bar.input).small().h(crate::ui::r(32.)).aria_label("Find in note")))
                        .child(crate::ui::search_toggles("find-opt", opts, cx, move |o, _, cx| {
                            let _ = weak.update(cx, |e, cx| e.set_find_options(o, cx));
                        }).flex_none())
                        .child(div().min_w_0().truncate().text_xs().text_color(if bar.error.is_some() { theme.danger } else { theme.muted_foreground }).child(count)),
                )
                .children(replace_row)
                .into_any_element(),
        )
    }

    fn toggle_replacing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else { return };
        if !bar.replacing {
            return self.open_find(true, window, cx);
        }
        bar.replacing = false;
        let focus = bar.input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// The edits that replace every match with what is typed in the bar.
    fn replacements(&self, cx: &App) -> Edits {
        let Some(bar) = self.find.as_ref().filter(|b| b.replacing && self.mode != ViewMode::Reading) else { return Edits::new() };
        let needle = bar.input.read(cx).value();
        if needle.is_empty() {
            return Edits::new();
        }
        let with = bar.replacement.read(cx).value();
        Replacer::new(&needle, &with, &OPTIONS.with(|o| o.get())).map(|r| r.edits(&self.doc.text())).unwrap_or_default()
    }

    /// Replaces the selected match and selects the next one. While no match is selected, only
    /// selects one, so nothing changes out of sight.
    pub fn replace_current(&mut self, cx: &mut Context<Self>) {
        let selected = self.doc.selection().range();
        let Some((range, new)) = self.replacements(cx).into_iter().find(|(r, _)| *r == selected) else {
            return self.find_step(1, cx);
        };
        self.edit(range.clone(), &new, EditKind::Other, cx);
        self.set_selection(tephra_core::Selection::caret(range.start + new.len()), false, cx);
        self.refresh_find(true, cx);
    }

    /// Replaces every match as one undo step.
    pub fn replace_all(&mut self, cx: &mut Context<Self>) {
        let edits = self.replacements(cx);
        if edits.is_empty() {
            return;
        }
        self.apply_edits(&edits, cx);
        self.refresh_find(false, cx);
        if let Some(bar) = &mut self.find {
            bar.replaced = Some(edits.len());
        }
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
        bar.replaced = None;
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
