//! What external plugins say about a note's callouts, formulas and references. The app finds these
//! (`note_items.rs`) and draws them; the plugin names them and gives the rules.
//!
//! Typing rarely asks a plugin anything: labels are asked for again only when the items of a note
//! change, such as when a callout is added, and a callout's body only when its own text does.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tephra_plugin_api::environments::{fill, APPEARANCE, CHANGES, CUSTOM};
use tephra_plugin_api::{BodyRequest, Callout, CalloutRules, Item, Label, Line, Look, Output, Request};

use super::api::*;
use super::draw::hsla_of;
use super::external::Wasm;
use super::note_items::{items, NoteItem};
use super::set_lines;

/// Notes and callout bodies whose answers are kept.
const CACHED: usize = 64;

pub fn register(reg: &mut Registrar, wasm: &Arc<Wasm>, contents_panel: bool, environments: bool) {
    let rules = Rc::new(Rules { wasm: wasm.clone(), known: Default::default(), stock: Default::default(), notes: Default::default(), labels: Default::default(), bodies: Default::default() });
    reg.callout_renderer(rules.clone());
    reg.editor_hook(Rc::new(rules.clone()));
    reg.link_labeler(Rc::new(rules.clone()));
    reg.hover_policy(Rc::new(rules.clone()));
    if environments {
        reg.settings_pages(super::environments::pages(rules.clone()));
    }
    if contents_panel {
        reg.sidebar_view(contents_view(rules));
    }
}

/// A labelled item of a note.
struct Labelled {
    line: usize,
    end_line: usize,
    ids: Vec<String>,
    callout: bool,
    label: Label,
}

type Body = Rc<Result<Vec<Line>, (String, bool)>>;

pub(super) struct Rules {
    wasm: Arc<Wasm>,
    /// Asked for at the first callout that is drawn.
    known: std::cell::OnceCell<(CalloutRules, HashMap<String, usize>)>,
    /// The callouts without what people changed or added.
    stock: std::cell::OnceCell<Vec<Callout>>,
    /// By note, for its text and the vault index.
    notes: RefCell<HashMap<String, (u64, Rc<Vec<Labelled>>)>>,
    /// By the items of a note.
    labels: RefCell<HashMap<u64, Rc<Vec<Option<Label>>>>>,
    bodies: RefCell<HashMap<u64, Body>>,
}

fn keep<K: std::hash::Hash + Eq, V>(cache: &RefCell<HashMap<K, V>>, key: K, value: V) {
    let mut c = cache.borrow_mut();
    if c.len() >= CACHED {
        c.clear();
    }
    c.insert(key, value);
}

fn hash(f: impl FnOnce(&mut std::collections::hash_map::DefaultHasher)) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    f(&mut h);
    h.finish()
}

/// The title in a callout's header line, `> [!type|meta]- Title`.
fn title_of(header: &str) -> &str {
    header.split_once(']').map(|(_, t)| t.trim_start_matches(['-', '+']).trim()).unwrap_or_default()
}

/// Fills `{title}` and `{file}` in a reference. Without a title, what set it off goes too.
pub(super) fn finish(reference: &str, title: &str, path: &str) -> String {
    if !reference.contains('{') {
        return reference.to_string();
    }
    let reference = if title.is_empty() { reference.replace("({title})", "") } else { reference.to_string() };
    let file = path.rsplit('/').next().unwrap_or(path);
    let filled = fill(&reference, |word| match word {
        "title" => Some(title),
        "file" => Some(file.strip_suffix(".md").unwrap_or(file)),
        _ => None,
    });
    if title.is_empty() { filled.trim_end_matches([' ', '\u{b7}', ':', ',', '-', '\u{2013}', '\u{2014}']).to_string() } else { filled }
}

