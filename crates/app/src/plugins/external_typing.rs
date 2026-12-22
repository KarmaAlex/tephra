//! External plugins that take part in typing (`"typing": true` in the manifest).
//!
//! Such a plugin says once what it waits for: text before the caret, keys, places. The matching is
//! done here, natively, so a key that concerns no plugin never reaches WebAssembly. When a trigger
//! fires, the plugin gets the text around the caret and answers with edits. Its instance stays alive
//! in between, since setting one up (a JavaScript engine, the user's snippets) takes far longer
//! than a key may.
//!
//! An instance is started on a thread, and keys do what they do otherwise until it is there. One
//! that fails is thrown away with everything it remembered, and another is started. Its edits are
//! made only when it has finished, so a failure never leaves half of them in the note.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tephra_core::markdown::{parse_blocks, parse_inline, Block, BlockKind, Inline, InlineKind};
use tephra_core::{EditKind, Selection};
use tephra_plugin_api::{Before, Bounds, Edit, Event, Hit, Key, Output, Place, Reply, Request, Selected, Side, Status, Trigger, Typed, TypingRules, TypingSetup, Undo};

use super::api::*;
use super::external::{Instance, Limit, Wasm};
use crate::editor::api::{math_at, math_in};
use crate::editor::EditorApi;

/// For one key.
const KEY_LIMIT: Limit = Limit::Time(Duration::from_millis(100));
/// For setting up, on a thread, with the user's files.
const START_LIMIT: Limit = Limit::Time(Duration::from_secs(5));
/// A plugin that fails this often within [`FAILURES_IN`] is left alone until it is loaded again.
const MAX_FAILURES: usize = 3;
const FAILURES_IN: Duration = Duration::from_secs(60);
/// How often one key may make the plugin ask again.
const MAX_ROUNDS: usize = 32;
const MAX_FILE: u64 = 4 << 20;
/// Patterns look at the caret's line and the one before it, but no further back than this.
const WINDOW: usize = 4000;
/// Text before the window that `^`, `\b` and lookbehind can see.
const CONTEXT: usize = 64;

enum Matcher {
    Anything,
    Text(String),
    Regex(regex::Regex),
    /// Slower, but it can look around.
    Fancy(fancy_regex::Regex),
    /// A pattern neither of them accepts: the plugin tries it.
    Unchecked,
}

impl Matcher {
    fn new(before: Before) -> Self {
        match before {
            Before::Anything => Matcher::Anything,
            Before::Text(t) => Matcher::Text(t),
            Before::Pattern(p) => match regex::Regex::new(&p) {
                Ok(re) => Matcher::Regex(re),
                Err(_) => fancy_regex::Regex::new(&p).map_or(Matcher::Unchecked, Matcher::Fancy),
            },
        }
    }

    /// The match at the end of `text`, looked for from `from` on: its start and groups.
    #[allow(clippy::type_complexity)]
    fn find(&self, text: &str, from: usize) -> Option<(Option<usize>, Vec<Option<String>>)> {
        match self {
            Matcher::Anything | Matcher::Unchecked => Some((None, Vec::new())),
            Matcher::Text(t) => text.ends_with(t.as_str()).then(|| (Some(text.len() - t.len()), vec![Some(t.clone())])),
            Matcher::Regex(re) => {
                let c = re.captures_at(text, from)?;
                Some((Some(c.get(0)?.start()), c.iter().map(|g| g.map(|g| g.as_str().into())).collect()))
            }
            // an error is a pattern that takes too many steps
            Matcher::Fancy(re) => {
                let c = re.captures_from_pos(text, from).ok()??;
                Some((Some(c.get(0)?.start()), c.iter().map(|g| g.map(|g| g.as_str().into())).collect()))
            }
        }
    }
}

struct Rule {
    trigger: Trigger,
    matcher: Matcher,
}

struct Rules {
    rules: Vec<Rule>,
    preview: Option<Side>,
}

/// A plugin that is ready for the next key.
struct Live {
    instance: Instance,
    rules: Rules,
}

enum State {
    Starting,
    Ready(Box<Live>),
    Stopped,
}

