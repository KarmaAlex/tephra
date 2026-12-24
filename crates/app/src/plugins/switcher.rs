//! Quick switcher (Obsidian core plugin, Ctrl+O): open a note by typing part of its name.
//! Empty query: recently opened notes. Enter opens, Ctrl+Enter opens in a new tab. Under the
//! notes: commands whose name has every word typed, creating a note of that name (unless there is
//! one), and searching all notes for the text.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::App;
use tephra_core::index::is_note;
use tephra_core::links::composed;
use serde_json::{Map, Value};

use super::api::*;
use super::picker::{self, PickItem};
use super::PluginHost;
use crate::fuzzy;

const LIMIT: usize = 60;

pub struct Switcher {
    manifest: PluginManifest,
}

impl Switcher {
    pub fn new() -> Self {
        Self {
            manifest: PluginManifest {
                id: "switcher",
                name: "Quick switcher",
                version: "0.1.0",
                description: "Opens or creates a note by name.",
                group: PluginGroup::Finding,
                enabled_by_default: true,
                settings: vec![SettingSpec {
                    key: "showAttachments",
                    label: "Show attachments",
                    description: "List images and other files as well as notes.",
                    kind: SettingKind::Toggle,
                    default: Value::Bool(false),
                }],
                code_languages: &[],
            },
        }
    }
}

/// What the switcher lists for `query`: vault paths, best first.
pub fn matches(files: &[String], recent: &[String], query: &str, attachments: bool) -> Vec<(String, Vec<std::ops::Range<usize>>)> {
    let name = |f: &str| -> String {
        let n = f.rsplit('/').next().unwrap_or(f);
        if is_note(n) { n[..n.len() - 3].to_string() } else { n.to_string() }
    };
    if query.trim().is_empty() {
        return recent.iter().filter(|r| files.contains(r)).take(LIMIT).map(|r| (r.clone(), Vec::new())).collect();
    }
    let mut scored: Vec<(u32, bool, usize, &String, Vec<std::ops::Range<usize>>)> = files
        .iter()
        .filter(|f| attachments || is_note(f))
        .filter_map(|f| {
            let n = name(f);
            // the name first; else the whole path (no highlight in the name then)
            match fuzzy::score(query, &n) {
                Some((c, hl)) => Some((c, !is_note(f), f.len(), f, hl)),
                None => fuzzy::score(query, f).map(|(c, _)| (c + 10, !is_note(f), f.len(), f, Vec::new())),
            }
        })
        .collect();
    scored.sort_by(|a, b| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)));
    scored.into_iter().take(LIMIT).map(|(_, _, _, f, hl)| (f.clone(), hl)).collect()
}

impl Plugin for Switcher {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, settings: &Map<String, Value>, reg: &mut Registrar) {
        let attachments = settings.get("showAttachments").and_then(Value::as_bool).unwrap_or(false);
        for (id, name, hotkey, tab) in [("open", "Open quick switcher", "ctrl-o", false), ("open-new-tab", "Open in a new tab", "ctrl-t", true)] {
            reg.command(Command { id: id.into(), name: name.into(), hotkey: Some(hotkey.into()), run: Rc::new(move |a: &mut ActionCtx| open(attachments, tab, a)) });
        }
    }
}

/// Lets the user pick one of the vault's notes; `then` gets its vault path.
pub fn pick_note(then: Rc<dyn Fn(String, &mut App)>, window: &mut gpui_kit::Window, cx: &mut App) {
    let Some(ws) = WorkspaceHandle::current(cx) else { return };
    let listed: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
    let list = listed.clone();
    let items: picker::Items = Rc::new(move |q: &str, cx: &App| {
        let Some(vault) = ws.vault(cx) else { return Vec::new() };
        let files: Vec<String> = vault.borrow().index.files().filter(|f| is_note(f)).cloned().collect();
        let found = matches(&files, &ws.recent(cx), q, false);
        *list.borrow_mut() = found.iter().map(|(f, _)| f.clone()).collect();
        found
            .into_iter()
            .map(|(f, hl)| {
                let (folder, name) = f.rsplit_once('/').unwrap_or(("", &f));
                PickItem { label: name.trim_end_matches(".md").to_string(), hl, detail: folder.to_string(), hint: String::new() }
            })
            .collect()
    });
    let pick: picker::Pick = Rc::new(move |i, _, _, cx| {
        let chosen = listed.borrow().get(i).cloned();
        if let Some(f) = chosen {
            then(f, cx);
        }
    });
    picker::open("Choose a note…", items, pick, window, cx);
}

/// What a row of the switcher does.
#[derive(Clone)]
enum Row {
    Open(String),
    Run(String, Action),
    Create,
    /// Full-text search for what was typed.
    Search,
}

/// How many commands are listed under the notes.
const COMMANDS: usize = 5;

