//! Formatting controls (replace the community plugin "Editing Toolbar"): a popup beside selected
//! text, an optional toolbar above the note, and an Insert button on empty lines. The toolbar's
//! layout starts as the one saved by the Obsidian plugin
//! (`.obsidian/plugins/editing-toolbar/data.json`, `menuCommands`; read, never written), with
//! the same command ids, so buttons, submenus and dropdowns come out as you arranged them.
//! You change it in Settings → Editing toolbar; that copy is saved in
//! `.tephra/plugins/editing-toolbar.json`.
//! Every action is also a command (palette, hotkeys: Ctrl+B / Ctrl+I / Ctrl+K as in Obsidian).
//! The colour buttons have a picker next to them; the colour you pick is applied and becomes
//! the button's colour.

mod bar;
pub mod layout;
mod layout_ui;
pub mod ops;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use tephra_core::EditKind;
use serde_json::{Map, Value};

use self::layout::Item;
use self::ops::{Change, ColorKind, List};
use super::api::*;
use super::PluginHost;

pub const ID: &str = "editing-toolbar";

/// What an action does.
#[derive(Clone)]
enum Op {
    Wrap(&'static str, &'static str),
    /// Colour the selection with the button's current colour (again: remove it).
    Color(ColorKind),
    RemoveColor(ColorKind),
    Paragraph,
    Heading(usize),
    List(List),
    Checklist,
    CycleList,
    Indent,
    Outdent,
    Quote,
    Block(&'static str, &'static str),
    InsertLine(&'static str),
    Link(&'static str),
    Swap(i32),
    Clear,
    Lines(&'static str),
    PlainText,
    Editor(&'static str),
    AttachFile,
    /// Only the current note; `true` also full screen.
    FocusMode(bool),
    /// Another plugin's command.
    Command(&'static str),
}

/// Commands of other plugins the bars can hold. They show while those plugins are on.
pub(self) const BORROWED: &[(&str, &str)] = &[("templates:insert-template", "Insert template…"), ("note-composer:extract-selection", "Extract to a new note…")];

/// (id without the `editing-toolbar:` prefix, name, default hotkey, op). Ids are the plugin's
/// (the two "remove colour" commands are ours).
fn table() -> Vec<(&'static str, &'static str, Option<&'static str>, Op)> {
    vec![
        ("editor-undo", "Undo", None, Op::Editor("undo")),
        ("editor-redo", "Redo", None, Op::Editor("redo")),
        ("editor-copy", "Copy", None, Op::Editor("copy")),
        ("editor-cut", "Cut", None, Op::Editor("cut")),
        ("editor-paste", "Paste", None, Op::Editor("paste")),
        ("format-eraser", "Clear formatting", None, Op::Clear),
        ("header0-text", "Paragraph", None, Op::Paragraph),
        ("header1-text", "Heading 1", None, Op::Heading(1)),
        ("header2-text", "Heading 2", None, Op::Heading(2)),
        ("header3-text", "Heading 3", None, Op::Heading(3)),
        ("header4-text", "Heading 4", None, Op::Heading(4)),
        ("header5-text", "Heading 5", None, Op::Heading(5)),
        ("header6-text", "Heading 6", None, Op::Heading(6)),
        ("toggle-bold", "Bold", Some("ctrl-b"), Op::Wrap("**", "**")),
        ("toggle-italics", "Italic", Some("ctrl-i"), Op::Wrap("*", "*")),
        ("toggle-strikethrough", "Strikethrough", None, Op::Wrap("~~", "~~")),
        ("underline", "Underline", None, Op::Wrap("<u>", "</u>")),
        ("toggle-highlight", "Highlight", None, Op::Wrap("==", "==")),
        ("superscript", "Superscript", None, Op::Wrap("<sup>", "</sup>")),
        ("subscript", "Subscript", None, Op::Wrap("<sub>", "</sub>")),
        ("editor:toggle-code", "Inline code", None, Op::Wrap("`", "`")),
        ("toggle-inline-math", "Inline maths", None, Op::Wrap("$", "$")),
        ("get-plain-text", "Copy as plain text", None, Op::PlainText),
        ("insert-blank-lines", "Insert blank lines", None, Op::Lines("insert-blank-lines")),
        ("remove-blank-lines", "Remove blank lines", None, Op::Lines("remove-blank-lines")),
        ("split-lines", "Split lines at sentences", None, Op::Lines("split-lines")),
        ("merge-lines", "Merge lines", None, Op::Lines("merge-lines")),
        ("dedupe-lines", "Remove duplicate lines", None, Op::Lines("dedupe-lines")),
        ("number-lines", "Number lines", None, Op::Lines("number-lines")),
        ("remove-whitespace-trim", "Trim line ends", None, Op::Lines("remove-whitespace-trim")),
        ("remove-whitespace-compress", "Shrink extra spaces", None, Op::Lines("remove-whitespace-compress")),
        ("remove-whitespace-all", "Remove all whitespace", None, Op::Lines("remove-whitespace-all")),
        ("list-to-table", "List to table", None, Op::Lines("list-to-table")),
        ("table-to-list", "Table to list", None, Op::Lines("table-to-list")),
        ("editor:swap-line-down", "Move line down", None, Op::Swap(1)),
        ("editor:swap-line-up", "Move line up", None, Op::Swap(-1)),
        ("editor:attach-file", "Attach file", None, Op::AttachFile),
        ("editor:insert-table", "Insert table", None, Op::InsertLine("\n| Column 1 | Column 2 |\n| --- | --- |\n|  |  |\n")),
        ("editor:cycle-list-checklist", "Cycle list / checklist", None, Op::CycleList),
        ("editor:toggle-blockquote", "Blockquote", None, Op::Quote),
        ("insert-callout", "Insert callout", None, Op::Block("> [!note]", "")),
        ("codeblock", "Code block", None, Op::Block("```", "```")),
        ("editor:insert-wikilink", "Insert wikilink", None, Op::Link("wikilink")),
        ("editor:insert-embed", "Insert embed", None, Op::Link("embed")),
        ("insert-link", "Insert link", Some("ctrl-k"), Op::Link("md")),
        ("hrline", "Horizontal divider", None, Op::InsertLine("\n---\n")),
        ("editor:insert-mathblock", "Maths block", None, Op::Block("$$", "$$")),
        ("editor:toggle-checklist-status", "Toggle checklist status", Some("ctrl-l"), Op::Checklist),
        ("toggle-numbered-list", "Numbered list", None, Op::List(List::Numbered)),
        ("toggle-bullet-list", "Bullet list", None, Op::List(List::Bullet)),
        ("undent-list", "Unindent list", None, Op::Outdent),
        ("indent-list", "Indent list", None, Op::Indent),
        ("justify", "Justify", None, Op::Wrap("<p align=\"justify\">", "</p>")),
        ("left", "Align left", None, Op::Wrap("<p align=\"left\">", "</p>")),
        ("center", "Centre", None, Op::Wrap("<center>", "</center>")),
        ("right", "Align right", None, Op::Wrap("<p align=\"right\">", "</p>")),
        ("change-font-color", "Text colour", None, Op::Color(ColorKind::Font)),
        ("change-background-color", "Background colour", None, Op::Color(ColorKind::Background)),
        ("remove-font-color", "Remove text colour", None, Op::RemoveColor(ColorKind::Font)),
        ("remove-background-color", "Remove background colour", None, Op::RemoveColor(ColorKind::Background)),
        ("fullscreen-focus", "Fullscreen focus mode", None, Op::FocusMode(true)),
        ("workplace-fullscreen-focus", "Focus mode", None, Op::FocusMode(false)),
    ]
}

/// Where the layout editor lists a command.
fn category(id: &str) -> &'static str {
    match id {
        "toggle-bold" | "toggle-italics" | "toggle-strikethrough" | "underline" | "toggle-highlight" | "superscript" | "subscript" | "editor:toggle-code" | "toggle-inline-math" | "format-eraser" | "change-font-color"
        | "change-background-color" | "remove-font-color" | "remove-background-color" => "Text",
        "toggle-numbered-list" | "toggle-bullet-list" | "editor:toggle-checklist-status" | "editor:cycle-list-checklist" | "indent-list" | "undent-list" | "editor:toggle-blockquote" | "insert-callout" | "codeblock"
        | "editor:insert-mathblock" | "editor:insert-table" | "hrline" => "Lists and blocks",
        id if id.starts_with("header") => "Lists and blocks",
        "editor-undo" | "editor-redo" | "editor-copy" | "editor-cut" | "editor-paste" | "justify" | "left" | "center" | "right" | "fullscreen-focus" | "workplace-fullscreen-focus" => "Editing, alignment and view",
        _ => "Links and text tools",
    }
}

const CATEGORIES: &[&str] = &["Text", "Lists and blocks", "Links and text tools", "Editing, alignment and view"];

type Ops = HashMap<&'static str, (&'static str, Op)>;

fn ops_map() -> Ops {
    table().into_iter().map(|(id, name, _, op)| (id, (name, op))).chain(BORROWED.iter().map(|(id, name)| (*id, (*name, Op::Command(id))))).collect()
}

/// Whether the bars can show the command `id`: it is one of ours, or its plugin is on.
fn available(ops: &Ops, id: &str, cx: &App) -> bool {
    match ops.get(id) {
        Some((_, Op::Command(c))) => cx.try_global::<PluginHost>().is_some_and(|h| h.reg.commands.iter().any(|(_, x)| x.id == *c)),
        found => found.is_some(),
    }
}

/// The setting holding the colour a colour button applies.
fn color_key(k: ColorKind) -> &'static str {
    match k {
        ColorKind::Font => "cMenuFontColor",
        ColorKind::Background => "cMenuBackgroundColor",
    }
}

fn recent_key(k: ColorKind) -> &'static str {
    match k {
        ColorKind::Font => "recentFontColors",
        ColorKind::Background => "recentBackgroundColors",
    }
}

fn custom_key(k: ColorKind) -> &'static str {
    match k {
        ColorKind::Font => "customFontColors",
        ColorKind::Background => "customBackgroundColors",
    }
}