/// Block ids (and `\label`s) that links point at in `note`: from other notes (the index) and
/// from the note's own text as it is now.
fn referenced_ids(note: &NoteCtx) -> HashSet<String> {
    let mut ids = HashSet::new();
    let mut add = |target: &str| {
        if let Some(id) = target.split_once('#').and_then(|(_, sub)| sub.strip_prefix('^')) {
            ids.insert(id.trim().to_string());
        }
    };
    for b in note.index.backlinks(note.path) {
        if b.source != note.path {
            if let Some(l) = note.index.note(&b.source).and_then(|m| m.links.get(b.link)) {
                add(&l.target);
            }
        }
    }
    let mut rest = note.text;
    while let Some(i) = rest.find("[[") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("]]") else { break };
        let inner = after[..j].split('|').next().unwrap_or("");
        if let Some((p, _)) = inner.split_once('#') {
            if p.is_empty() || note.index.resolve(inner, note.path).as_deref() == Some(note.path) {
                add(inner);
            }
        }
        rest = &after[j + 2..];
    }
    ids
}

impl Rules {
    /// Asks the plugin; a failure is logged, and the note is shown without its say.
    fn ask(&self, request: &Request) -> Option<Output> {
        self.wasm.request(request).inspect_err(|e| log::warn!("plugin {}: {e}", self.wasm.id())).ok()
    }

    fn known(&self) -> &(CalloutRules, HashMap<String, usize>) {
        self.known.get_or_init(|| {
            let rules = match self.ask(&Request::CalloutRules { settings: self.wasm.settings().clone() }) {
                Some(Output::CalloutRules(r)) => r,
                _ => CalloutRules::default(),
            };
            let by_kind = rules.callouts.iter().enumerate().flat_map(|(i, c)| c.kinds.iter().map(move |k| (k.clone(), i))).collect();
            (rules, by_kind)
        })
    }

    fn callout(&self, kind: &str) -> Option<&Callout> {
        let (rules, by_kind) = self.known();
        rules.callouts.get(*by_kind.get(kind)?)
    }

    pub(super) fn id(&self) -> PluginId {
        self.wasm.id()
    }

    pub(super) fn settings(&self) -> &serde_json::Map<String, serde_json::Value> {
        self.wasm.settings()
    }

    pub(super) fn callouts(&self) -> &[Callout] {
        &self.known().0.callouts
    }

    /// The callouts that come with the plugin, as they are before anyone changes them.
    pub(super) fn stock(&self) -> &[Callout] {
        self.stock.get_or_init(|| {
            let mut settings = self.wasm.settings().clone();
            for key in [CUSTOM, CHANGES, APPEARANCE] {
                settings.remove(key);
            }
            match self.ask(&Request::CalloutRules { settings }) {
                Some(Output::CalloutRules(r)) => r.callouts,
                _ => Vec::new(),
            }
        })
    }

    /// The label of the last of `items`.
    pub(super) fn sample(&self, items: Vec<Item>) -> Option<Label> {
        let items: Vec<NoteItem> = items.into_iter().enumerate().map(|(line, item)| NoteItem { line, end_line: line, ids: Vec::new(), item }).collect();
        self.labels(&items).last().cloned().flatten()
    }

    fn labels(&self, items: &[NoteItem]) -> Rc<Vec<Option<Label>>> {
        if items.iter().all(|i| matches!(i.item, Item::Heading { .. })) {
            return Rc::default();
        }
        let key = hash(|h| {
            for i in items {
                match &i.item {
                    Item::Heading { level } => (0, level).hash(h),
                    Item::Callout { kind, parent } => (1, kind, parent).hash(h),
                    Item::Equation { tag, referenced } => (2, tag, referenced).hash(h),
                }
            }
        });
        if let Some(l) = self.labels.borrow().get(&key) {
            return l.clone();
        }
        let request = Request::Labels { items: items.iter().map(|i| i.item.clone()).collect(), settings: self.wasm.settings().clone() };
        let labels = Rc::new(match self.ask(&request) {
            Some(Output::Labels(l)) => l,
            _ => Vec::new(),
        });
        keep(&self.labels, key, labels.clone());
        labels
    }