/// Shows the switcher; `tab`: what is picked opens in a new tab, as with Ctrl+Enter.
fn open(attachments: bool, tab: bool, a: &mut ActionCtx) {
    let Some(ws) = a.workspace() else { return };
    // the query, and what each listed row does
    let current: Rc<std::cell::RefCell<(String, Vec<Row>)>> = Rc::default();
    let (ws1, cur1) = (ws.clone(), current.clone());
    let items: picker::Items = Rc::new(move |q: &str, cx: &App| {
        let Some(vault) = ws1.vault(cx) else { return Vec::new() };
        let v = vault.borrow();
        let files: Vec<String> = v.index.files().cloned().collect();
        let list = matches(&files, &ws1.recent(cx), q, attachments);
        let q = q.trim();
        let exact = list.iter().any(|(f, _)| {
            let n = f.rsplit('/').next().unwrap_or(f);
            composed(n.trim_end_matches(".md")).eq_ignore_ascii_case(&composed(q))
        });
        let mut out: Vec<PickItem> = Vec::new();
        let mut rows = Vec::new();
        for (f, hl) in list {
            let n = f.rsplit('/').next().unwrap_or(&f);
            let label = if is_note(n) { n[..n.len() - 3].to_string() } else { n.to_string() };
            let detail = f.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
            out.push(PickItem { label, hl, detail, hint: String::new() });
            rows.push(Row::Open(f));
        }
        if !q.is_empty() {
            let found = super::command_palette::all_commands(cx).into_iter().filter(|c| !c.0.starts_with("switcher:") && has_words(&c.1, q));
            for (id, name, hotkey, run) in found.take(COMMANDS) {
                out.push(PickItem { label: name, detail: "Command".into(), hint: hotkey.as_deref().map(picker::hotkey_label).unwrap_or_default(), ..Default::default() });
                rows.push(Row::Run(id, run));
            }
            if !exact {
                out.push(PickItem { label: format!("Create \"{q}\""), hint: "new note".into(), ..Default::default() });
                rows.push(Row::Create);
            }
            if cx.try_global::<PluginHost>().is_some_and(|h| h.reg.sidebar_views.iter().any(|(_, v)| v.id == super::search::VIEW)) {
                out.push(PickItem { label: format!("Search all notes for \"{q}\""), ..Default::default() });
                rows.push(Row::Search);
            }
        }
        *cur1.borrow_mut() = (q.to_string(), rows);
        out
    });
    let pick: picker::Pick = Rc::new(move |ix, new_tab, window, cx| {
        let new_tab = new_tab || tab;
        let (q, row) = {
            let c = current.borrow();
            (c.0.clone(), c.1.get(ix).cloned())
        };
        match row {
            Some(Row::Open(f)) => ws.open(&f, OpenAt::Keep, new_tab, window, cx),
            Some(Row::Run(id, run)) => {
                log::debug!("command {id} from the switcher");
                let editor = ws.active_editor(cx);
                super::run_action(&run, editor, window, cx);
            }
            Some(Row::Create) => {
                if let Err(e) = ws.create_note(&q, new_tab, window, cx) {
                    window.push_notification(format!("Could not create \"{q}\": {e}"), cx);
                }
            }
            Some(Row::Search) => ws.show_view(super::search::VIEW, Some(q), cx),
            None => {}
        }
    });
    let placeholder = if tab { "Open in a new tab…" } else { "Find or create a note, or run a command…" };
    picker::open(placeholder, items, pick, a.window, a.cx);
}

/// Whether every word of `query` is part of `name`. Stricter than the fuzzy match for notes, so
/// that a note's name rarely brings up commands.
fn has_words(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| name.contains(w))
}

#[cfg(test)]
mod tests {
    use super::{has_words, matches};

    #[test]
    fn commands_need_every_word() {
        assert!(has_words("Graph view: Open graph view", "graph open"));
        assert!(!has_words("Export current note to PDF", "export png"));
    }


    #[test]
    fn ranks_names_then_paths_notes_first() {
        let files: Vec<String> = ["Algo/Sample.md", "Algo/Graphs.md", "Images/sample.png", "Sample notes.md", "Other/Planning.md"].iter().map(|s| s.to_string()).collect();
        let got: Vec<String> = matches(&files, &[], "sam", true).into_iter().map(|(f, _)| f).collect();
        assert_eq!(got, vec!["Algo/Sample.md", "Sample notes.md", "Images/sample.png"]);
        let got: Vec<String> = matches(&files, &[], "sam", false).into_iter().map(|(f, _)| f).collect();
        assert_eq!(got, vec!["Algo/Sample.md", "Sample notes.md"]);
        let got: Vec<String> = matches(&files, &[], "algo gra", false).into_iter().map(|(f, _)| f).collect();
        assert_eq!(got, vec!["Algo/Graphs.md"], "words can match the folder");
        let recent = vec!["Other/Planning.md".to_string(), "Gone.md".to_string()];
        assert_eq!(matches(&files, &recent, "", false).len(), 1, "empty query: existing recent notes");
    }
}
