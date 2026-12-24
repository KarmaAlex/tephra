//! Search (Obsidian core plugin): full-text search over the vault in the left sidebar, with
//! `"phrases"`, `-exclusion`, `OR`, `( )`, `path:`, `file:`, `tag:` and `content:`
//! (`tephra_core::search`), with match-case, whole-word and regex toggles. Results list each note with its matching lines; clicking one
//! opens the note there (Ctrl+click: new tab). Ctrl+Shift+F focuses it, with the selection
//! as the query. Ctrl+Shift+H adds a field to replace what was found, in one note or in all of
//! them (`tephra_core::replace`): the results show each change before it is made, and Undo takes
//! the last replacement back.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tephra_core::replace::Replacer;
use tephra_core::search::{parse_query_with, FileHit, SearchOptions};
use serde_json::{Map, Value};

use super::api::*;
use super::page_preview::PreviewOnHover as _;
use crate::embeds::SharedVault;

pub const VIEW: &str = "search:search";

/// Highlights `ranges` of `text` (byte ranges) with a tinted background.
pub fn highlighted(text: impl Into<SharedString>, ranges: &[Range<usize>], color: Hsla) -> StyledText {
    let style = HighlightStyle { background_color: Some(color), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
    StyledText::new(text.into()).with_highlights(ranges.iter().map(|r| (r.clone(), style)))
}

/// Like [`highlighted`], with `old` struck through and `new` in the colour of additions.
fn replaced(text: SharedString, old: &[Range<usize>], old_color: Hsla, new: &[Range<usize>], new_color: Hsla) -> StyledText {
    let gone = HighlightStyle { background_color: Some(old_color), strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: None }), ..Default::default() };
    let added = HighlightStyle { background_color: Some(new_color), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
    let mut styles: Vec<_> = old.iter().map(|r| (r.clone(), gone)).chain(new.iter().map(|r| (r.clone(), added))).collect();
    styles.sort_by_key(|(r, _)| r.start);
    StyledText::new(text).with_highlights(styles)
}

/// The line around a match, shortened to fit a sidebar row, with highlights moved along.
pub fn snippet(text: &str, line_start: usize, ranges: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    let line_end = text[line_start..].find('\n').map(|i| line_start + i).unwrap_or(text.len());
    let line = text[line_start..line_end].trim_end_matches('\r');
    let first = ranges.first().map(|r| r.start - line_start).unwrap_or(0);
    // start a little before the first match, on a char boundary; skip leading blanks
    let mut from = first.saturating_sub(24);
    while !line.is_char_boundary(from) {
        from -= 1;
    }
    let lead = line[from..].len() - line[from..].trim_start().len();
    from += lead;
    let mut to = (from + 200).min(line.len());
    while !line.is_char_boundary(to) {
        to -= 1;
    }
    let prefix = if line[..from].trim().is_empty() { "" } else { "…" };
    let shown = format!("{prefix}{}{}", &line[from..to], if to < line.len() { "…" } else { "" });
    let shift = prefix.len() as isize - (line_start + from) as isize;
    let hl = ranges
        .iter()
        .filter_map(|r| {
            let (s, e) = (r.start.max(line_start + from), r.end.min(line_start + to));
            (s < e).then(|| ((s as isize + shift) as usize)..((e as isize + shift) as usize))
        })
        .collect();
    (shown, hl)
}

/// `snippet`'s text with the replacement added after each match: the text, the matches and the
/// replacements in it. `new` has one entry per match, and may have more for matches cut off.
fn with_replacements(shown: &str, matches: &[Range<usize>], new: &[&str]) -> (String, Vec<Range<usize>>, Vec<Range<usize>>) {
    let (mut out, mut old_hl, mut new_hl) = (String::new(), Vec::new(), Vec::new());
    let mut pos = 0;
    for (m, new) in matches.iter().zip(new) {
        out.push_str(&shown[pos..m.start]);
        let at = out.len();
        out.push_str(&shown[m.clone()]);
        old_hl.push(at..out.len());
        let at = out.len();
        out.push_str(&new.replace("\r\n", "↵").replace('\n', "↵"));
        if at < out.len() {
            new_hl.push(at..out.len());
        }
        pos = m.end;
    }
    out.push_str(&shown[pos..]);
    (out, old_hl, new_hl)
}

fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else if what.ends_with("ch") { "es" } else { "s" })
}

/// What the last replacement did, shown until the next search.
struct Done {
    message: String,
    /// Empty once it was taken back.
    undo: Vec<NoteUndo>,
}