    fn of_note(&self, note: &NoteCtx) -> Rc<Vec<Labelled>> {
        let key = hash(|h| (note.text, note.index.generation()).hash(h));
        if let Some((k, v)) = self.notes.borrow().get(note.path) {
            if *k == key {
                return v.clone();
            }
        }
        let items = items(note.text, || referenced_ids(note));
        let labels = self.labels(&items);
        let lines: Vec<&str> = if labels.iter().flatten().any(|l| l.reference.contains("{title}")) { note.text.lines().collect() } else { Vec::new() };
        let labelled = items.into_iter().zip(labels.iter()).filter_map(|(i, l)| {
            let callout = matches!(i.item, Item::Callout { .. });
            let l = l.as_ref()?;
            let title = lines.get(i.line).filter(|_| callout).map(|l| title_of(l)).unwrap_or_default();
            let label = Label { text: l.text.clone(), reference: finish(&l.reference, title, note.path) };
            Some(Labelled { line: i.line, end_line: i.end_line, ids: i.ids, callout, label })
        });
        let v: Rc<Vec<Labelled>> = Rc::new(labelled.collect());
        keep(&self.notes, note.path.to_string(), (key, v.clone()));
        v
    }

    /// Entries of the Contents panel: (depth, text, offset, is a labelled callout).
    fn contents(&self, note: &NoteCtx) -> Vec<(u8, String, usize, bool)> {
        use tephra_core::markdown::{parse_blocks, BlockKind};
        let text = note.text;
        let depth = self.known().0.contents_depth;
        let labelled = self.of_note(note);
        let mut callouts = labelled.iter().filter(|l| l.callout && !l.label.text.is_empty()).peekable();
        let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        let mut out = Vec::new();
        let mut level = 0u8;
        for b in parse_blocks(text) {
            match b.kind {
                BlockKind::Heading { level: l } => {
                    level = l;
                    if l <= depth {
                        out.push((l, text[b.content.clone()].trim().to_string(), b.range.start, false));
                    }
                }
                BlockKind::Quote => {
                    while let Some(c) = callouts.next_if(|c| starts.get(c.line).is_some_and(|s| *s < b.range.end)) {
                        let header = text[starts[c.line]..].lines().next().unwrap_or_default();
                        let title = title_of(header);
                        let shown = if title.is_empty() { c.label.text.clone() } else { format!("{} · {title}", c.label.text) };
                        out.push((level.saturating_add(1).min(7), shown, starts[c.line], true));
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn body(&self, kind: &str, meta: &str, body: &[String]) -> Option<Body> {
        if !self.callout(kind)?.draws_body {
            return None;
        }
        let key = hash(|h| (kind, meta, body).hash(h));
        if let Some(b) = self.bodies.borrow().get(&key) {
            return Some(b.clone());
        }
        let request = Request::CalloutBody(BodyRequest { kind: kind.into(), meta: meta.into(), body: body.join("\n"), settings: self.wasm.settings().clone() });
        let answer = Rc::new(match self.ask(&request) {
            Some(Output::Lines(l)) => Ok(l),
            Some(Output::Message { text, error }) => Err((text, error)),
            _ => Err((format!("The plugin \"{}\" could not draw this callout.", self.wasm.id()), true)),
        });
        keep(&self.bodies, key, answer.clone());
        Some(answer)
    }
}

impl CalloutRenderer for Rc<Rules> {
    fn numbers(&self, note: &NoteCtx) -> HashMap<usize, String> {
        self.of_note(note).iter().filter(|l| !l.label.text.is_empty()).map(|l| (l.line, l.label.text.clone())).collect()
    }

    fn render_body(&self, kind: &str, meta: &str, body: &[String], md: &MarkdownRenderer, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        Some(match &*self.body(kind, meta, body)? {
            Ok(lines) => set_lines::render(lines, md, window, cx),
            Err((text, error)) => {
                let theme = cx.theme();
                div().px_2().py_1p5().text_color(if *error { theme.danger } else { theme.muted_foreground }).child(text.clone()).into_any_element()
            }
        })
    }

    fn export_body(&self, kind: &str, meta: &str, body: &[String], md: &dyn Fn(&str) -> String) -> Option<String> {
        Some(match &*self.body(kind, meta, body)? {
            Ok(lines) => set_lines::to_typst(lines, md),
            Err((text, error)) => format!("#text(fill: c_.{})[{}]", if *error { "danger" } else { "muted" }, crate::export::typst::lit(text)),
        })
    }

    fn body_end(&self, kind: &str) -> Option<String> {
        self.callout(kind)?.end_mark.clone()
    }

    fn style(&self, kind: &str, _meta: &str, dark: bool) -> Option<CalloutStyle> {
        let c = self.callout(kind)?;
        let look = match c.look {
            Look::Badge => CalloutLook::Badge,
            Look::Soft => CalloutLook::Soft,
            Look::Rules => CalloutLook::Rules,
            Look::CaptionBelow => CalloutLook::Caption { below: true },
            Look::CaptionAbove => CalloutLook::Caption { below: false },
        };
        Some(CalloutStyle { color: hsla_of(if dark { &c.dark } else { &c.light }), look, icon: None, label: Some(c.name.clone()) })
    }
}

/// `[[#^id]]` / `[[Note#^id]]` pointing at a labelled callout or formula shows its short label
/// ("lem 1.1", "eq:1.3"); `id` may also be a formula's `\label`.
impl LinkLabeler for Rc<Rules> {
    fn label(&self, target: &NoteCtx, sub: &str) -> Option<String> {
        let id = sub.strip_prefix('^')?;
        let numbers = self.of_note(target);
        if let Some(n) = numbers.iter().find(|n| n.ids.iter().any(|i| i == id)) {
            return Some(n.label.reference.clone());
        }
        let (line, text) = target.text.lines().enumerate().find(|(_, l)| {
            let l = l.trim_end();
            l.ends_with(&format!("^{id}")) && l[..l.len() - id.len() - 1].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '>')
        })?;
        // an id on its own line after a quote (no `>`) names the whole outer callout (a figure,
        // not its last subfigure); inside a quote, the innermost one
        if text.trim_start().starts_with('>') {
            numbers.iter().filter(|n| n.line <= line && line <= n.end_line).max_by_key(|n| n.line).map(|n| n.label.reference.clone())
        } else {
            numbers.iter().filter(|n| n.line <= line && line <= n.end_line).min_by_key(|n| n.line).map(|n| n.label.reference.clone())
        }
    }
}

impl HoverPolicy for Rc<Rules> {
    fn wants(&self, target: &str, source: HoverSource, _ctrl: bool) -> bool {
        target.contains("#^") && source != HoverSource::Sidebar && self.known().0.preview_references
    }
}

fn contents_view(rules: Rc<Rules>) -> SidebarView {
    SidebarView {
        id: "contents".into(),
        title: "Contents".into(),
        icon: gpui_kit::assets::IconName::ListOrdered,
        side: Side::Right,
        tab: Some("Contents"),
        count: None,
        extra: false,
        render: Rc::new(move |v, _window, cx| {
            let Some(editor) = v.editor.clone() else { return div().text_sm().child("No note open").into_any_element() };
            let text = editor.read(cx).doc.text();
            let path = v.active_note.clone().unwrap_or_default();
            let entries = rules.contents(&NoteCtx { path: &path, text: &text, index: &v.vault.borrow().index });
            let muted = cx.theme().muted_foreground;
            let rows: Vec<AnyElement> = entries
                .into_iter()
                .enumerate()
                .map(|(i, (d, label, off, env))| {
                    let editor = editor.clone();
                    div()
                        .id(("toc", i))
                        .pl(crate::ui::r(12. * d.saturating_sub(1) as f32))
                        .py_0p5()
                        .text_sm()
                        .cursor_pointer()
                        .when(env, |e| e.text_color(muted).text_xs())
                        .when(!env && d <= 2, |e| e.font_weight(FontWeight::SEMIBOLD))
                        .child(label)
                        .on_click(move |_, window, cx| {
                            editor.update(cx, |e, cx| {
                                window.focus(&e.focus, cx);
                                e.set_selection(tephra_core::Selection::caret(off), false, cx);
                            });
                        })
                        .into_any_element()
                })
                .collect();
            div().id("contents").flex().flex_col().size_full().overflow_y_scroll().restrict_scroll_to_axis().children(rows).into_any_element()
        }),
    }
}

// ---- the contents block -------------------------------------------------------------------

/// (level, text, offset) of the headings a contents block lists.
fn toc_entries(text: &str, depth: u8) -> Vec<(u8, String, usize)> {
    use tephra_core::markdown::{parse_blocks, BlockKind};
    parse_blocks(text)
        .into_iter()
        .filter_map(|b| match b.kind {
            BlockKind::Heading { level } if (2..=depth).contains(&level) => Some((level, text[b.content.clone()].trim().to_string(), b.range.start)),
            _ => None,
        })
        .collect()
}

/// The note's headings as links.
pub fn render_contents(title: &str, depth: u8, md: &MarkdownRenderer, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let title = div().text_sm().font_weight(FontWeight::BOLD).pb_1().child(title.to_string());
    let Some((path, text)) = md.note() else { return div().child(title).into_any_element() };
    let path = path.to_string();
    let rows = toc_entries(text, depth).into_iter().enumerate().map(|(i, (level, label, off))| {
        let path = path.clone();
        div()
            .id(("toc-row", i))
            .pl(crate::ui::r(16. * (level - 2) as f32))
            .py_0p5()
            .text_sm()
            .text_color(theme.link)
            .cursor_pointer()
            .child(label)
            // mouse down, not click: a click on the block would first reveal its source
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                if let Some(ws) = WorkspaceHandle::current(cx) {
                    ws.open(&path, OpenAt::Offset(off), false, window, cx);
                }
            })
    });
    div().flex().flex_col().px_3().py_2().border_l_2().border_color(theme.border).child(title).children(rows).into_any_element()
}

/// The contents as the editor draws them (a bar at the left, the title, the headings in the link
/// colour, indented per level), plus page numbers and links, as befits a PDF.
pub fn contents_to_typst(title: &str, depth: u8) -> String {
    format!(
        "#block(width: 100%, stroke: (left: 2 * u_ + c_.hr), inset: (x: 12 * u_, y: 8 * u_), {{\n\
         set text(size: 14 * u_)\n\
         show outline.entry: it => if it.level < 2 {{ }} else {{ pad(left: 16 * u_ * (it.level - 2), y: 2 * u_, link(it.element.location(), text(fill: c_.link, it.body()) + h(1fr) + text(fill: c_.muted, it.page()))) }}\n\
         pad(bottom: 4 * u_, text(weight: 700)[{}])\n\
         outline(title: none, depth: {depth})\n}})",
        crate::export::typst::lit(title)
    )
}

// ---- typing assistance: closing statements ------------------------------------------------

/// The quote prefix of a line (`> `, `> > `, with its indent) and the rest of the line.
fn quote_prefix(line: &str) -> (&str, &str) {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let mut q = indent;
    while line[q..].starts_with('>') {
        q += 1;
        if line[q..].starts_with([' ', '\t']) {
            q += 1;
        }
    }
    (&line[..q], &line[q..])
}

/// The name of the command a line starts with.
fn command(body: &str) -> Option<&str> {
    let rest = body.strip_prefix('\\')?;
    Some(&rest[..rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len())]).filter(|c| !c.is_empty())
}

/// The closing statement of an opening command (`\IF{…}` → `\ENDIF`…), when the line starts with it.
fn closer_of<'a>(body: &str, closers: &'a [(String, String)]) -> Option<&'a str> {
    let c = command(body)?;
    closers.iter().find(|(open, _)| open.eq_ignore_ascii_case(c)).map(|(_, close)| close.as_str())
}