struct Shared {
    state: State,
    status: Vec<Status>,
    failures: Vec<Instant>,
}

/// A plugin's part in typing.
pub struct Typing {
    wasm: Arc<Wasm>,
    vault: PathBuf,
    files: Vec<&'static str>,
    shared: Mutex<Shared>,
    /// The popup and the status tab have something else to show once an instance is there.
    refresher: Refresher,
}

/// A file of the vault, named by a setting.
fn read_file(vault: &Path, name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let path = std::fs::canonicalize(vault.join(name)).ok()?;
    let inside = path.starts_with(std::fs::canonicalize(vault).ok()?);
    let size = std::fs::metadata(&path).ok()?.len();
    (inside && size <= MAX_FILE).then(|| std::fs::read_to_string(path).ok()).flatten()
}

impl Typing {
    pub fn new(wasm: Arc<Wasm>, vault: &Path, files: &[&'static str], refresher: Refresher) -> Arc<Self> {
        let shared = Mutex::new(Shared { state: State::Starting, status: Vec::new(), failures: Vec::new() });
        let typing = Arc::new(Self { wasm, vault: vault.to_path_buf(), files: files.to_vec(), shared, refresher });
        typing.start();
        typing
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts an instance on a thread.
    fn start(self: &Arc<Self>) {
        let typing = self.clone();
        std::thread::spawn(move || {
            let started = typing.load();
            let mut shared = typing.lock();
            match started {
                Ok((live, status)) => {
                    for s in status.iter().filter(|s| s.error) {
                        eprintln!("{}: {}", typing.wasm.id(), s.text);
                    }
                    let problems = status.iter().filter(|s| s.error).count();
                    // the messages can quote the user's files, so only their number is logged
                    if problems > 0 {
                        log::warn!("plugin {}: {problems} problem(s) in its settings or files", typing.wasm.id());
                    }
                    shared.status = status;
                    shared.state = State::Ready(Box::new(live));
                }
                Err(e) => {
                    log::warn!("plugin {}: {e}", typing.wasm.id());
                    shared.status = vec![Status { text: format!("The plugin could not start: {e}."), error: true }];
                    shared.state = State::Stopped;
                }
            }
            drop(shared);
            typing.refresher.refresh();
        });
    }

    fn load(&self) -> Result<(Live, Vec<Status>), String> {
        let settings = self.wasm.settings().clone();
        let text = |key: &&'static str| Some((key.to_string(), read_file(&self.vault, settings.get(*key)?.as_str()?)?));
        let files = self.files.iter().filter_map(text).collect();
        let mut instance = self.wasm.start()?;
        let Output::TypingRules(TypingRules { triggers, formula_preview, status }) = instance.request(&Request::TypingRules(TypingSetup { settings, files }), START_LIMIT)? else {
            return Err("its answer is of the wrong kind".into());
        };
        let rules = triggers.into_iter().map(|mut trigger| Rule { matcher: Matcher::new(std::mem::take(&mut trigger.before)), trigger }).collect();
        Ok((Live { instance, rules: Rules { rules, preview: formula_preview } }, status))
    }

    /// Throws the instance away after a failure, and starts another unless it fails all the time.
    fn restart(self: &Arc<Self>, shared: &mut Shared, error: &str) {
        log::warn!("plugin {}: {error}", self.wasm.id());
        shared.failures.retain(|t| t.elapsed() < FAILURES_IN);
        shared.failures.push(Instant::now());
        if shared.failures.len() < MAX_FAILURES {
            shared.state = State::Starting;
            self.start();
        } else {
            log::warn!("plugin {}: stopped after {MAX_FAILURES} failures", self.wasm.id());
            shared.status.push(Status { text: format!("The plugin was stopped because it kept failing: {error}. Turn it off and on to try again."), error: true });
            shared.state = State::Stopped;
        }
    }

    /// Whether the plugin handled the key.
    fn key(self: &Arc<Self>, e: &mut EditorApi, key: Key) -> bool {
        let mut shared = self.lock();
        let mut event = Event::Key(key);
        let mut handled = false;
        for _ in 0..MAX_ROUNDS {
            let State::Ready(live) = &mut shared.state else { break };
            let Some(typed) = live.rules.ask(e, &event) else { break };
            let reply = match live.instance.request(&Request::Typed(typed.request), KEY_LIMIT) {
                Ok(Output::Typed(reply)) => reply,
                other => {
                    let error = other.err().unwrap_or_else(|| "its answer is of the wrong kind".into());
                    self.restart(&mut shared, &error);
                    break;
                }
            };
            let Some(Reply { edits, again, pass_on, problems }) = reply else { break };
            for p in problems {
                eprintln!("{}: {}", self.wasm.id(), p.message);
                log::warn!("plugin {}: definition {} failed", self.wasm.id(), p.definition);
            }
            for edit in edits {
                apply(e, typed.start, edit);
            }
            handled |= !pass_on;
            let Some(n) = again else { break };
            event = Event::Again(n);
        }
        handled
    }

    /// Waits until the plugin is ready, or has stopped.
    #[cfg(test)]
    pub fn wait(&self) -> bool {
        loop {
            match self.lock().state {
                State::Starting => {}
                State::Ready(_) => return true,
                State::Stopped => return false,
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[cfg(test)]
    pub fn status(&self) -> Vec<Status> {
        self.lock().status.clone()
    }
}

struct Asked {
    request: Typed,
    /// Where the request's text starts in the note.
    start: usize,
}

impl Rules {
    /// What to ask the plugin about this key; None: no trigger fires.
    fn ask(&self, e: &mut EditorApi, event: &Event) -> Option<Asked> {
        let selection = e.selection();
        let caret = selection.range().end;
        let key = match event {
            Event::Key(k) => Some(k),
            Event::Again(_) => None,
        };
        // the window, with some context before it
        let doc = e.doc();
        let line = doc.line_of(caret);
        let window = doc.clamp(doc.line_start(line.saturating_sub(1)).max(caret.saturating_sub(WINDOW)));
        let context = doc.clamp(window.saturating_sub(CONTEXT));
        let before = doc.slice(context..caret);
        let with_key = match key {
            Some(Key::Char(c)) => format!("{before}{c}"),
            _ => before.clone(),
        };
        let mut hits: Vec<Hit> = Vec::new();
        for (i, r) in self.rules.iter().enumerate() {
            let t = &r.trigger;
            let (text, wanted) = match &t.key {
                None => (&with_key, matches!(event, Event::Again(_) | Event::Key(Key::Char(_)))),
                Some(k) => (&before, key == Some(k)),
            };
            let selected = match t.selection {
                Selected::Nothing => selection.is_empty(),
                Selected::Something => !selection.is_empty(),
                Selected::Either => true,
            };
            if !wanted || !selected {
                continue;
            }
            if let Some((start, groups)) = r.matcher.find(text, window - context) {
                let start = start.map(|s| context + s);
                if start.is_none_or(|s| s <= caret) {
                    hits.push(Hit { trigger: i, start, groups });
                }
            }
        }
        if hits.is_empty() && key.is_some() {
            return None;
        }
        let text = e.text();
        let blocks = parse_blocks(&text);
        let at = locate(&text, &blocks, caret);
        let in_snippet = e.has_tabstops();
        hits.retain(|h| {
            let t = &self.rules[h.trigger].trigger;
            (t.in_snippet && in_snippet) || t.places.as_ref().is_none_or(|p| p.iter().any(|p| is_in(p, &at.place)))
        });
        if hits.is_empty() && key.is_some() {
            return None;
        }
        let whole = hits.iter().any(|h| self.rules[h.trigger].trigger.whole_note);
        let first = hits.iter().filter_map(|h| h.start).chain([window, selection.range().start]).min().unwrap_or(window);
        let part = if whole { 0..text.len() } else { around(&text, at.block.clone(), first) };
        let start = part.start;
        for h in &mut hits {
            h.start = h.start.map(|s| s - start);
        }
        let b = |b: Bounds| Bounds { inner_start: b.inner_start - start, inner_end: b.inner_end - start, outer_start: b.outer_start - start, outer_end: b.outer_end - start };
        let request = Typed {
            event: event.clone(),
            hits,
            start_utf16: text[..start].encode_utf16().count(),
            anchor: selection.anchor - start,
            head: selection.head - start,
            place: at.place,
            bounds: at.bounds.map(b),
            section: whole.then(|| section(&text, &blocks, caret)).map(|r| (r.start, r.end)),
            in_snippet,
            next_stop: e.tabstop_after(false).is_some(),
            previous_stop: e.tabstop_after(true).is_some(),
            local_time: chrono::Local::now().naive_local().and_utc().timestamp_millis() as f64,
            text: text[part].to_string(),
        };
        Some(Asked { request, start })
    }
}

/// Makes one of the plugin's edits. Positions that make no sense are moved into the note, as the
/// editor does with any.
fn apply(e: &mut EditorApi, start: usize, edit: Edit) {
    let at = |p: usize| p.saturating_add(start);
    match edit {
        Edit::Replace { start: a, end: b, text, undo } => {
            let kind = match undo {
                Undo::Typing => EditKind::Insert,
                Undo::Deleting => EditKind::Delete,
                Undo::Step => EditKind::Other,
            };
            e.replace(at(a)..at(b), &text, kind);
        }
        Edit::Snippet { start: a, end: b, text, stops } => {
            let ok = |r: &Range<usize>| text.get(r.clone()).is_some();
            let stops: Vec<_> = stops.into_iter().map(|s| (s.number, s.start..s.end)).filter(|(_, r)| ok(r)).collect();
            e.insert_snippet(at(a)..at(b).max(at(a)), &text, &stops, EditKind::Other);
        }
        Edit::Select { anchor, head } => e.set_selection(Selection::new(at(anchor), at(head))),
        Edit::NextStop => {
            e.next_tabstop(false);
        }
        Edit::PreviousStop => {
            e.next_tabstop(true);
        }
    }
}

struct Location {
    place: Place,
    /// Of the formula or code block.
    bounds: Option<Bounds>,
    block: Range<usize>,
}

fn block_at(blocks: &[Block], pos: usize) -> Option<usize> {
    blocks.iter().position(|b| b.range.start <= pos && pos <= b.range.end)
}

fn locate(text: &str, blocks: &[Block], pos: usize) -> Location {
    let Some(b) = block_at(blocks, pos).map(|i| &blocks[i]) else { return Location { place: Place::Text, bounds: None, block: pos..pos } };
    let block = b.range.clone();
    if let BlockKind::Code { lang, .. } = &b.kind {
        if b.content.start <= pos && pos <= b.content.end {
            let c = &b.content;
            let bounds = Bounds { inner_start: c.start, inner_end: c.end, outer_start: c.start, outer_end: c.end };
            return Location { place: Place::CodeBlock(Some(lang.clone())), bounds: Some(bounds), block };
        }
    }
    if let Some(m) = math_in(text, b, pos) {
        let place = if m.display { Place::DisplayFormula } else { Place::InlineFormula };
        let bounds = Bounds { inner_start: m.inner.start, inner_end: m.inner.end, outer_start: m.outer.start, outer_end: m.outer.end };
        return Location { place, bounds: Some(bounds), block };
    }
    fn in_code(n: &[Inline], pos: usize) -> bool {
        n.iter().any(|i| (i.kind == InlineKind::Code && i.range.start < pos && pos < i.range.end) || in_code(&i.children, pos))
    }
    let place = if in_code(&parse_inline(text, block.clone()), pos) { Place::InlineCode } else { Place::Text };
    Location { place, bounds: None, block }
}

/// Whether the caret, which is at `at`, is where a trigger wants it.
fn is_in(wanted: &Place, at: &Place) -> bool {
    match (wanted, at) {
        (Place::CodeBlock(None), Place::CodeBlock(_)) => true,
        (Place::CodeBlock(Some(a)), Place::CodeBlock(Some(b))) => a.eq_ignore_ascii_case(b),
        _ => wanted == at,
    }
}

/// The lines of a block with one more on either side, and at least the text from `from` on.
fn around(text: &str, block: Range<usize>, from: usize) -> Range<usize> {
    let line_start = |p: usize| text[..p].rfind('\n').map_or(0, |i| i + 1);
    let line_end = |p: usize| text[p..].find('\n').map_or(text.len(), |i| p + i);
    let start = line_start(line_start(block.start).saturating_sub(1)).min(line_start(from));
    let end = line_end(block.end);
    start..if end < text.len() { line_end(end + 1) } else { end }
}

/// The lines around `pos` that decide its Markdown syntax: from the paragraph, quote or whole list
/// it is in to the next blank line.
fn section(text: &str, blocks: &[Block], pos: usize) -> Range<usize> {
    let Some(at) = block_at(blocks, pos) else { return 0..text.len() };
    let blank = |i: usize| blocks[i].kind == BlockKind::Blank;
    // an indented block or a list item may belong to a list that starts further up
    let starts = |i: usize| {
        let b = &blocks[i];
        !blank(i) && (i == 0 || blank(i - 1)) && !matches!(b.kind, BlockKind::ListItem { .. }) && !text[b.range.clone()].starts_with([' ', '\t'])
    };
    let first = (0..=at).rev().find(|&i| starts(i)).unwrap_or(0);
    let last = (at..blocks.len()).find(|&i| blank(i)).unwrap_or(blocks.len() - 1);
    blocks[first].range.start..blocks[last].range.end.max(pos)
}

/// The inline formula the caret `head` is in, as Markdown that renders on its own (`\|` in a table
/// cell read as `|`, as the editor renders it), and its range in the note. None outside inline
/// formulas and in an empty one; formula blocks show a preview of their own.
fn inline_formula(text: &str, head: usize) -> Option<(String, Range<usize>)> {
    let m = math_at(text, head)?;
    if m.display {
        return None;
    }
    let mut tex = text[m.inner.clone()].to_string();
    if parse_blocks(text).iter().any(|b| b.kind == BlockKind::Table && b.range.start <= m.outer.start && m.outer.end <= b.range.end) {
        tex = tex.replace("\\|", "|");
    }
    let tex = tex.trim();
    (!tex.is_empty()).then(|| (format!("${tex}$"), m.outer))
}

impl EditorHook for Arc<Typing> {
    fn on_char(&self, e: &mut EditorApi, ch: &str) -> bool {
        self.key(e, Key::Char(ch.into()))
    }

    fn on_key(&self, e: &mut EditorApi, key: EditorKey) -> bool {
        let key = match key {
            EditorKey::Tab => Key::Tab,
            EditorKey::ShiftTab => Key::ShiftTab,
            EditorKey::Enter => Key::Enter,
            EditorKey::ShiftEnter => Key::ShiftEnter,
            EditorKey::Backspace => Key::Backspace,
        };
        self.key(e, key)
    }
}

impl CaretPopupProvider for Arc<Typing> {
    fn popup(&self, text: &str, head: usize) -> Option<CaretPopup> {
        let side = match &self.lock().state {
            State::Ready(live) => live.rules.preview?,
            _ => return None,
        };
        let (markdown, anchor) = inline_formula(text, head)?;
        // the formula is about to be edited: unfinished TeX falls back to MathJax
        crate::math::warm_mathjax();
        Some(CaretPopup { markdown, anchor, above: side == Side::Above })
    }
}

pub fn register(reg: &mut Registrar, wasm: &Arc<Wasm>, vault: &Path, files: &[&'static str]) {
    let typing = Typing::new(wasm.clone(), vault, files, reg.refresher());
    reg.editor_hook(Rc::new(typing.clone()));
    reg.caret_popup(Rc::new(typing.clone()));
    reg.settings_tab(SettingsTab {
        id: "status".into(),
        title: "Status".into(),
        render: Rc::new(move |_, cx| {
            use gpui_kit::component::ActiveTheme as _;
            use gpui_kit::{div, IntoElement as _, ParentElement as _, Styled as _};
            let line = |s: &Status| {
                let d = div().child(s.text.clone());
                if s.error { d.text_color(cx.theme().danger) } else { d }
            };
            div().flex().flex_col().gap_1().text_sm().children(typing.lock().status.iter().map(line)).into_any_element()
        }),
    });
}

#[cfg(test)]
#[path = "external_typing_tests.rs"]
mod tests;