#[derive(Clone)]
enum Row {
    File { path: String, count: usize, collapsed: bool },
    Line { path: String, offset: usize, text: SharedString, hl: Vec<Range<usize>>, new: Vec<Range<usize>> },
}

pub struct SearchView {
    input: Entity<InputState>,
    vault: SharedVault,
    ws: WorkspaceHandle,
    query: String,
    options: SearchOptions,
    /// An invalid regular expression.
    error: Option<String>,
    hits: Vec<FileHit>,
    rows: Rc<Vec<Row>>,
    index_gen: u64,
    collapsed: HashSet<String>,
    ms: f64,
    scroll: UniformListScrollHandle,
    replacement: Entity<InputState>,
    /// Whether the field for the replacement is shown.
    replacing: bool,
    /// Why the search can't be replaced, while `replacing`.
    replace_error: Option<String>,
    done: Option<Done>,
    _subs: [Subscription; 2],
}

impl SearchView {
    fn new(vault: SharedVault, ws: WorkspaceHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search…  (\"phrase\" -not OR path: file: tag:)"));
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let q = input.read(cx).value().to_string();
                this.run(q, cx);
            }
        });
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("Replace with…"));
        let sub2 = cx.subscribe_in(&replacement, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.done = None;
                this.rebuild_rows(cx);
                cx.notify();
            }
        });
        Self { input, vault, ws, query: String::new(), options: SearchOptions::default(), error: None, hits: Vec::new(), rows: Rc::default(), index_gen: u64::MAX, collapsed: HashSet::new(), ms: 0.0, scroll: UniformListScrollHandle::new(), replacement, replacing: false, replace_error: None, done: None, _subs: [sub, sub2] }
    }

    fn set_query(&mut self, q: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |i, cx| i.set_value(q.clone(), window, cx));
        self.run(q, cx);
    }

    fn run(&mut self, q: String, cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        let v = self.vault.borrow();
        let found = parse_query_with(&q, &self.options).map(|e| v.index.search_with(&e, &self.options)).unwrap_or(Ok(Vec::new()));
        self.error = found.as_ref().err().cloned();
        self.hits = found.unwrap_or_default();
        self.index_gen = v.index.generation();
        drop(v);
        self.ms = t.elapsed().as_secs_f64() * 1000.0;
        if std::env::var_os("TEPHRA_SCRIPT").is_some() {
            println!("SEARCH {:?} files={} lines={} ms={:.1}", q, self.hits.len(), self.hits.iter().map(|h| h.lines.len()).sum::<usize>(), self.ms);
        }
        if q != self.query {
            self.done = None;
        }
        self.query = q;
        self.rebuild_rows(cx);
        cx.notify();
    }

    fn set_options(&mut self, o: SearchOptions, cx: &mut Context<Self>) {
        self.options = o;
        self.done = None;
        let q = self.query.clone();
        self.run(q, cx);
    }

    /// What replaces the matches of the current search; None while there is no search.
    fn replacer(&self, cx: &App) -> Option<Result<Replacer, String>> {
        let q = parse_query_with(&self.query, &self.options)?;
        Some(Replacer::for_query(&q, &self.replacement.read(cx).value(), &self.options))
    }

    fn set_replacing(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.replacing = on;
        let field = if on && !self.query.is_empty() { &self.replacement } else { &self.input };
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.rebuild_rows(cx);
        cx.notify();
    }

    /// Replaces the matches in `notes`, or in every note found. The notes' current text counts,
    /// which may be newer than the results.
    fn replace(&mut self, notes: Option<Vec<String>>, cx: &mut Context<Self>) {
        let Some(Ok(replacer)) = self.replacer(cx).filter(|_| self.replacing && self.error.is_none()) else { return };
        let notes = notes.unwrap_or_else(|| self.hits.iter().filter(|h| !h.lines.is_empty()).map(|h| h.path.clone()).collect());
        if notes.is_empty() {
            return;
        }
        let r = self.ws.edit_notes(&notes, &|_, text| Some(replacer.edits(text)), cx);
        let mut message = format!("Replaced {} in {}.", counted(r.count, "match"), counted(r.undo.len(), "note"));
        if !r.failed.is_empty() {
            message += &format!(" Could not change {}: {}.", counted(r.failed.len(), "note"), r.failed.join(", "));
        }
        self.finished(message, r.undo, cx);
    }

    fn undo_replace(&mut self, cx: &mut Context<Self>) {
        let Some(done) = self.done.take() else { return };
        let r = self.ws.undo_edits(&done.undo, cx);
        let mut message = format!("Restored {}.", counted(r.undo.len(), "note"));
        if !r.failed.is_empty() {
            message += &format!(" Not restored, because they changed since or can't be saved: {}.", r.failed.join(", "));
        }
        self.finished(message, Vec::new(), cx);
    }

    fn finished(&mut self, message: String, undo: Vec<NoteUndo>, cx: &mut Context<Self>) {
        if std::env::var_os("TEPHRA_SCRIPT").is_some() {
            println!("REPLACE {message}");
        }
        self.done = Some(Done { message, undo });
        self.refresh_if_stale(cx);
        cx.notify();
    }

    fn rebuild_rows(&mut self, cx: &App) {
        let replacer = self.replacer(cx).filter(|_| self.replacing);
        self.replace_error = replacer.as_ref().and_then(|r| r.as_ref().err().cloned());
        let replacer = replacer.and_then(Result::ok);
        let v = self.vault.borrow();
        let mut rows = Vec::new();
        for h in &self.hits {
            let collapsed = self.collapsed.contains(&h.path);
            rows.push(Row::File { path: h.path.clone(), count: h.lines.len(), collapsed });
            if collapsed {
                continue;
            }
            let Some(text) = v.index.text(&h.path) else { continue };
            let edits = replacer.as_ref().map(|r| r.edits(text)).unwrap_or_default();
            for l in &h.lines {
                let end = text[l.start..].find('\n').map_or(text.len(), |i| l.start + i);
                let edits = &edits[edits.partition_point(|(r, _)| r.start < l.start)..edits.partition_point(|(r, _)| r.start <= end)];
                let (shown, hl, new) = if edits.is_empty() {
                    let (shown, hl) = snippet(text, l.start, &l.ranges);
                    (shown, hl, Vec::new())
                } else {
                    let (ranges, new): (Vec<_>, Vec<_>) = edits.iter().map(|(r, t)| (r.clone(), t.as_str())).unzip();
                    let (shown, hl) = snippet(text, l.start, &ranges);
                    with_replacements(&shown, &hl, &new)
                };
                rows.push(Row::Line { path: h.path.clone(), offset: l.ranges[0].start, text: shown.into(), hl, new });
            }
        }
        self.rows = Rc::new(rows);
    }

    /// The index changed (a save, a file from Syncthing): search again.
    fn refresh_if_stale(&mut self, cx: &mut Context<Self>) {
        let generation = self.vault.borrow().index.generation();
        if generation != self.index_gen && !self.query.is_empty() {
            let q = self.query.clone();
            self.run(q, cx);
        }
    }
}

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let rows = self.rows.clone();
        let lines: usize = self.hits.iter().map(|h| h.lines.len()).sum();
        let summary = if let Some(e) = &self.error {
            e.clone()
        } else if self.query.trim().is_empty() {
            String::new()
        } else if self.hits.is_empty() {
            "No matches".into()
        } else {
            format!("{}, {}", counted(self.hits.len(), "file"), counted(lines, "line"))
        };
        let weak = cx.entity().downgrade();
        let ws = self.ws.clone();
        let mark = theme.warning.opacity(0.35);
        let added = theme.success.opacity(0.35);
        let replaceable = self.replacing && self.replace_error.is_none() && self.error.is_none() && lines > 0;
        let toggle = Button::new("search-replacing").ghost().xsmall().w(crate::ui::r(26.)).h(crate::ui::r(24.)).icon(Lucide::Replace).tooltip(crate::ui::tip("Replace", "search:replace", cx));
        let toggle = crate::ui::toggled(toggle, self.replacing, cx).on_click(cx.listener(|v, _, window, cx| v.set_replacing(!v.replacing, window, cx)));
        let replace_row = self.replacing.then(|| {
            let tip = match &self.replace_error {
                Some(e) => e.clone(),
                None if !replaceable => "Nothing to replace".into(),
                None => "Replace every match in all notes (Ctrl+Enter)".into(),
            };
            let all = Button::new("search-replace-all").ghost().small().h(crate::ui::r(30.)).label("Replace all").tooltip(tip).disabled(!replaceable);
            h_flex()
                .gap_1()
                .child(div().relative().flex_1().min_w_0().child(Input::new(&self.replacement).small().h(crate::ui::r(32.)).aria_label("Replace with")).children(crate::script::probe(|| "search-replacement".into(), cx)))
                .child(div().relative().flex_none().child(all.on_click(cx.listener(|v, _, _, cx| v.replace(None, cx)))).children(crate::script::probe(|| "search-replace-all".into(), cx)))
        });
        let done_row = self.done.as_ref().map(|d| {
            h_flex()
                .gap_1()
                .items_start()
                .text_xs()
                .child(div().flex_1().min_w_0().child(d.message.clone()))
                .when(!d.undo.is_empty(), |row| {
                    let undo = Button::new("search-undo").ghost().small().label("Undo").on_click(cx.listener(|v, _, _, cx| v.undo_replace(cx)));
                    row.child(div().relative().flex_none().child(undo).children(crate::script::probe(|| "search-undo".into(), cx)))
                })
        });
        let (fg, muted) = (theme.foreground, theme.muted_foreground);
        v_flex()
            .size_full()
            .gap_2()
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if let Some(o) = crate::ui::toggle_for_key(this.options, &ev.keystroke) {
                    cx.stop_propagation();
                    this.set_options(o, cx);
                } else if ev.keystroke.key == "enter" && ev.keystroke.modifiers.control && this.replacement.read(cx).focus_handle(cx).is_focused(window) {
                    cx.stop_propagation();
                    this.replace(None, cx);
                }
            }))
            .child(h_flex().gap_1().child(div().flex_1().min_w_0().child(Input::new(&self.input).small().h(crate::ui::r(32.)).aria_label("Search in all files").cleanable(true))).child(crate::ui::search_toggles("search-opt", self.options, cx, {
                let weak = cx.entity().downgrade();
                move |o, _, cx| {
                    let _ = weak.update(cx, |v, cx| v.set_options(o, cx));
                }
            })).child(div().relative().flex_none().child(toggle).children(crate::script::probe(|| "search-replacing".into(), cx))))
            .children(replace_row)
            .children(self.replace_error.clone().filter(|_| self.error.is_none()).map(|e| div().text_xs().text_color(muted).child(e)))
            .children(done_row)
            .when(!summary.is_empty(), |d| d.child(div().text_xs().text_color(if self.error.is_some() { theme.danger } else { muted }).child(summary)))
            .child(crate::touch::vertical_scroll_area())
            .child(
                uniform_list("search-results", rows.len(), move |range, _, cx| {
                    range
                        .map(|ix| {
                            let row = rows[ix].clone();
                            let ws = ws.clone();
                            let weak = weak.clone();
                            match row {
                                Row::File { path, count, collapsed } => {
                                    let name = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".md").to_string();
                                    let folder = path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
                                    let p2 = path.clone();
                                    let replace_here = (replaceable && count > 0).then(|| {
                                        let (weak, note, key) = (weak.clone(), path.clone(), path.clone());
                                        let b = Button::new(("sr-replace", ix)).ghost().xsmall().icon(Lucide::Replace).w(crate::ui::r(24.)).h(crate::ui::r(24.)).tooltip("Replace every match in this note");
                                        div()
                                            .relative()
                                            .flex_none()
                                            .child(b.on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                let _ = weak.update(cx, |v, cx| v.replace(Some(vec![note.clone()]), cx));
                                            }))
                                            .children(crate::script::probe(move || format!("search-replace:{key}"), cx))
                                    });
                                    h_flex()
                                        .id(("sr-file", ix))
                                        .w_full()
                                        .h(crate::ui::r(24.))
                                        .gap_1()
                                        .cursor_pointer()
                                        .text_sm()
                                        .child(
                                            div().id(("sr-fold", ix)).child(Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }).xsmall().text_color(muted)).on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                let p = p2.clone();
                                                let _ = weak.update(cx, |v, cx| {
                                                    if !v.collapsed.remove(&p) {
                                                        v.collapsed.insert(p);
                                                    }
                                                    v.rebuild_rows(cx);
                                                    cx.notify();
                                                });
                                            }),
                                        )
                                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(name))
                                        .child(div().flex_1().min_w_0().text_xs().text_color(muted).truncate().child(folder))
                                        .when(count > 0, |d| d.child(div().text_xs().text_color(muted).child(count.to_string())))
                                        .children(replace_here)
                                        .preview_on_hover(&ws, &path, "")
                                        .on_click(move |ev, window, cx| ws.open(&path, OpenAt::Keep, ev.modifiers().secondary(cx), window, cx))
                                        .into_any_element()
                                }
                                Row::Line { path, offset, text, hl, new } => div()
                                    .id(("sr-line", ix))
                                    .w_full()
                                    .h(crate::ui::r(24.))
                                    .pl(crate::ui::r(18.))
                                    .text_xs()
                                    .text_color(fg)
                                    .cursor_pointer()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(if new.is_empty() && !replaceable { highlighted(text, &hl, mark) } else { replaced(text, &hl, mark, &new, added) })
                                    .on_click(move |ev, window, cx| ws.open(&path, OpenAt::Offset(offset), ev.modifiers().secondary(cx), window, cx))
                                    .into_any_element(),
                            }
                        })
                        .collect()
                })
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0(),
            )
    }
}