/// Braces balance on the line (`\{`/`\}` escaped), as far as the opener is complete.
fn balanced_braces(s: &str) -> bool {
    let b = s.as_bytes();
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate() {
        if (c == b'{' || c == b'}') && (i == 0 || b[i - 1] != b'\\') {
            depth += if c == b'{' { 1 } else { -1 };
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

/// The type of the callout whose body `line` is in: scanning up through the quote, the enclosing
/// callout header at the same depth decides.
fn callout_around(text: &str, line: usize) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let cur = lines.get(line)?;
    let (cur_prefix, _) = quote_prefix(cur.trim_end_matches('\r'));
    let cur_depth = cur_prefix.matches('>').count();
    if cur_depth == 0 {
        return None;
    }
    let mut j = line;
    while j > 0 {
        j -= 1;
        let (p, body) = quote_prefix(lines[j].trim_end_matches('\r'));
        let d = p.matches('>').count();
        if d < cur_depth {
            return None; // the quote block ended
        }
        if d == cur_depth {
            let b = body.trim_start();
            if b.starts_with("[!") {
                let kind = b[2..].split([']', '|']).next().unwrap_or("");
                return Some(kind.trim().to_lowercase());
            }
        }
    }
    None
}

/// Whether the opener on `line` already has its closing statement: across its callout (the
/// quoted lines around it at the same depth), openers and closers of its kind balance. Going
/// back to an existing `\IF{…}` to add a statement then inserts no second `\ENDIF`, while a new
/// loop nested in another of the same kind still gets its own closer.
fn already_closed(text: &str, line: usize, closer: &str, closers: &[(String, String)]) -> bool {
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(cur) = lines.get(line) else { return false };
    let depth_of = |l: &str| quote_prefix(l.trim_end_matches('\r')).0.matches('>').count();
    let depth = depth_of(cur);
    let mut first = line;
    while first > 0 && depth_of(lines[first - 1]) >= depth {
        first -= 1;
    }
    let mut last = line;
    while last + 1 < lines.len() && depth_of(lines[last + 1]) >= depth {
        last += 1;
    }
    let name = |s: &str| s.strip_prefix('\\').map(|r| r.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_uppercase());
    let closer_name = name(closer);
    let mut balance = 0isize;
    for l in &lines[first..=last] {
        let (p, body) = quote_prefix(l.trim_end_matches('\r'));
        if p.matches('>').count() != depth {
            continue; // a nested quote has its own statements
        }
        let body = body.trim_start();
        if closer_of(body, closers) == Some(closer) {
            balance += 1;
        } else if name(body).is_some() && name(body) == closer_name {
            balance -= 1;
        }
    }
    balance <= 0
}

/// Enter at the end of an opening line (`\IF{…}`) inside a callout whose rules have closing
/// statements: the closing one is put on its own quoted line below, and the caret moves to the
/// blank quoted line between them. The `>` prefix continues on every new line, as the core's
/// Enter does.
impl EditorHook for Rc<Rules> {
    fn on_key(&self, e: &mut crate::editor::EditorApi, key: EditorKey) -> bool {
        if key != EditorKey::Enter {
            return false;
        }
        let sel = e.selection();
        if !sel.is_empty() {
            return false;
        }
        let caret = sel.head;
        let doc = e.doc();
        let line = doc.line_of(caret);
        let ls = doc.line_start(line);
        let lt = doc.line_text(line);
        if !lt[caret - ls..].trim().is_empty() {
            return false; // caret not at the end of the line
        }
        let (prefix, rest) = quote_prefix(&lt);
        if prefix.is_empty() {
            return false; // not in a quote
        }
        if !rest.trim_start().starts_with('\\') || !balanced_braces(rest) {
            return false; // not a command, or its arguments are not complete yet
        }
        let text = e.text();
        let Some(callout) = callout_around(&text, line).and_then(|k| self.callout(&k)) else { return false };
        let Some(closer) = closer_of(rest.trim_start(), &callout.closers) else { return false };
        if already_closed(&text, line, closer, &callout.closers) {
            return false; // an opener that has its closer below just gets a new line, like any other
        }
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut p = prefix.to_string();
        if !p.ends_with([' ', '\t']) {
            p.push(' ');
        }
        let insert = format!("{nl}{p}{nl}{p}{closer}");
        e.replace(caret..caret, &insert, tephra_core::EditKind::Other);
        e.set_caret(caret + nl.len() + p.len());
        true
    }
}


#[cfg(test)]
mod tests {
    use super::{callout_around, items, Rc, Rules, Wasm};
    use std::path::Path;

    /// The Academic Notes plugin built by `make plugins`; None when it isn't there.
    fn academic(settings: serde_json::Value) -> Option<Rc<Rules>> {
        let wasm = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release/plugins/academic-notes/plugin.wasm");
        if !wasm.is_file() {
            eprintln!("skipped: run `make plugins` first");
            return None;
        }
        let wasm = Wasm::new("academic-notes", wasm, settings.as_object().unwrap().clone());
        Some(Rc::new(Rules { wasm: wasm.into(), known: Default::default(), stock: Default::default(), notes: Default::default(), labels: Default::default(), bodies: Default::default() }))
    }

    #[test]
    fn a_plugin_labels_a_note() {
        let Some(r) = academic(serde_json::json!({"figureFormat": "Fig. {number}"})) else { return };
        let labels = |t: &str| -> Vec<(String, String)> { r.labels(&items(t, Default::default)).iter().flatten().map(|l| (l.text.clone(), l.reference.clone())).collect() };
        let note = "## S\n> [!lemma]\n> x\n\n> [!figure] f\n> y\n";
        assert_eq!(labels(note), [("Lemma 1.1".into(), "lem 1.1".into()), ("Figure 1.1".into(), "Fig. 1.1".into())]);
        assert_eq!(r.callout("thm").unwrap().name, "Theorem");
        assert!(r.callout("note").is_none());
        // typing in a paragraph asks nothing: the items are the same
        labels(&format!("text\n\n{note}"));
        assert_eq!(r.labels.borrow().len(), 1);
    }

    #[test]
    fn references_take_the_title_and_the_file() {
        let f = |r: &str, title: &str| super::finish(r, title, "maths/Limits.md");
        assert_eq!(f("thm 1.2", "Bound"), "thm 1.2");
        assert_eq!(f("{title}, {file} 1 {x}", "Bound"), "Bound, Limits 1 {x}");
        assert_eq!((f("pf \u{b7} {title}", ""), f("thm 1 ({title})", ""), f("pf \u{b7} {title}", "Of it")), ("pf".into(), "thm 1".into(), "pf \u{b7} Of it".into()));
    }

    #[test]
    fn closing_statements() {
        let t = "> [!alg] A\n> \\IF{x}\n> > [!note]\n> > y\n\nz";
        assert_eq!([1, 3, 5].map(|l| callout_around(t, l)), [Some("alg".into()), Some("note".into()), None]);
        let closers = [("IF".to_string(), "\\ENDIF".to_string())];
        assert!(!super::already_closed(t, 1, "\\ENDIF", &closers));
        assert!(super::already_closed("> \\if{x}\n> \\ENDIF", 0, "\\ENDIF", &closers));
    }

    #[test]
    #[ignore = "a measurement"]
    fn times() {
        let Some(r) = academic(serde_json::json!({})) else { return };
        let time = |what: &str, f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            f();
            println!("{what}: {:?}", t.elapsed());
        };
        time("first callout (compiles the plugin)", &mut || assert!(r.callout("thm").is_some()));
        let note: String = (0..100).map(|i| format!("## S{i}\n> [!thm] t\n> x\n\n> [!pf]\n> y\n\n$$ a $$\n^e{i}\n\ntext text\n\n")).collect();
        time("items of a note with 400", &mut || drop(items(&note, Default::default)));
        let all = items(&note, Default::default);
        time("their labels, structure changed", &mut || drop(r.labels(&all)));
        time("their labels, text changed", &mut || drop(r.labels(&all)));
        let body: Vec<String> = (0..40).map(|i| format!("\\STATE $x_{i} \\gets 1$ \\COMMENT{{c}}")).collect();
        time("40 lines of pseudocode", &mut || drop(r.body("alg", "", &body)));
    }
}