/// The colour the button applies now: the last one picked, at first your Editing Toolbar's.
fn current_color(cx: &App, k: ColorKind) -> String {
    let d = match k {
        ColorKind::Font => "#ff0000",
        ColorKind::Background => "#d3f8b6",
    };
    cx.try_global::<PluginHost>().and_then(|h| h.setting(ID, color_key(k)).as_str().map(String::from)).filter(|c| !c.trim().is_empty()).unwrap_or(d.into())
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

/// `#rrggbb`, or `#rrggbbaa` when not opaque (as the Editing Toolbar writes colours).
pub fn hex(c: Hsla) -> String {
    let r = Rgba::from(c);
    let b = |x: f32| (x.clamp(0., 1.) * 255.).round() as u8;
    if r.a >= 0.998 {
        format!("#{:02x}{:02x}{:02x}", b(r.r), b(r.g), b(r.b))
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", b(r.r), b(r.g), b(r.b), b(r.a))
    }
}

/// A colour was picked: it becomes the button's colour (saved, with the recent colours the
/// picker offers first). The text only changes when the button itself is clicked.
fn pick_color(k: ColorKind, c: String, window: &mut Window, cx: &mut App) {
    let mut recent = cx.try_global::<PluginHost>().map(|h| strings(&h.setting(ID, recent_key(k)))).unwrap_or_default();
    recent.retain(|x| !x.eq_ignore_ascii_case(&c));
    recent.insert(0, c.clone());
    recent.truncate(7);
    PluginHost::store_settings(cx, ID, vec![(color_key(k), Value::from(c)), (recent_key(k), Value::from(recent))]);
    let editor = WorkspaceHandle::current(cx).and_then(|w| w.active_editor(cx));
    focus_editor(&mut ActionCtx { window, cx, editor });
}

/// The menus beside the colour buttons, kept for the window's life: one per colour and per bar,
/// because the toolbar and the popup can be on screen together.
struct Pickers {
    all: Vec<((ColorKind, bool), ColorMenu)>,
    _subs: Vec<Subscription>,
}
impl Global for Pickers {}

#[derive(Clone)]
struct ColorMenu {
    /// "Custom colour".
    picker: Entity<ColorPickerState>,
    open: Rc<Cell<bool>>,
}

fn make_menu(k: ColorKind, window: &mut Window, cx: &mut App, subs: &mut Vec<Subscription>) -> ColorMenu {
    let open: Rc<Cell<bool>> = Rc::default();
    let init = crate::css::parse_color(&current_color(cx, k));
    let state = cx.new(|cx| {
        let s = ColorPickerState::new(window, cx);
        match init {
            Some(c) => s.default_value(c),
            None => s,
        }
    });
    // Palette clicks and Enter in the hex field close the picker and are saved at once; the HSLA
    // sliders change the colour continuously, so that colour is saved once the picker closes.
    let pending: Rc<Cell<Option<Hsla>>> = Rc::default();
    let (p, o) = (pending.clone(), open.clone());
    subs.push(window.subscribe(&state, cx, move |state, ev: &ColorPickerEvent, window, cx| {
        let ColorPickerEvent::Change(Some(c)) = ev else { return };
        if state.read(cx).is_open() {
            p.set(Some(*c));
        } else {
            p.set(None);
            o.set(false);
            pick_color(k, hex(*c), window, cx);
        }
    }));
    let o = open.clone();
    subs.push(window.observe(&state, cx, move |state, window, cx| {
        if !state.read(cx).is_open() {
            if let Some(c) = pending.take() {
                o.set(false);
                pick_color(k, hex(c), window, cx);
            }
        }
    }));
    ColorMenu { picker: state, open }
}

fn color_menu(k: ColorKind, popup: bool, window: &mut Window, cx: &mut App) -> ColorMenu {
    if cx.try_global::<Pickers>().is_none() {
        let mut subs = Vec::new();
        let mut all = Vec::new();
        for key in [(ColorKind::Font, false), (ColorKind::Background, false), (ColorKind::Font, true), (ColorKind::Background, true)] {
            all.push((key, make_menu(key.0, window, cx, &mut subs)));
        }
        cx.set_global(Pickers { all, _subs: subs });
    }
    let menu = cx.global::<Pickers>().all.iter().find(|(key, _)| *key == (k, popup)).map(|(_, m)| m.clone()).expect("a menu for every colour button");
    // the colour may have changed elsewhere (Settings): show it as the picker's current one
    let cur = crate::css::parse_color(&current_color(cx, k));
    let (open, value) = {
        let s = menu.picker.read(cx);
        (s.is_open(), s.value())
    };
    if let Some(cur) = cur {
        if !open && value.map(hex) != Some(hex(cur)) {
            menu.picker.update(cx, |s, cx| s.set_value(cur, window, cx));
        }
    }
    menu
}

/// The swatches of a colour menu: your Editing Toolbar colours, the ones you picked lately, then
/// the usual ones, up to a row of six.
fn swatches(k: ColorKind, cx: &App) -> Vec<String> {
    let usual: &[&str] = match k {
        ColorKind::Font => &["#e5484d", "#e8833a", "#d9a514", "#3fa65c", "#3b82d6", "#8e5bd8"],
        ColorKind::Background => &["#f9c9cf", "#fbd7b5", "#f6e6a2", "#c3eccb", "#c5dffa", "#dfcff7"],
    };
    let saved = cx.try_global::<PluginHost>().map(|h| [custom_key(k), recent_key(k)].iter().flat_map(|key| strings(&h.setting(ID, key))).collect::<Vec<_>>()).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for c in saved.into_iter().chain(usual.iter().map(|c| c.to_string())) {
        if let Some(c) = crate::css::parse_color(&c).map(hex) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out.truncate(6);
    out
}

/// Opens Settings at this plugin's page, where the layout is edited.
pub fn open_customise(window: &mut Window, cx: &mut App) {
    crate::settings_ui::open_at(crate::settings_ui::Page::Toolbar, window, cx);
}

/// A saved name without markup and symbols ("Change font color[html]" → "Change font color").
fn clean_name(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            '[' | ']' | '(' | ')' | '=' | '!' | '*' | '`' | '~' | '$' => {}
            _ => out.push(c),
        }
    }
    let t = out.replace("html", "").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A submenu's tooltip: its saved name when it has one ("Text Tools"), else what it holds.
fn submenu_title(id: &str, name: &str, ids: &[String]) -> String {
    if id == STYLE {
        return "Text style".into();
    }
    let has = |p: &[&str]| ids.iter().any(|i| p.iter().any(|x| i.contains(x)));
    if !name.is_empty() && !name.starts_with("submenu") {
        return clean_name(name);
    }
    if has(&["header"]) {
        "Headings".into()
    } else if has(&["justify", "center"]) {
        "Alignment".into()
    } else if has(&["list", "checklist"]) {
        "Lists".into()
    } else if has(&["blockquote", "callout"]) {
        "Quote and callout".into()
    } else if has(&["editor-copy", "editor-cut", "editor-paste"]) {
        "Edit".into()
    } else if has(&["superscript", "subscript", "code", "link", "math"]) {
        "Formatting and links".into()
    } else {
        "More".into()
    }
}

fn icon_for(id: &str) -> IconName {
    let id = id.trim_start_matches("editing-toolbar:");
    match id {
        "editor-undo" => IconName::Undo2,
        "editor-redo" => IconName::Redo2,
        "editor-copy" => IconName::Copy,
        "editor-cut" => IconName::Scissors,
        "editor-paste" => IconName::ClipboardPaste,
        "get-plain-text" => IconName::ClipboardList,
        "format-eraser" | "remove-whitespace-all" => IconName::Eraser,
        "header1-text" => IconName::Heading1,
        "header2-text" => IconName::Heading2,
        "header3-text" => IconName::Heading3,
        "header4-text" => IconName::Heading4,
        "header5-text" => IconName::Heading5,
        "header6-text" => IconName::Heading6,
        "toggle-bold" => IconName::Bold,
        "toggle-italics" => IconName::Italic,
        "toggle-strikethrough" => IconName::Strikethrough,
        "underline" => IconName::Underline,
        "toggle-highlight" => IconName::Highlighter,
        "superscript" => IconName::Superscript,
        "subscript" => IconName::Subscript,
        "editor:toggle-code" => IconName::Code,
        "codeblock" => IconName::SquareCode,
        "toggle-inline-math" => IconName::Sigma,
        "editor:insert-mathblock" => IconName::SquareSigma,
        "editor:attach-file" => IconName::Paperclip,
        "editor:insert-table" | "list-to-table" => IconName::Table,
        "editor:cycle-list-checklist" | "editor:toggle-checklist-status" => IconName::ListChecks,
        "editor:toggle-blockquote" => IconName::TextQuote,
        "insert-callout" => IconName::MessageSquare,
        "editor:insert-wikilink" | "insert-link" => IconName::Link,
        "editor:insert-embed" => IconName::FileText,
        "hrline" => IconName::Minus,
        "toggle-numbered-list" | "number-lines" => IconName::ListOrdered,
        "toggle-bullet-list" | "table-to-list" => IconName::List,
        "undent-list" => IconName::ListIndentDecrease,
        "indent-list" => IconName::ListIndentIncrease,
        "justify" => IconName::TextAlignJustify,
        "left" => IconName::TextAlignStart,
        "center" => IconName::TextAlignCenter,
        "right" => IconName::TextAlignEnd,
        "change-font-color" => IconName::Baseline,
        "change-background-color" => IconName::PaintBucket,
        "fullscreen-focus" => IconName::Maximize,
        "workplace-fullscreen-focus" => IconName::Focus,
        "editor:swap-line-down" => IconName::ArrowDown,
        "editor:swap-line-up" => IconName::ArrowUp,
        // submenus, by what they hold
        "SubmenuCommands-header" => IconName::Heading,
        "SubmenuCommands-text-tools" => IconName::Box,
        "SubmenuCommands-list" => IconName::List,
        "SubmenuCommands-aligin" | STYLE | "header0-text" => IconName::TextAlignStart,
        INSERT => IconName::Plus,
        MORE => IconName::Ellipsis,
        "templates:insert-template" => IconName::Files,
        "note-composer:extract-selection" => IconName::FileText,
        _ => IconName::Pencil,
    }
}

fn apply_change(a: &mut ActionCtx, f: &dyn Fn(&str, Range<usize>) -> Option<Change>) {
    let Some(ed) = a.editor.clone() else { return };
    ed.update(a.cx, |e, cx| {
        let text = e.doc.text();
        let sel = e.doc.selection().range();
        if let Some(c) = ops::on_plain_lines(&text, sel, f) {
            e.edit(c.range, &c.text, EditKind::Other, cx);
            e.set_selection(c.sel, false, cx);
        }
    });
}

fn run_op(op: &Op, a: &mut ActionCtx) {
    match op {
        Op::Wrap(o, c) => apply_change(a, &|t, s| Some(ops::toggle_wrap(t, s, o, c))),
        Op::Color(k) => {
            let c = current_color(a.cx, *k);
            apply_change(a, &|t, s| ops::set_color(t, s, *k, Some(&c), true))
        }
        Op::RemoveColor(k) => apply_change(a, &|t, s| ops::set_color(t, s, *k, None, false)),
        Op::Paragraph => apply_change(a, &|t, s| Some(ops::paragraph(t, s))),
        Op::Command(id) => {
            // its own dialog may take the focus, so the text doesn't get it back
            let run = a.cx.try_global::<PluginHost>().and_then(|h| h.reg.commands.iter().find(|(_, c)| c.id == *id).map(|(_, c)| c.run.clone()));
            if let Some(run) = run {
                run(a);
            }
            return;
        }
        Op::Heading(n) => apply_change(a, &|t, s| Some(ops::heading(t, s, *n))),
        Op::List(k) => apply_change(a, &|t, s| Some(ops::toggle_list(t, s, *k))),
        Op::Checklist => apply_change(a, &|t, s| Some(ops::toggle_checklist(t, s))),
        Op::CycleList => apply_change(a, &|t, s| Some(ops::cycle_list(t, s))),
        Op::Indent => apply_change(a, &|t, s| Some(ops::indent(t, s))),
        Op::Outdent => apply_change(a, &|t, s| Some(ops::outdent(t, s))),
        Op::Quote => apply_change(a, &|t, s| Some(ops::toggle_quote(t, s))),
        Op::Block(o, c) => apply_change(a, &|t, s| Some(ops::block(t, s, o, c))),
        Op::InsertLine(x) => apply_change(a, &|t, s| Some(ops::insert_after_line(t, s, x))),
        Op::Link(k) => apply_change(a, &|t, s| Some(ops::link(t, s, k))),
        Op::Swap(d) => apply_change(a, &|t, s| ops::swap_lines(t, s, *d)),
        Op::Clear => apply_change(a, &|t, s| Some(ops::clear_formatting(t, s))),
        Op::Lines(tool) => apply_change(a, &|t, s| ops::lines_tool(t, s, tool)),
        Op::PlainText => {
            if let Some(ed) = a.editor.clone() {
                let s = {
                    let e = ed.read(a.cx);
                    e.doc.slice(e.doc.selection().range())
                };
                a.cx.write_to_clipboard(ClipboardItem::new_string(ops::plain_text(&s)));
            }
        }
        Op::Editor(what) => {
            if let Some(ed) = a.editor.clone() {
                let f = ed.read(a.cx).focus.clone();
                a.window.focus(&f, a.cx);
                let action: Box<dyn gpui_kit::Action> = match *what {
                    "undo" => Box::new(crate::editor::Undo),
                    "redo" => Box::new(crate::editor::Redo),
                    "copy" => Box::new(crate::editor::Copy),
                    "cut" => Box::new(crate::editor::Cut),
                    _ => Box::new(crate::editor::Paste),
                };
                a.window.dispatch_action(action, a.cx);
            }
        }
        Op::AttachFile => {
            let Some(ed) = a.editor.clone() else { return };
            let paths = a.cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Attach".into()) });
            a.window
                .spawn(a.cx, async move |cx| {
                    let Ok(Ok(Some(paths))) = paths.await else { return };
                    let _ = ed.update(cx, |e, cx| {
                        let mut embeds = Vec::new();
                        for p in &paths {
                            let setting = crate::app_settings::attachment_folder(cx);
                            let imported = e.vault.borrow_mut().import_file(p, &e.path, setting.as_deref());
                            if let Ok(name) = imported {
                                embeds.push(format!("![[{name}]]"));
                            }
                        }
                        if !embeds.is_empty() {
                            let r = e.doc.selection().range();
                            e.edit(r, &embeds.join("\n"), EditKind::Other, cx);
                        }
                    });
                })
                .detach();
        }
        Op::FocusMode(fullscreen) => {
            if let Some(ws) = a.workspace() {
                ws.toggle_focus_mode(*fullscreen, a.window, a.cx);
            }
        }
    }
    // the bar's buttons may take the focus: give it back to the text
    focus_editor(a);
}

fn focus_editor(a: &mut ActionCtx) {
    if let Some(ed) = a.editor.clone() {
        let f = ed.read(a.cx).focus.clone();
        a.window.focus(&f, a.cx);
    }
}

/// A button's tooltip and icon.
fn describe(e: &Item, ops: &Ops) -> (String, IconName) {
    let name_of = |id: &str| ops.get(id).map(|(n, _)| n.to_string());
    match &e.children {
        None => (name_of(e.command_id()).unwrap_or_else(|| clean_name(&e.name)), icon_for(&e.id)),
        Some(kids) => {
            let ids: Vec<String> = kids.iter().map(|c| c.command_id().to_string()).collect();
            // a submenu we have no icon for shows its first command's
            let icon = match kids.iter().find(|c| !c.is_divider()) {
                Some(first) if icon_for(&e.id) == IconName::Pencil => icon_for(&first.id),
                _ => icon_for(&e.id),
            };
            (submenu_title(&e.id, &e.name, &ids), icon)
        }
    }
}

/// The menu of line styles: its button names the style of the current line.
const STYLE: &str = "SubmenuCommands-style";
const INSERT: &str = "SubmenuCommands-insert";
/// The last menu of a bar, where buttons that don't fit go too.
const MORE: &str = "SubmenuCommands-more";

fn style_menu() -> Item {
    Item::menu(STYLE, "Text style", &["header0-text", "header1-text", "header2-text", "header3-text", "toggle-bullet-list", "toggle-numbered-list", "editor:toggle-checklist-status", "editor:toggle-blockquote"])
}

fn insert_menu() -> Item {
    Item::menu(INSERT, "Insert", &["editor:insert-table", "insert-callout", "codeblock", "editor:insert-mathblock", "editor:attach-file", "editor:insert-wikilink", "hrline", "templates:insert-template"])
}

fn more_menu() -> Item {
    Item::menu(MORE, "More", &["underline", "superscript", "subscript", "get-plain-text", "note-composer:extract-selection", "format-eraser"])
}

fn buttons(ids: &[&str]) -> Vec<Item> {
    ids.iter().map(|id| if *id == "|" { Item::divider("") } else { Item::command(id, "") }).collect()
}

fn default_toolbar() -> Vec<Item> {
    let mut v = buttons(&["editor-undo", "editor-redo", "|"]);
    v.push(style_menu());
    v.extend(buttons(&["|", "toggle-bold", "toggle-italics", "toggle-strikethrough", "toggle-highlight", "editor:toggle-code", "change-font-color", "change-background-color", "|"]));
    v.extend(buttons(&["toggle-bullet-list", "toggle-numbered-list", "editor:toggle-checklist-status", "undent-list", "indent-list", "|", "insert-link", "toggle-inline-math"]));
    v.extend([insert_menu(), more_menu()]);
    v
}

fn default_popup() -> Vec<Item> {
    let mut v = vec![style_menu()];
    v.extend(buttons(&["|", "toggle-bold", "toggle-italics", "toggle-strikethrough", "toggle-highlight", "editor:toggle-code", "toggle-inline-math", "insert-link", "|", "change-font-color", "change-background-color"]));
    v.push(more_menu());
    v
}

/// What a bar shows of its saved layout, worked out again only when the plugins change.
struct Shown {
    layout: Vec<Item>,
    cache: RefCell<(u64, Rc<Vec<Item>>)>,
}

impl Shown {
    /// The layout saved under `key`; `fallback` when it has nothing to show.
    fn new(settings: &Map<String, Value>, key: &str, fallback: fn() -> Vec<Item>, ops: &Ops) -> Self {
        let saved = layout::parse(settings.get(key).unwrap_or(&Value::Null));
        let empty = layout::shown(&saved, &|id| ops.contains_key(id)).is_empty();
        Self { layout: if empty { fallback() } else { saved }, cache: RefCell::new((u64::MAX, Rc::default())) }
    }
    fn items(&self, ops: &Ops, cx: &App) -> Rc<Vec<Item>> {
        let now = cx.try_global::<PluginHost>().map_or(0, |h| h.generation);
        let mut c = self.cache.borrow_mut();
        if c.0 != now {
            *c = (now, Rc::new(layout::shown(&self.layout, &|id| available(ops, id, cx))));
        }
        c.1.clone()
    }
}

pub struct EditingToolbar {
    manifest: PluginManifest,
}

impl EditingToolbar {
    pub fn new(vault: &Path) -> Self {
        let saved: Map<String, Value> = std::fs::read_to_string(vault.join(".obsidian/plugins/editing-toolbar/data.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let s = |k: &str, d: &str| Value::from(saved.get(k).and_then(Value::as_str).unwrap_or(d));
        let customs = |p: &str| Value::from((1..=5).filter_map(|i| saved.get(&format!("{p}{i}")).and_then(Value::as_str).map(String::from)).collect::<Vec<_>>());
        // someone who arranged a toolbar in Obsidian wants to see it
        let arranged = saved.get("menuCommands").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        let toolbar = if arranged { saved["menuCommands"].clone() } else { layout::to_json(&default_toolbar()) };
        let hidden = |key: &'static str, default: Value| SettingSpec { key, label: "", description: "", kind: SettingKind::Hidden, default };
        Self {
            manifest: PluginManifest {
                id: ID,
                name: "Editing toolbar",
                version: "0.3.0",
                description: "Shows formatting buttons next to selected text, above the note and on empty lines.",
                group: PluginGroup::Writing,
                enabled_by_default: true,
                settings: vec![
                    hidden("showPopup", Value::Bool(true)),
                    hidden("showToolbar", Value::Bool(arranged && saved.get("enableTopToolbar").and_then(Value::as_bool).unwrap_or(true))),
                    SettingSpec { key: "showInsert", label: "Insert button on empty lines", description: "Show a + button beside the caret for adding a table, a callout, an image and more.", kind: SettingKind::Toggle, default: Value::Bool(true) },
                    hidden("cMenuFontColor", s("cMenuFontColor", "#e5484d")),
                    hidden("cMenuBackgroundColor", s("cMenuBackgroundColor", "#f6e6a2")),
                    hidden("menuCommands", toolbar),
                    hidden("popupCommands", layout::to_json(&default_popup())),
                    hidden("customFontColors", customs("custom_fc")),
                    hidden("customBackgroundColors", customs("custom_bg")),
                    hidden("recentFontColors", Value::Array(Vec::new())),
                    hidden("recentBackgroundColors", Value::Array(Vec::new())),
                ],
                code_languages: &[],
            },
        }
    }
}

impl Plugin for EditingToolbar {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, settings: &Map<String, Value>, reg: &mut Registrar) {
        for (id, name, hot, op) in table() {
            reg.command(Command { id: id.into(), name: name.into(), hotkey: hot.map(String::from), run: Rc::new(move |a: &mut ActionCtx| run_op(&op, a)) });
        }
        reg.command(Command { id: "customize".into(), name: "Customise toolbar".into(), hotkey: None, run: Rc::new(|a: &mut ActionCtx| open_customise(a.window, a.cx)) });
        reg.settings_tab(SettingsTab { id: "layout".into(), title: "Buttons".into(), render: Rc::new(layout_ui::render) });
        let on = |key: &str, default: bool| settings.get(key).and_then(Value::as_bool).unwrap_or(default);
        let shown = on("showToolbar", false);
        let toggle: super::api::Action = Rc::new(move |a: &mut ActionCtx| PluginHost::set_setting(a.cx, ID, "showToolbar", Value::Bool(!shown)));
        reg.command(Command { id: "toggle-toolbar".into(), name: "Toggle toolbar".into(), hotkey: None, run: toggle.clone() });
        let ops = Rc::new(ops_map());

        let toolbar = Shown::new(settings, "menuCommands", default_toolbar, &ops);
        let o = ops.clone();
        reg.toolbar(ToolbarSlot {
            id: "toolbar".into(),
            shown,
            toggle,
            render: Rc::new(move |v: &ViewCtx, window, cx| {
                let theme = cx.theme().clone();
                let items = toolbar.items(&o, cx);
                let at = v.editor.as_ref().map(|e| bar::At::of(e.read(cx), &o)).unwrap_or_default();
                let (_, row) = bar::Bar { kind: bar::Kind::Toolbar, items: &items, ops: &o, room: v.width - 16., at }.draw(window, cx);
                row.relative()
                    .children(crate::script::probe(|| "toolbar".into(), cx))
                    .id("editing-toolbar")
                    .flex_none()
                    .h(crate::ui::r(41.))
                    .px(crate::ui::r(8.))
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .context_menu(|menu, _, _| menu.item(PopupMenuItem::new("Customise toolbar…").icon(IconName::Settings).on_click(|_, window, cx| open_customise(window, cx))))
                    .into_any_element()
            }),
        });

        if on("showPopup", true) {
            let popup = Shown::new(settings, "popupCommands", default_popup, &ops);
            let o = ops.clone();
            reg.editor_bar(EditorBar {
                id: "popup".into(),
                place: BarPlace::Selection,
                render: Rc::new(move |e, room, window, cx| {
                    let theme = cx.theme().clone();
                    let items = popup.items(&o, cx);
                    let (width, row) = bar::Bar { kind: bar::Kind::Popup, items: &items, ops: &o, room: room - 10., at: bar::At::of(e, &o) }.draw(window, cx);
                    let card = row
                        .relative()
                        .children(crate::script::probe(|| "popup".into(), cx))
                        .h(crate::ui::r(40.))
                        .px(crate::ui::r(4.))
                        .bg(theme.popover)
                        .text_color(theme.popover_foreground)
                        .border_1()
                        .border_color(theme.border)
                        .rounded(crate::ui::r(10.))
                        .shadow_lg();
                    Some((width + 10., card.into_any_element()))
                }),
            });
        }
        if on("showInsert", true) {
            let insert = insert_menu();
            reg.editor_bar(EditorBar { id: "insert".into(), place: BarPlace::EmptyLine, render: Rc::new(move |e, _, _, cx| Some((24., bar::insert_button(&insert, &ops, e.doc.len() == 0, cx)))) });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tooltips_have_no_markup() {
        assert_eq!(super::clean_name("Change font color[html]"), "Change font color");
        assert_eq!(super::clean_name("<p aligin=\"justify\"></p>"), "");
        assert_eq!(super::clean_name("Insert link []()"), "Insert link");
        assert_eq!(super::clean_name("==Highlight=="), "Highlight");
        assert_eq!(super::submenu_title("", "submenu-aligin", &["justify".into(), "center".into()]), "Alignment");
        assert_eq!(super::submenu_title("", "submenu", &["header1-text".into()]), "Headings");
        assert_eq!(super::submenu_title("", "Text Tools", &["get-plain-text".into()]), "Text Tools");
    }

    #[test]
    fn hex_round_trips_through_css() {
        for c in ["#d83931", "#cdf4698c", "#000000", "#ffffff"] {
            assert_eq!(super::hex(crate::css::parse_color(c).unwrap()), c);
        }
    }

    #[test]
    fn every_command_has_a_category_and_the_default_bars_use_real_ones() {
        let ops = super::ops_map();
        for (id, _) in ops.iter() {
            assert!(super::CATEGORIES.contains(&super::category(id)), "{id}");
        }
        for bar in [super::default_toolbar(), super::default_popup(), vec![super::insert_menu()]] {
            for id in super::layout::used_commands(&bar) {
                assert!(ops.contains_key(id.as_str()), "{id}");
            }
            assert_eq!(super::layout::parse(&super::layout::to_json(&bar)), bar, "it is saved as it is");
        }
    }
}