/// Where a command puts the focus once the view is drawn.
#[derive(Clone, Copy)]
enum Focus {
    Search,
    Replace,
}

pub struct Search {
    manifest: PluginManifest,
}

impl Search {
    pub fn new() -> Self {
        Self {
            manifest: PluginManifest {
                id: "search",
                name: "Search",
                version: "0.1.0",
                description: "Words, phrases and filters across all notes.",
                group: PluginGroup::Finding,
                enabled_by_default: true,
                settings: vec![],
                code_languages: &[],
            },
        }
    }
}

impl Plugin for Search {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, _: &Map<String, Value>, reg: &mut Registrar) {
        let view: Rc<RefCell<Option<Entity<SearchView>>>> = Rc::default();
        let focus: Rc<Cell<Option<Focus>>> = Rc::default();
        for (id, name, hotkey, to) in [("open", "Search in all files", "ctrl-shift-f", Focus::Search), ("replace", "Search and replace in all files", "ctrl-shift-h", Focus::Replace)] {
            let f = focus.clone();
            reg.command(Command {
                id: id.into(),
                name: name.into(),
                hotkey: Some(hotkey.into()),
                run: Rc::new(move |a: &mut ActionCtx| {
                    // a one-line selection becomes the query, as in Obsidian
                    let sel = a.editor.as_ref().map(|e| {
                        let d = &e.read(a.cx).doc;
                        d.slice(d.selection().range())
                    });
                    let arg = sel.filter(|s| !s.trim().is_empty() && !s.contains('\n'));
                    if let Some(ws) = a.workspace() {
                        f.set(Some(to));
                        ws.show_view(VIEW, arg, a.cx);
                    }
                }),
            });
        }
        reg.sidebar_view(SidebarView {
            id: "search".into(),
            title: "Search".into(),
            icon: gpui_kit::assets::IconName::Search,
            side: Side::Left,
            tab: None,
            count: None,
            extra: false,
            render: Rc::new(move |v: &ViewCtx, window, cx| {
                let entity = view.borrow().clone();
                let entity = match entity {
                    Some(e) => e,
                    None => {
                        let vault = v.vault.clone();
                        let ws = v.workspace.clone();
                        let e = cx.new(|cx| SearchView::new(vault, ws, window, cx));
                        *view.borrow_mut() = Some(e.clone());
                        e
                    }
                };
                entity.update(cx, |s, cx| {
                    if let Some(q) = v.arg.clone() {
                        s.set_query(q, window, cx);
                    } else {
                        s.refresh_if_stale(cx);
                    }
                    match focus.take() {
                        Some(Focus::Search) => {
                            let h = s.input.read(cx).focus_handle(cx);
                            window.focus(&h, cx);
                        }
                        Some(Focus::Replace) => s.set_replacing(true, window, cx),
                        None => {}
                    }
                });
                entity.into_any_element()
            }),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{snippet, with_replacements};

    #[test]
    fn replacements_follow_their_match() {
        let (s, old, new) = with_replacements("a cat, a cat…", &[2..5, 9..12], &["dog", "x\ny", "cut off"]);
        assert_eq!(s, "a catdog, a catx↵y…");
        assert_eq!(old.iter().map(|r| &s[r.clone()]).collect::<Vec<_>>(), ["cat", "cat"]);
        assert_eq!(new.iter().map(|r| &s[r.clone()]).collect::<Vec<_>>(), ["dog", "x↵y"]);
        let (s, old, new) = with_replacements("a cat", &[2..5], &[""]);
        assert_eq!((s.as_str(), old.len(), new.len()), ("a cat", 1, 0));
    }

    #[test]
    fn snippets_keep_highlights_aligned() {
        let text = "intro\n    The sample algorithm is unique.\n";
        let start = 6;
        let m = text.find("sample").unwrap();
        let (s, hl) = snippet(text, start, &[m..m + 6]);
        assert_eq!(s, "The sample algorithm is unique.");
        assert_eq!(&s[hl[0].clone()], "sample");
        let long = format!("{}needle{}", "x".repeat(100), "y".repeat(300));
        let m = long.find("needle").unwrap();
        let (s, hl) = snippet(&long, 0, &[m..m + 6]);
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert_eq!(&s[hl[0].clone()], "needle");
    }
}
