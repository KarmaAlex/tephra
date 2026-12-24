//! The window: file tree sidebar, tabs, and the vault-wide watcher that keeps the index and
//! open editors in sync with the disk (Syncthing, other editors).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::tab::{Tab as TabButton, TabBar};
use gpui_kit::component::tree::{TreeItem, TreeState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tephra_core::index::{is_note, is_sync_conflict};
use tephra_core::file::as_on_disk;
use tephra_core::links::{name_key, new_note_path};
use tephra_core::replace::Edits;
use tephra_core::sort::{sort_files, sort_folders, FileTimes, SortOrder};

use crate::editor::{Editor, EditorEvent};
use crate::file_drag::{self, TreeDrag};
use crate::embeds::{SharedVault, Vault};
use crate::plugins::api::{OpenAt, Side, ViewCtx, WorkspaceHandle};
use crate::plugins::{run_action, MenuTarget, PluginHost};
use crate::workspace_state::{Direction, Leaf, Node, Saved};

mod chrome;
mod file_tree;
mod history;
mod widths;

use history::{History, Place};

actions!(workspace, [CloseTab, NextTab, PrevTab, NewNote, NewFolder, OpenInNewTab, RenameItem, DeleteItem, DeleteActive, ToggleSidebar, ToggleRightSidebar, OpenSettings]);

pub const CONTEXT: &str = "Workspace";

/// The workspace's keys are mostly its commands' hotkeys (`commands.rs`, run by `hotkeys.rs`),
/// so you can change them. Delete is bound here instead: as a hotkey it would win over the
/// editor's own Delete, while this binding only applies when no editor or text field has focus.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("delete", DeleteActive, Some(CONTEXT))]);
}

/// What [`Workspace::edit_notes`] did.
#[derive(Default)]
pub struct EditedNotes {
    /// Edits made, over all notes.
    pub count: usize,
    /// Per note edited, what takes the edits back (see [`Workspace::undo_edits`]).
    pub undo: Vec<NoteUndo>,
    /// Notes left as they were.
    pub failed: Vec<String>,
}

pub struct NoteUndo {
    note: String,
    /// The text the edits apply to.
    text: tephra_core::file::DiskState,
    edits: Edits,
}

/// The arrangement of panes: a pane, or a row (`Horizontal`) / column (`Vertical`) of them.
#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    Pane(usize),
    Split { id: usize, axis: Axis, children: Vec<Layout> },
}

/// A pane of the saved workspace while it is being reopened: its id, the tab that was active and
/// the tabs themselves.
struct SavedPane {
    id: usize,
    active: usize,
    leaves: Vec<Leaf>,
}

impl Layout {
    fn panes(&self, out: &mut Vec<usize>) {
        match self {
            Layout::Pane(p) => out.push(*p),
            Layout::Split { children, .. } => children.iter().for_each(|c| c.panes(out)),
        }
    }

    /// The pane in the top left corner of the window, or in the top right one.
    fn corner(&self, right: bool) -> usize {
        match self {
            Layout::Pane(p) => *p,
            Layout::Split { axis, children, .. } => {
                let last = right && *axis == Axis::Horizontal;
                if last { children.last() } else { children.first() }.map_or(0, |c| c.corner(right))
            }
        }
    }

    /// Puts pane `new` next to pane `at` along `axis` (a sibling if that split runs the same
    /// way, else a new split around `at`).
    fn insert_after(&mut self, at: usize, new: usize, axis: Axis, split_id: usize) -> bool {
        match self {
            Layout::Pane(p) if *p == at => {
                *self = Layout::Split { id: split_id, axis, children: vec![Layout::Pane(at), Layout::Pane(new)] };
                true
            }
            Layout::Pane(_) => false,
            Layout::Split { axis: a, children, .. } => {
                if *a == axis {
                    if let Some(i) = children.iter().position(|c| *c == Layout::Pane(at)) {
                        children.insert(i + 1, Layout::Pane(new));
                        return true;
                    }
                }
                children.iter_mut().any(|c| c.insert_after(at, new, axis, split_id))
            }
        }
    }

    /// Removes pane `p`; splits left with one child collapse into it.
    fn remove(&mut self, p: usize) {
        if let Layout::Split { children, .. } = self {
            children.retain(|c| *c != Layout::Pane(p));
            for c in children.iter_mut() {
                c.remove(p);
            }
            if children.len() == 1 {
                *self = children.remove(0);
            }
        }
    }
}

/// A tab: a note's editor, or a view a plugin opened in a tab (the graph).
#[derive(Clone)]
pub enum Tab {
    Note(Entity<Editor>),
    View(ViewTab),
}

#[derive(Clone)]
pub struct ViewTab {
    /// The tab view type (`<plugin>:<id>`); the tab closes when its plugin is turned off.
    pub kind: String,
    pub arg: Option<String>,
    pub title: SharedString,
    pub view: AnyView,
    pub focus: FocusHandle,
}

impl Tab {
    pub fn editor(&self) -> Option<&Entity<Editor>> {
        match self {
            Tab::Note(e) => Some(e),
            Tab::View(_) => None,
        }
    }
    fn focus(&self, cx: &App) -> FocusHandle {
        match self {
            Tab::Note(e) => e.read(cx).focus.clone(),
            Tab::View(v) => v.focus.clone(),
        }
    }
    /// Tells tabs apart for as long as they show the same thing.
    fn key(&self) -> EntityId {
        match self {
            Tab::Note(e) => e.entity_id(),
            Tab::View(v) => v.view.entity_id(),
        }
    }
    /// What it shows, to come back to.
    fn place(&self, cx: &App) -> Place {
        match self {
            Tab::Note(e) => {
                let e = e.read(cx);
                Place::File { path: e.path.clone(), mode: e.mode, caret: e.doc.selection().head, scroll: e.scroll_offset() }
            }
            Tab::View(v) => Place::View { kind: v.kind.clone(), arg: v.arg.clone() },
        }
    }
    /// (title, unsaved).
    fn label(&self, cx: &App) -> (SharedString, bool) {
        match self {
            Tab::Note(e) => {
                let e = e.read(cx);
                // notes by name; other files by their full file name (`style.css`)
                let name = if e.plain { e.path.file_name() } else { e.path.file_stem() };
                (name.map(|s| s.to_string_lossy().to_string()).unwrap_or_default().into(), e.doc.is_dirty())
            }
            Tab::View(v) => (v.title.clone(), false),
        }
    }
    fn save(&self, cx: &mut App) {
        if let Tab::Note(e) = self {
            e.update(cx, |e, cx| e.save(cx));
        }
    }
}

/// A hover preview shown for a sidebar row.
struct WsPreview {
    key: String,
    rel: String,
    at: Point<Pixels>,
    text: Rc<str>,
    snippet: String,
    numbers: HashMap<usize, String>,
}

pub struct Workspace {
    pub vault: SharedVault,
    tree: Entity<TreeState>,
    expanded: HashSet<String>,
    /// Tabs of the focused pane, and its active tab. Other panes wait in `parked` (focusing a
    /// pane swaps it in), so tab code only ever deals with the focused pane.
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// Id of the focused pane.
    pub pane: usize,
    parked: BTreeMap<usize, (Vec<Tab>, usize)>,
    /// How panes are arranged (split right / split down).
    layout: Layout,
    next_pane: usize,
    /// Where each tab has been, by [`Tab::key`].
    histories: HashMap<EntityId, History>,
    focus: FocusHandle,
    /// The tree entry a context menu was opened on: (vault path, is folder).
    menu_target: Rc<RefCell<Option<(String, bool)>>>,
    /// The left sidebar is wanted. In a narrow window neither sidebar has room beside the note:
    /// they open over it, one at a time, as `overlay`.
    sidebar: bool,
    overlay: Option<Side>,
    /// The sidebars' widths, and the edge being dragged to change one.
    side_widths: widths::SideWidths,
    side_drag: Option<widths::SideDrag>,
    /// The window's width and each pane's, at 100% interface scale, when they were last drawn.
    width: f32,
    pane_widths: Rc<RefCell<HashMap<usize, f32>>>,
    /// Focus mode: (left, right sidebar as they were, fullscreen was switched on by it).
    focus_mode: Option<(bool, bool, bool)>,
    /// Left sidebar view: None = Files, else a plugin view id (`search:search`).
    left_view: Option<String>,
    /// Right sidebar (plugin views) shown, and which view (None = the first).
    right_sidebar: bool,
    right_view: Option<String>,
    /// Arguments for views, handed to their next render (`WorkspaceHandle::show_view`).
    view_args: HashMap<String, String>,
    /// Recently opened notes, most recent first (vault paths; the quick switcher shows them).
    pub recent: Vec<String>,
    /// What the last run left open (`.tephra/workspace.json`), reopened once the tree is built.
    saved: Option<Saved>,
    /// True while [`restore_layout`](Self::restore_layout) reopens it, so half of it is not saved.
    restoring: bool,
    /// The file's text as last read or written: an unchanged window writes nothing.
    saved_json: RefCell<Option<String>>,
    /// Files shown in the tree after the last rebuild (for UI tests).
    pub tree_files: Vec<String>,
    /// The file list's order (saved as `fileSortOrder` in the app settings).
    pub sort: SortOrder,
    /// Every row of the tree in order, folders as `path/` (for UI tests).
    pub tree_order: Vec<String>,
    /// While something is dragged: the file-list rows drawn last frame (bounds, tree id).
    drag_rows: Rc<RefCell<Vec<(Bounds<Pixels>, String)>>>,
    /// The folder a drop would move into ("" = the vault root), drawn highlighted.
    drop_dest: Option<String>,
    /// The collapsed folder the pointer rests on while dragging (it opens after a moment).
    drag_hover: Option<String>,
    /// Scrolling the file list while dragging near its top (+) or bottom (-) edge.
    drag_scroll: f32,
    /// Hover preview requested by a sidebar list (key = `rel#sub`), and the one shown.
    preview_pending: Option<String>,
    preview: Option<WsPreview>,
    /// Document version of each editor last propagated to its peers (live sync).
    synced: HashMap<EntityId, u64>,
    _watcher: Option<Rc<crate::watcher::VaultWatcher>>,
    _subs: Vec<Subscription>,
}

impl Workspace {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // watched before it is indexed: a change made in between would never reach the index
        let t = std::time::Instant::now();
        let watcher = crate::watcher::VaultWatcher::new(&root).inspect_err(|e| log::warn!("changes by other apps go unnoticed, the vault can't be watched: {e}"));
        let tw = t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now();
        let vault = Rc::new(RefCell::new(Vault::open(root.clone())));
        if std::env::var_os("TEPHRA_TIMING").is_some() {
            eprintln!("TIMING vault+index {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
        log::info!("indexed {} file(s) in {:.0} ms", vault.borrow().index.files().count(), t.elapsed().as_secs_f64() * 1000.0);
        let tree = cx.new(|cx| TreeState::new(cx));
        let subs = vec![cx.subscribe(&tree, |this, _, ev: &gpui_kit::component::tree::TreeEvent, _| {
            use gpui_kit::component::tree::TreeEvent;
            match ev {
                TreeEvent::Expanded(id) => {
                    this.expanded.insert(id.to_string());
                }
                TreeEvent::Collapsed(id) => {
                    this.expanded.remove(id.as_ref());
                }
            }
        })];
        let mut this = Self {
            vault,
            tree,
            expanded: HashSet::new(),
            tabs: Vec::new(),
            active: 0,
            pane: 0,
            parked: BTreeMap::new(),
            layout: Layout::Pane(0),
            next_pane: 1,
            histories: HashMap::new(),
            focus: cx.focus_handle(),
            menu_target: Rc::default(),
            sidebar: true,
            overlay: None,
            side_widths: Default::default(),
            side_drag: None,
            width: f32::from(window.viewport_size().width) / crate::theme::ui_scale(cx),
            pane_widths: Rc::default(),
            focus_mode: None,
            left_view: None,
            right_sidebar: false,
            right_view: None,
            view_args: HashMap::new(),
            recent: Vec::new(),
            saved: None,
            restoring: false,
            saved_json: RefCell::new(None),
            tree_files: Vec::new(),
            sort: initial_sort_order(&root, cx),
            tree_order: Vec::new(),
            drag_rows: Rc::default(),
            drop_dest: None,
            drag_hover: None,
            drag_scroll: 0.0,
            synced: HashMap::new(),
            preview_pending: None,
            preview: None,
            _watcher: None,
            _subs: subs,
        };
        WorkspaceHandle::install(cx.entity().downgrade(), cx);
        crate::commands::register_core(cx);
        this.load_layout();
        this._watcher = watcher.ok().map(|w| this.watch(w, cx));
        let t = std::time::Instant::now();
        this.rebuild_tree(cx);
        if std::env::var_os("TEPHRA_TIMING").is_some() {
            eprintln!("TIMING watcher {tw:.1} ms, tree {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
        // the notes the last run had open, in their panes
        let t = std::time::Instant::now();
        this.restore_layout(window, cx);
        if std::env::var_os("TEPHRA_TIMING").is_some() {
            eprintln!("TIMING restore {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
        if this.tabs.is_empty() {
            window.focus(&this.focus, cx);
        }
        this
    }

    /// Every open editor, in every pane.
    pub fn all_editors(&self) -> Vec<Entity<Editor>> {
        let mut v: Vec<Entity<Editor>> = self.tabs.iter().filter_map(|t| t.editor().cloned()).collect();
        for (tabs, _) in self.parked.values() {
            v.extend(tabs.iter().filter_map(|t| t.editor().cloned()));
        }
        v
    }

    /// The tabs of pane `id`.
    pub fn pane_tabs(&self, id: usize) -> Vec<Tab> {
        if id == self.pane { self.tabs.clone() } else { self.parked.get(&id).map(|p| p.0.clone()).unwrap_or_default() }
    }

    /// The active tab of pane `id`.
    pub fn pane_active(&self, id: usize) -> usize {
        if id == self.pane { self.active } else { self.parked.get(&id).map(|p| p.1).unwrap_or(0) }
    }

    /// Pane ids in layout order.
    pub fn pane_ids(&self) -> Vec<usize> {
        let mut v = Vec::new();
        self.layout.panes(&mut v);
        v
    }

    /// Makes pane `id` the focused one (its tabs become `tabs`).
    pub fn focus_pane(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if id == self.pane {
            return;
        }
        let Some((tabs, active)) = self.parked.remove(&id) else { return };
        let old = (std::mem::replace(&mut self.tabs, tabs), std::mem::replace(&mut self.active, active));
        self.parked.insert(self.pane, old);
        self.pane = id;
        if let Some(t) = self.tabs.get(self.active) {
            let f = t.focus(cx);
            window.focus(&f, cx);
        }
        self.select_active_in_tree(cx);
        self.save_layout(cx);
        cx.notify();
    }

    /// Splits the focused pane (right = `Horizontal`, down = `Vertical`); the new pane shows the
    /// same note and gets the focus.
    pub fn split(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        let new = self.next_pane;
        self.next_pane += 2;
        if !self.layout.insert_after(self.pane, new, axis, new + 1) {
            return;
        }
        let note = self.active_editor().map(|e| e.read(cx).path.clone());
        self.parked.insert(new, (Vec::new(), 0));
        self.focus_pane(new, window, cx);
        if let Some(p) = note {
            self.open_path(p, true, window, cx);
        }
        self.save_layout(cx);
        cx.notify();
    }

    /// Focuses the next pane in layout order (wrapping).
    pub fn focus_next_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.pane_ids();
        if let Some(i) = ids.iter().position(|p| *p == self.pane) {
            let next = ids[(i + 1) % ids.len()];
            self.focus_pane(next, window, cx);
        }
    }

    /// Closes the focused pane (its tabs are saved first); the last pane stays.
    pub fn close_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.pane_ids();
        if ids.len() < 2 {
            return;
        }
        for t in self.tabs.clone() {
            t.save(cx);
        }
        let gone = self.pane;
        let i = ids.iter().position(|p| *p == gone).unwrap_or(0);
        let next = if i > 0 { ids[i - 1] } else { ids[1] };
        self.focus_pane(next, window, cx);
        self.parked.remove(&gone);
        self.layout.remove(gone);
        self.save_layout(cx);
        cx.notify();
    }

    pub fn active_editor(&self) -> Option<Entity<Editor>> {
        self.tabs.get(self.active).and_then(|t| t.editor().cloned())
    }

    /// Plugin views on one side.
    fn views(cx: &App, side: Side) -> Vec<crate::plugins::SidebarView> {
        cx.try_global::<PluginHost>().map(|h| h.reg.sidebar_views.iter().filter(|(_, v)| v.side == side).map(|(_, v)| v.clone()).collect()).unwrap_or_default()
    }

    /// Renders one plugin view, handing over a pending argument.
    fn render_view(&mut self, v: &crate::plugins::SidebarView, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut ctx = self.view_ctx(v.side, cx);
        ctx.arg = self.view_args.remove(&v.id);
        (v.render)(&ctx, window, cx)
    }

    /// What a view on `side` is given, without an argument.
    fn view_ctx(&self, side: Side, cx: &mut Context<Self>) -> ViewCtx {
        let editor = self.active_editor();
        let active_note = editor.as_ref().and_then(|e| {
            let p = e.read(cx).path.clone();
            self.inside_vault(&p).then(|| self.rel(&p))
        });
        ViewCtx { editor, workspace: WorkspaceHandle(cx.entity().downgrade()), vault: self.vault.clone(), active_note, arg: None, width: self.side_width(side) }
    }

    /// Focus mode: only the note you're on (no sidebars, tab rows, header, other
    /// panes or status line; the editing toolbar stays so you can leave). `fullscreen` also puts the
    /// window in full screen. Toggling again restores everything as it was.
    pub(crate) fn toggle_focus_mode(&mut self, fullscreen: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.focus_mode.take() {
            Some((l, r, fs)) => {
                self.sidebar = l;
                self.right_sidebar = r;
                if fs && window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            }
            None => {
                let fs = fullscreen && !window.is_fullscreen();
                if fs {
                    window.toggle_fullscreen();
                }
                self.focus_mode = Some((self.sidebar, self.right_sidebar, fs));
                self.sidebar = false;
                self.right_sidebar = false;
            }
        }
        if std::env::var_os("TEPHRA_SCRIPT").is_some() {
            println!("FOCUS {} fullscreen={}", self.focus_mode.is_some(), self.focus_mode.is_some_and(|f| f.2));
        }
        cx.notify();
    }


    pub(crate) fn reveal_active(&mut self, cx: &mut Context<Self>) {
        self.open_side(Side::Left);
        self.left_view = None;
        self.save_layout(cx);
        self.select_active_in_tree(cx);
        cx.notify();
    }

    fn active_rel(&self, cx: &App) -> Option<String> {
        let e = self.active_editor()?;
        let p = e.read(cx).path.clone();
        // rename/delete/reveal are vault operations; a file outside the vault has no vault path
        self.inside_vault(&p).then(|| self.rel(&p))
    }

    pub(crate) fn rename_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(rel) = self.active_rel(cx) {
            self.rename_dialog(rel, false, window, cx);
        }
    }

    pub(crate) fn delete_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(rel) = self.active_rel(cx) {
            self.delete_dialog(rel, false, window, cx);
        }
    }

    fn rel(&self, p: &Path) -> String {
        self.vault.borrow().relative(p)
    }

    /// True when `p` lies inside the open vault. A file opened from the command line can lie
    /// outside it: it opens and saves like any note, but never enters the index, the file tree,
    /// the recent list or the saved workspace (whose paths are all vault-relative).
    fn inside_vault(&self, p: &Path) -> bool {
        p.starts_with(&self.vault.borrow().root)
    }

    // ---- file tree ------------------------------------------------------------------

    fn rebuild_tree(&mut self, cx: &mut Context<Self>) {
        #[derive(Default)]
        struct Dir {
            dirs: BTreeMap<String, Dir>,
            files: Vec<String>,
        }
        let mut root = Dir::default();
        // folders from disk (so empty ones show), files from the index
        fn dirs(base: &Path, d: &Path, out: &mut Vec<String>) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() && !e.file_name().to_string_lossy().starts_with('.') {
                    if let Ok(r) = p.strip_prefix(base) {
                        out.push(r.to_string_lossy().replace('\\', "/"));
                    }
                    dirs(base, &p, out);
                }
            }
        }
        let vroot = self.vault.borrow().root.clone();
        let mut all_dirs = Vec::new();
        dirs(&vroot, &vroot, &mut all_dirs);
        for dpath in all_dirs {
            let mut d = &mut root;
            for p in dpath.split('/') {
                d = d.dirs.entry(p.to_string()).or_default();
            }
        }
        self.tree_files = self.vault.borrow().index.files().cloned().collect();
        for f in self.vault.borrow().index.files() {
            let mut d = &mut root;
            let parts: Vec<&str> = f.split('/').collect();
            for p in &parts[..parts.len() - 1] {
                d = d.dirs.entry(p.to_string()).or_default();
            }
            d.files.push(f.clone());
        }
        /// The name a file is shown (and sorted) by: notes without `.md`.
        fn label(f: &str) -> &str {
            let name = f.rsplit('/').next().unwrap_or(f);
            if is_note(name) { &name[..name.len() - 3] } else { name }
        }
        // folders first, then files, in the chosen order (Obsidian's file explorer)
        fn items(d: &Dir, prefix: &str, expanded: &HashSet<String>, order: SortOrder, vroot: &Path, shown: &mut Vec<String>) -> Vec<TreeItem> {
            let mut names: Vec<String> = d.dirs.keys().cloned().collect();
            sort_folders(&mut names, order);
            let mut files = d.files.clone();
            sort_files(&mut files, order, |f| label(f), |f| FileTimes::of(&vroot.join(f)));
            let mut out = Vec::new();
            for name in names {
                let sub = &d.dirs[&name];
                let id = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
                shown.push(format!("{id}/"));
                out.push(TreeItem::new(format!("dir:{id}"), name.clone()).folder(true).expanded(expanded.contains(&format!("dir:{id}"))).children(items(sub, &id, expanded, order, vroot, shown)));
            }
            for f in files {
                shown.push(f.clone());
                out.push(TreeItem::new(f.clone(), label(&f).to_string()));
            }
            out
        }
        let mut shown = Vec::new();
        let list = items(&root, "", &self.expanded, self.sort, &vroot, &mut shown);
        self.tree_order = shown;
        // only the selection is restored: a folder the user collapsed stays collapsed, even when
        // the open note is in it
        let active = self.active_tree_id(cx);
        self.tree.update(cx, |t, cx| {
            t.set_items(list, cx);
            let ix = active.and_then(|id| t.index_of(&id));
            t.set_selected_index(ix, cx);
        });
    }

    /// The "Change sort order" button of the file list, with Obsidian's six orders.
    fn render_sort_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
        let weak = cx.entity().downgrade();
        let current = self.sort;
        let button = crate::ui::icon_button("sort-files", gpui_kit::assets::IconName::ArrowUpNarrowWide).tooltip(format!("Change sort order ({})", current.label()));
        div()
            .relative()
            .child(button.dropdown_menu(move |mut menu, _, _| {
                for (i, o) in SortOrder::ALL.into_iter().enumerate() {
                    if i > 0 && i % 2 == 0 {
                        menu = menu.separator();
                    }
                    let weak = weak.clone();
                    menu = menu.item(PopupMenuItem::new(o.label()).checked(o == current).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |ws, cx| ws.set_sort(o, cx));
                    }));
                }
                menu
            }))
            .children(crate::script::probe(|| "sort-files".into(), cx))
    }

    /// Changes the file list's order and remembers it.
    pub(crate) fn set_sort(&mut self, order: SortOrder, cx: &mut Context<Self>) {
        self.sort = order;
        crate::app_settings::AppSettings::set(cx, "fileSortOrder", serde_json::Value::from(order.id()));
        self.rebuild_tree(cx);
        cx.notify();
    }

    /// The file tree's row id for the active tab, if the tab shows a file.
    fn active_tree_id(&self, cx: &App) -> Option<SharedString> {
        match self.tabs.get(self.active)? {
            Tab::Note(e) => Some(self.rel(&e.read(cx).path).into()),
            Tab::View(v) if v.kind == crate::image_view::VIEW => v.arg.clone().map(Into::into),
            _ => None,
        }
    }

    /// Reveals the active tab's file in the tree, opening the folders it is in.
    fn select_active_in_tree(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active_tree_id(cx) else { return };
        // expand its folders (remembered, so a rebuild keeps them open), scroll to it, select it
        let mut dir = id.as_ref();
        while let Some((d, _)) = dir.rsplit_once('/') {
            self.expanded.insert(format!("dir:{d}"));
            dir = d;
        }
        self.tree.update(cx, |t, cx| {
            t.reveal_item(&id, ScrollStrategy::Center, cx);
            if let Some(ix) = t.index_of(&id) {
                t.set_selected_index(Some(ix), cx);
            }
        });
    }

    // ---- tabs -----------------------------------------------------------------------

    /// Opens a note: focuses its tab if already open, else replaces the active tab (or adds one).
    /// The path may lie outside the vault (a file named on the command line): it is edited and
    /// saved like any note, but not indexed, not in the tree and not in the saved workspace.
    pub fn open_path(&mut self, path: PathBuf, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) -> Entity<Editor> {
        self.close_preview();
        if let Some(ix) = self.tabs.iter().position(|t| t.editor().is_some_and(|e| e.read(cx).path == path)) {
            self.activate(ix, window, cx);
            if let Some(e) = self.tabs[ix].editor() {
                return e.clone();
            }
        }
        let editor = self.new_editor(path, window, cx);
        self.put_tab(Tab::Note(editor.clone()), new_tab, cx);
        let f = editor.read(cx).focus.clone();
        window.focus(&f, cx);
        self.select_active_in_tree(cx);
        self.note_recent(cx);
        cx.notify();
        editor
    }

    /// An editor for `path`, showing what other panes have of it.
    fn new_editor(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Entity<Editor> {
        let vault = self.vault.clone();
        log::info!("opened {}", self.rel(&path));
        let editor = cx.new(|cx| Editor::open(path, vault, window, cx));
        // released once its tab is gone, however that was closed
        App::observe_release(cx, &editor, |e: &mut Editor, _| log::info!("closed {}", e.vault.borrow().relative(&e.path))).detach();
        self._subs.push(cx.subscribe_in(&editor, window, Self::on_editor_event));
        self._subs.push(cx.observe(&editor, Self::sync_panes));
        // the note may already be open, with unsaved edits, in another pane: start from those
        if let Some(peer) = self.all_editors().into_iter().find(|o| *o != editor && o.read(cx).path == editor.read(cx).path) {
            let text = peer.read(cx).doc.text();
            if let Some((r, t)) = tephra_core::Document::diff(&editor.read(cx).doc.text(), &text) {
                editor.update(cx, |e, cx| e.apply_remote(r, &t, cx));
            }
            let v = editor.read(cx).doc.version();
            self.synced.insert(editor.entity_id(), v);
        }
        editor
    }

    /// Adds a tab, or shows `tab` in place of the active one, which is saved and goes into the
    /// tab's history.
    fn put_tab(&mut self, tab: Tab, new_tab: bool, cx: &mut Context<Self>) {
        self.overlay = None;
        if new_tab || self.tabs.is_empty() {
            self.tabs.push(tab);
            self.active = self.tabs.len() - 1;
            return;
        }
        let old = self.tabs[self.active].clone();
        old.save(cx);
        let mut history = self.histories.remove(&old.key()).unwrap_or_default();
        history.visit(old.place(cx));
        self.histories.insert(tab.key(), history);
        self.tabs[self.active] = tab;
        self.forget_closed_tabs();
    }

    fn forget_closed_tabs(&mut self) {
        let open: HashSet<EntityId> = self.tabs.iter().chain(self.parked.values().flat_map(|(tabs, _)| tabs)).map(Tab::key).collect();
        self.histories.retain(|k, _| open.contains(k));
    }

    /// Steps through what the active tab has shown.
    pub(crate) fn go(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.tabs.get(self.active).cloned() else { return };
        let Some(mut history) = self.histories.remove(&old.key()) else { return };
        self.close_preview();
        let root = self.vault.borrow().root.clone();
        let kinds: HashSet<String> = cx.try_global::<PluginHost>().map(|h| h.reg.tab_views.iter().map(|(_, t)| t.id.clone()).collect()).unwrap_or_default();
        let place = history.step(back, old.place(cx), |p| match p {
            Place::File { path, .. } => path.is_file(),
            Place::View { kind, arg } => kinds.contains(kind) && (kind != crate::image_view::VIEW || arg.as_ref().is_some_and(|a| root.join(a).is_file())),
        });
        let tab = match place {
            Some(Place::File { path, mode, caret, scroll }) => {
                old.save(cx);
                let editor = self.new_editor(path, window, cx);
                editor.update(cx, |e, cx| e.restore_position(mode, caret, scroll, cx));
                Some(Tab::Note(editor))
            }
            Some(Place::View { kind, arg }) => self.new_view(&kind, arg, window, cx).map(Tab::View),
            None => None,
        };
        let tab = tab.unwrap_or_else(|| old.clone());
        self.histories.insert(tab.key(), history);
        old.save(cx);
        let f = tab.focus(cx);
        self.tabs[self.active] = tab;
        window.focus(&f, cx);
        self.select_active_in_tree(cx);
        self.note_recent(cx);
        self.save_layout(cx);
        cx.notify();
    }

    /// Opens any vault file: images in an image tab, everything else in an editor (Markdown
    /// for notes, plain text for other files). Returns the editor, if one was opened.
    pub fn open_file(&mut self, path: PathBuf, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Editor>> {
        if path.is_dir() {
            return None; // a folder is never opened as a note
        }
        if !crate::embeds::is_image(&path) {
            return Some(self.open_path(path, new_tab, window, cx));
        }
        let rel = self.rel(&path);
        let arg = Some(rel);
        if let Some(ix) = self.tabs.iter().position(|t| matches!(t, Tab::View(v) if v.kind == crate::image_view::VIEW && v.arg == arg)) {
            self.activate(ix, window, cx);
            return None;
        }
        // like a note: replaces the active tab unless a new one was asked for
        self.close_preview();
        if let Some(view) = self.new_view(crate::image_view::VIEW, arg, window, cx) {
            let f = view.focus.clone();
            self.put_tab(Tab::View(view), new_tab, cx);
            window.focus(&f, cx);
            self.save_layout(cx);
        }
        self.select_active_in_tree(cx);
        cx.notify();
        None
    }

    /// Opens a vault file by vault path, placing the caret.
    pub fn open_rel(&mut self, rel: &str, at: OpenAt, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.vault.borrow().root.join(rel);
        let Some(ed) = self.open_file(path, new_tab, window, cx) else { return };
        match at {
            OpenAt::Keep => {}
            OpenAt::Offset(off) => ed.update(cx, |e, cx| {
                let off = e.doc.clamp(off);
                e.set_selection(tephra_core::Selection::caret(off), false, cx);
            }),
            OpenAt::Subpath(sub) => ed.update(cx, |e, cx| e.go_to_subpath(&sub, cx)),
        }
    }

    /// Creates a note (vault path; `.md` added; folders created) and opens it.
    pub fn create_and_open(&mut self, rel: &str, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        self.create_with_text(rel, "", new_tab, window, cx)
    }

    /// Like [`create_and_open`](Self::create_and_open), writing `text` into a note that doesn't
    /// exist yet (an existing note is opened unchanged).
    pub fn create_with_text(&mut self, rel: &str, text: &str, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let mut rel = rel.trim().trim_matches('/').to_string();
        if !is_note(&rel) {
            rel.push_str(".md");
        }
        if rel.split('/').any(|c| c.is_empty() || c == ".." || c.starts_with('.')) {
            return Err("names can't be empty or start with a dot".into());
        }
        let rel = as_on_disk(&self.vault.borrow().root, &rel);
        let path = self.vault.borrow().root.join(&rel);
        if !path.exists() {
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| failed("create", &rel, e))?;
            }
            {
                use std::io::Write as _;
                let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| failed("create", &rel, e))?;
                f.write_all(text.as_bytes()).map_err(|e| failed("write", &rel, e))?;
            }
            log::info!("created {rel}");
            self.vault.borrow_mut().index.refresh(&rel);
            self.rebuild_tree(cx);
            for t in self.all_editors() {
                t.update(cx, |e, cx| e.invalidate(cx));
            }
        }
        self.open_path(path, new_tab, window, cx);
        Ok(())
    }

    /// Opens a plugin's tab view in the focused pane (or focuses it, if already there).
    pub fn open_view(&mut self, id: &str, arg: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_preview();
        if let Some(ix) = self.tabs.iter().position(|t| matches!(t, Tab::View(v) if v.kind == id && v.arg == arg)) {
            self.activate(ix, window, cx);
            return;
        }
        let Some(view) = self.new_view(id, arg, window, cx) else { return };
        let focus = view.focus.clone();
        self.put_tab(Tab::View(view), true, cx);
        window.focus(&focus, cx);
        self.save_layout(cx);
        cx.notify();
    }

    /// A plugin's tab view; None when no plugin that is on has it.
    fn new_view(&self, id: &str, arg: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Option<ViewTab> {
        let t = cx.try_global::<PluginHost>().and_then(|h| h.reg.tab_views.iter().find(|(_, t)| t.id == id).map(|(_, t)| t.clone()))?;
        if id == crate::image_view::VIEW {
            log::info!("opened {}", arg.as_deref().unwrap_or_default());
        } else {
            log::debug!("opened view {id}");
        }
        let (view, focus) = (t.create)(arg.clone(), window, cx);
        let title = match (&arg, t.title_from_arg) {
            (Some(a), true) => a.rsplit('/').next().unwrap_or(a).to_string(),
            _ => t.title.clone(),
        };
        Some(ViewTab { kind: id.to_string(), arg, title: title.into(), view, focus })
    }

    /// Tabs of views whose plugin was turned off go away.
    fn prune_view_tabs(&mut self, cx: &App) {
        let kinds: HashSet<String> = cx.try_global::<PluginHost>().map(|h| h.reg.tab_views.iter().map(|(_, t)| t.id.clone()).collect()).unwrap_or_default();
        let keep = |t: &Tab| !matches!(t, Tab::View(v) if !kinds.contains(&v.kind));
        if self.tabs.iter().all(keep) && self.parked.values().all(|(ts, _)| ts.iter().all(keep)) {
            return;
        }
        self.tabs.retain(keep);
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        for (ts, a) in self.parked.values_mut() {
            ts.retain(keep);
            *a = (*a).min(ts.len().saturating_sub(1));
        }
    }

    /// Reveals a sidebar view (opening its sidebar) and hands it an argument.
    pub fn show_view(&mut self, id: &str, arg: Option<String>, cx: &mut Context<Self>) {
        let Some(v) = Self::views(cx, Side::Left).into_iter().chain(Self::views(cx, Side::Right)).find(|v| v.id == id) else { return };
        if let Some(a) = arg {
            self.view_args.insert(id.to_string(), a);
        }
        match v.side {
            Side::Left => self.left_view = Some(id.to_string()),
            Side::Right => self.right_view = Some(id.to_string()),
        }
        self.open_side(v.side);
        self.save_layout(cx);
        cx.notify();
    }

    fn note_recent(&mut self, cx: &mut Context<Self>) {
        if self.restoring {
            return; // the reopened notes are the ones already at the top of the list
        }
        let Some(e) = self.active_editor() else { return };
        let p = e.read(cx).path.clone();
        if !self.inside_vault(&p) {
            return; // files outside the vault are session-only, not in the recent list
        }
        let rel = self.rel(&p);
        self.recent.retain(|r| *r != rel);
        self.recent.insert(0, rel);
        self.recent.truncate(50);
        self.save_layout(cx);
    }

    // ---- layout (`.tephra/workspace.json`) --------------------------------------
    //
    // What the window has open, in the shape Obsidian's `.obsidian/workspace.json` uses (that
    // file stays read-only): splits of tab panes whose leaves are notes. See `workspace_state`.

    fn layout_path(&self) -> PathBuf {
        self.vault.borrow().root.join(".tephra/workspace.json")
    }

    fn load_layout(&mut self) {
        let Some(v) = crate::plugins::read_json(&self.layout_path()) else { return };
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
        self.left_view = s("leftView");
        self.right_view = s("rightView");
        self.sidebar = v.get("leftSidebar").and_then(|x| x.as_bool()).unwrap_or(true);
        self.side_widths = widths::SideWidths::from_json(&v);
        self.right_sidebar = v.get("rightSidebar").and_then(|x| x.as_bool()).unwrap_or(false);
        self.recent = v.get("recent").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        self.saved = Some(Saved {
            main: v.get("main").and_then(crate::workspace_state::from_json),
            active: v.get("active").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
        });
        // as `save_layout` writes it, so that an unchanged layout is not written again
        *self.saved_json.borrow_mut() = serde_json::to_string_pretty(&v).ok();
    }

    fn save_layout(&self, cx: &App) {
        // benchmarks and UI tests run on throwaway copies, but never write while measuring
        if workspace_off() || self.restoring {
            return;
        }
        let mut v = serde_json::json!({
            "leftSidebar": self.sidebar, "leftView": self.left_view,
            "rightSidebar": self.right_sidebar, "rightView": self.right_view,
            "recent": self.recent,
        });
        self.side_widths.write_json(&mut v);
        // the panes and their tabs, when anything is open (an empty window has nothing to save)
        if let Some(main) = self.node_of_layout(&self.layout, cx) {
            v["main"] = crate::workspace_state::to_json(&main);
            v["active"] = serde_json::json!(self.pane_ids().iter().position(|p| *p == self.pane).unwrap_or(0));
        }
        // the window changes on every click in a pane; only a real change reaches the disk
        let text = serde_json::to_string_pretty(&v).unwrap_or_default();
        if self.saved_json.borrow().as_deref() == Some(text.as_str()) {
            return;
        }
        let p = self.layout_path();
        if crate::plugins::write_or_log(&p, &text) {
            *self.saved_json.borrow_mut() = Some(text);
        }
    }

    /// The arrangement as saved: each pane's tabs, empty panes left out.
    fn node_of_layout(&self, layout: &Layout, cx: &App) -> Option<Node> {
        match layout {
            Layout::Pane(id) => {
                let (tabs, active) = if *id == self.pane { (self.tabs.clone(), self.active) } else { self.parked.get(id).cloned().unwrap_or_default() };
                let leaves: Vec<Leaf> = tabs.iter().filter_map(|t| self.leaf_of(t, cx)).collect();
                if leaves.is_empty() {
                    return None;
                }
                Some(Node::Tabs { active: active.min(leaves.len() - 1), leaves })
            }
            Layout::Split { axis, children, .. } => {
                let children: Vec<Node> = children.iter().filter_map(|c| self.node_of_layout(c, cx)).collect();
                let direction = match axis {
                    Axis::Horizontal => Direction::Horizontal,
                    Axis::Vertical => Direction::Vertical,
                };
                match children.len() {
                    0 => None,
                    1 => children.into_iter().next(),
                    _ => Some(Node::Split { direction, children }),
                }
            }
        }
    }

    fn leaf_of(&self, tab: &Tab, cx: &App) -> Option<Leaf> {
        Some(match tab {
            Tab::Note(e) => {
                let e = e.read(cx);
                // a file outside the vault is not saved in the workspace: its paths are all
                // vault-relative (`workspace_state::in_vault` refuses anything else on load)
                if !self.inside_vault(&e.path) {
                    return None;
                }
                Leaf::File { path: self.rel(&e.path), mode: e.mode }
            }
            Tab::View(v) => Leaf::View { view: v.kind.clone(), arg: v.arg.clone() },
        })
    }

    /// The layout tree a saved node names, handing out pane ids and collecting each pane's tabs
    /// (and its active one).
    fn layout_of(node: &Node, next: &mut usize, panes: &mut Vec<SavedPane>) -> Option<Layout> {
        let id = *next;
        *next += 1;
        match node {
            Node::Tabs { active, leaves } => {
                panes.push(SavedPane { id, active: *active, leaves: leaves.clone() });
                Some(Layout::Pane(id))
            }
            Node::Split { direction, children } => {
                let axis = match direction {
                    Direction::Horizontal => Axis::Horizontal,
                    Direction::Vertical => Axis::Vertical,
                };
                let children: Vec<Layout> = children.iter().filter_map(|c| Self::layout_of(c, next, panes)).collect();
                match children.len() {
                    0 => None,
                    1 => children.into_iter().next(),
                    _ => Some(Layout::Split { id, axis, children }),
                }
            }
        }
    }

    /// Reopens the notes, images and plugin views the last run had open, in the same panes, with
    /// the same active tab and view mode. Files that are gone are dropped (and are then saved
    /// away); the bench and the very first start (no file) open nothing.
    fn restore_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.saved.take() else { return };
        if workspace_off() {
            return; // measurements always see the same thing: one note, opened by its argument
        }
        let Some(mut main) = saved.main else { return };
        let root = self.vault.borrow().root.clone();
        crate::workspace_state::retain_existing(&mut main, &root);
        if main.is_empty() {
            return;
        }
        let mut panes: Vec<SavedPane> = Vec::new();
        let mut next = 0;
        let Some(layout) = Self::layout_of(&main, &mut next, &mut panes) else { return };
        let Some(first) = panes.first().map(|p| p.id) else { return };
        self.restoring = true;
        // the first pane is the focused one; the others wait in `parked` until they are focused
        self.layout = layout;
        self.pane = first;
        self.tabs = Vec::new();
        self.active = 0;
        self.parked = panes[1..].iter().map(|p| (p.id, (Vec::new(), 0))).collect();
        self.next_pane = next + 2;
        for p in &panes {
            self.focus_pane(p.id, window, cx);
            for leaf in &p.leaves {
                self.restore_leaf(leaf, window, cx);
            }
            self.active = p.active.min(self.tabs.len().saturating_sub(1));
        }
        // the pane that had the focus
        let pane = panes.get(saved.active.min(panes.len() - 1)).map(|p| p.id).unwrap_or(0);
        self.focus_pane(pane, window, cx);
        self.restoring = false;
        self.save_layout(cx);
        cx.notify();
    }

    fn restore_leaf(&mut self, leaf: &Leaf, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.vault.borrow().root.clone();
        match leaf {
            // one tab each: the restored tabs are the pane's own
            Leaf::File { path, mode } => {
                if let Some(e) = self.open_file(root.join(path), true, window, cx) {
                    e.update(cx, |e, _| e.mode = *mode);
                }
            }
            Leaf::View { view, arg } => self.open_view(view, arg.clone(), window, cx),
        }
    }

    pub(crate) fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_preview();
        self.overlay = None;
        if ix < self.tabs.len() {
            self.active = ix;
            let f = self.tabs[ix].focus(cx);
            window.focus(&f, cx);
            self.select_active_in_tree(cx);
            self.note_recent(cx);
            self.save_layout(cx);
            cx.notify();
        }
    }

    pub(crate) fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        let t = self.tabs[ix].clone();
        t.save(cx);
        self.tabs.remove(ix);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
        if self.tabs.is_empty() {
            if self.pane_ids().len() > 1 {
                self.close_pane(window, cx); // an emptied split pane goes away
            } else {
                window.focus(&self.focus, cx);
            }
        } else {
            let a = self.active;
            self.activate(a, window, cx);
        }
        self.save_layout(cx);
        cx.notify();
    }

    /// Shows (after a short delay) or hides the hover preview of a vault note for a sidebar row.
    pub fn preview_link(&mut self, target: Option<(String, String)>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((rel, sub)) = target else {
            self.preview_pending = None;
            if self.preview.take().is_some() {
                cx.notify();
            }
            return;
        };
        let key = format!("{rel}#{sub}");
        if self.preview.as_ref().is_some_and(|p| p.key == key) || self.preview_pending.as_ref() == Some(&key) {
            return;
        }
        if self.preview.take().is_some() {
            cx.notify();
        }
        self.preview_pending = Some(key.clone());
        cx.spawn(async move |ws, cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            let _ = ws.update(cx, |ws, cx| {
                if ws.preview_pending.as_ref() != Some(&key) {
                    return;
                }
                ws.preview_pending = None;
                let Some(text) = ws.note_text(&rel, cx) else { return };
                let Some((snippet, first)) = crate::editor::preview::snippet(&text, &sub) else { return };
                let numbers = crate::editor::preview::numbers(&rel, &text, first, &ws.vault.borrow().index, cx);
                if std::env::var_os("TEPHRA_SCRIPT").is_some() {
                    println!("PREVIEW {key} {:?}", snippet.lines().next().unwrap_or(""));
                }
                ws.preview = Some(WsPreview { key, rel, at, text: text.into(), snippet, numbers });
                cx.notify();
            });
        })
        .detach();
    }

    /// Opening something ends any hover preview (its row or node may be gone now).
    fn close_preview(&mut self) {
        self.preview = None;
        self.preview_pending = None;
    }

    fn render_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.preview.as_ref()?;
        let vault = self.vault.clone();
        let path = vault.borrow().root.join(&p.rel);
        let md = crate::editor::render::MarkdownRenderer::new(Rc::new(move |t: &str| vault.borrow().resolve(t, &path))).with_note(p.rel.clone(), p.text.clone());
        let (snippet, numbers, at) = (p.snippet.clone(), p.numbers.clone(), p.at);
        Some(crate::editor::preview::card(&md, &snippet, numbers, at, window, cx))
    }

    /// Live sync: when a note's text changed in one pane, every other pane showing that note
    /// gets the difference at once (every keystroke, not only on save).
    fn sync_panes(&mut self, editor: Entity<Editor>, cx: &mut Context<Self>) {
        let (id, version, path) = {
            let e = editor.read(cx);
            (editor.entity_id(), e.doc.version(), e.path.clone())
        };
        if self.synced.get(&id) == Some(&version) {
            return;
        }
        self.synced.insert(id, version);
        let peers: Vec<Entity<Editor>> = self.all_editors().into_iter().filter(|o| *o != editor && o.read(cx).path == path).collect();
        if peers.is_empty() {
            return;
        }
        let text = editor.read(cx).doc.text();
        for p in peers {
            let Some((range, new)) = tephra_core::Document::diff(&p.read(cx).doc.text(), &text) else { continue };
            p.update(cx, |e, cx| e.apply_remote(range, &new, cx));
            let v = p.read(cx).doc.version();
            self.synced.insert(p.entity_id(), v);
        }
    }

    fn on_editor_event(&mut self, editor: &Entity<Editor>, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            EditorEvent::Saved(p) => {
                // a file outside the vault (opened from the command line) is written like any
                // other, but stays out of the vault's index and the plugin listeners
                if self.inside_vault(p) {
                    let rel = self.rel(p);
                    let old = self.vault.borrow().index.text(&rel).map(String::from);
                    self.vault.borrow_mut().index.refresh(&rel);
                    if self.sort.uses_times() {
                        self.rebuild_tree(cx); // the note's modified time moved it
                    }
                    let new = editor.read(cx).doc.text();
                    for l in Self::listeners(cx) {
                        l.modified(&rel, old.as_deref(), &new, false, cx);
                    }
                }
                // the same note open in another pane: show what was just saved
                for other in self.all_editors() {
                    if other != *editor && other.read(cx).path == *p {
                        other.update(cx, |e, cx| e.on_disk_changed(cx));
                    }
                }
            }
            EditorEvent::ModeChanged => self.save_layout(cx),
            EditorEvent::OpenLink { target, new_tab } => {
                let from = editor.read(cx).path.clone();
                let sub = target.split_once('#').map(|(_, s)| s.to_string());
                let resolved = self.vault.borrow().resolve(target, &from);
                let path = match resolved {
                    Some(p) => p,
                    None => match self.create_note_for_link(target, &from) {
                        Ok(p) => {
                            self.rebuild_tree(cx);
                            for t in self.all_editors() {
                                t.update(cx, |e, cx| e.invalidate(cx)); // the link is no longer unresolved
                            }
                            p
                        }
                        Err(e) => {
                            log::error!("could not create a note for a link: {e}");
                            editor.update(cx, |ed, cx| {
                                ed.status = Some(format!("Could not create \"{target}\": {e}").into());
                                cx.notify();
                            });
                            return;
                        }
                    },
                };
                let ed = if path == from {
                    editor.clone()
                } else {
                    match self.open_file(path, *new_tab, window, cx) {
                        Some(e) => e,
                        None => return, // an image
                    }
                };
                if let Some(sub) = sub.filter(|s| !s.is_empty()) {
                    ed.update(cx, |e, cx| e.go_to_subpath(&sub, cx));
                }
            }
        }
    }

    /// Ctrl+click on an unresolved link: create the note at the vault root (Obsidian's default
    /// location) or where the link in the note `from` says, including any folders in the link.
    fn create_note_for_link(&mut self, target: &str, from: &Path) -> std::io::Result<PathBuf> {
        let rel = new_note_path(target, &self.rel(from)).ok_or_else(|| std::io::Error::other("the link contains an invalid name"))?;
        let rel = as_on_disk(&self.vault.borrow().root, &rel);
        let path = self.vault.borrow().root.join(&rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        log::info!("created {rel}");
        self.vault.borrow_mut().index.refresh(&rel);
        Ok(path)
    }

    /// Asks for a name, then creates that empty note in `folder` (vault-relative) and opens it
    /// in a new tab. The name starts as a free "Untitled" ("Untitled 1"…), selected.
    pub(crate) fn new_note_in(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.vault.borrow().root.join(folder);
        let mut name = "Untitled".to_string();
        let mut n = 1;
        while dir.join(format!("{name}.md")).exists() {
            name = format!("Untitled {n}");
            n += 1;
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        input.update(cx, |s, cx| s.select_all(window, cx));
        let weak = cx.entity().downgrade();
        let focus = input.read(cx).focus_handle(cx);
        let folder = folder.to_string();
        window.open_dialog(cx, move |dialog, _, _| {
            let input = input.clone();
            let weak = weak.clone();
            let folder = folder.clone();
            dialog
                .title("New note")
                .child(Input::new(&input))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().child(Button::new("cancel").label("Cancel").outline()))
                        .child(DialogAction::new().child(Button::new("ok").label("Create").primary())),
                )
                .on_ok(move |_, window, cx| {
                    let name = input.read(cx).value().to_string();
                    let res = weak.update(cx, |ws, cx| ws.create_note(&folder, &name, window, cx));
                    match res {
                        Ok(Err(e)) => {
                            window.push_notification(e, cx);
                            false
                        }
                        _ => true,
                    }
                })
        });
        window.focus(&focus, cx);
    }

    /// Creates the empty note `name` (".md" added when missing) in `folder` and opens it.
    pub(crate) fn create_note(&mut self, folder: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let name = file_name_input(name)?;
        let name = if name.to_lowercase().ends_with(".md") { name } else { format!("{name}.md") };
        let dir = self.vault.borrow().root.join(folder);
        let path = dir.join(as_on_disk(&dir, &name));
        if path.exists() {
            return Err(format!("\"{name}\" already exists."));
        }
        std::fs::create_dir_all(&dir).and_then(|_| std::fs::OpenOptions::new().write(true).create_new(true).open(&path)).map_err(|e| format!("Could not create \"{name}\": {}", failed("create", &name, e)))?;
        let rel = self.rel(&path);
        log::info!("created {rel}");
        self.vault.borrow_mut().index.refresh(&rel);
        self.rebuild_tree(cx);
        self.open_path(path, true, window, cx);
        Ok(())
    }

    // ---- file operations --------------------------------------------------------------

    fn notify_status(&self, msg: impl Into<SharedString>, cx: &mut Context<Self>) {
        let msg = msg.into();
        println!("STATUS {msg}");
        if let Some(e) = self.active_editor() {
            e.update(cx, |e, cx| {
                e.status = Some(msg.clone());
                cx.notify();
                // informational: hide after a moment unless something else replaced it
                cx.spawn(async move |e, cx| {
                    cx.background_executor().timer(Duration::from_millis(2500)).await;
                    let _ = e.update(cx, |e, cx| {
                        if e.status.as_ref() == Some(&msg) {
                            e.status = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            });
        }
    }

    /// Renames or moves a file or folder (vault paths) and rewrites every link that pointed at
    /// what moved, so links keep working.
    pub fn rename_path(&mut self, old: &str, new: &str, cx: &mut Context<Self>) -> Result<(usize, usize), String> {
        let new = new.trim().trim_matches('/').to_string();
        if new.is_empty() || new.split('/').any(|c| c.is_empty() || c == "." || c == ".." || c.starts_with('.')) {
            return Err("names can't be empty or start with a dot".into());
        }
        if new == old {
            return Ok((0, 0));
        }
        let root = self.vault.borrow().root.clone();
        let new = match new.rsplit_once('/') {
            Some((folder, name)) => format!("{}/{name}", as_on_disk(&root, folder)),
            None => new,
        };
        let there = as_on_disk(&root, &new);
        let (old_abs, new_abs) = (root.join(old), root.join(&new));
        if there != old && taken(&old_abs, &root.join(&there)) {
            return Err(format!("\"{new}\" already exists"));
        }
        // 1. unsaved edits first, so the index (and the plan's byte ranges) match the disk
        for e in &self.all_editors() {
            e.update(cx, |e, cx| e.save(cx));
        }
        if self.all_editors().iter().any(|e| e.read(cx).doc.is_dirty()) {
            return Err("a note has unsaved changes that could not be saved".into());
        }
        // 2. which files move, and the link edits that keeps links intact
        let moves: Vec<(String, String)> = if old_abs.is_dir() {
            let prefix = format!("{old}/");
            self.vault.borrow().index.files().filter(|f| f.starts_with(&prefix)).map(|f| (f.clone(), format!("{new}/{}", &f[prefix.len()..]))).collect()
        } else {
            vec![(old.to_string(), new.clone())]
        };
        let plan = self.vault.borrow_mut().index.current_rename_plan(&moves);
        // 3. move on disk
        if let Some(parent) = new_abs.parent() {
            std::fs::create_dir_all(parent).map_err(|e| failed("rename", old, e))?;
        }
        std::fs::rename(&old_abs, &new_abs).map_err(|e| failed("rename", old, e))?;
        for e in &self.all_editors() {
            let p = e.read(cx).path.clone();
            let rel = self.rel(&p);
            if let Some((_, n)) = moves.iter().find(|(o, _)| *o == rel) {
                let np = root.join(n);
                e.update(cx, |e, cx| e.set_path(np, cx));
            }
        }
        // image tabs follow their files
        let root2 = root.clone();
        let mut replaced: Vec<(EntityId, EntityId)> = Vec::new();
        let mut retarget = |t: &mut Tab, cx: &mut Context<Self>| {
            let Tab::View(v) = t else { return };
            if v.kind != crate::image_view::VIEW {
                return;
            }
            let Some((_, n)) = v.arg.as_ref().and_then(|a| moves.iter().find(|(o, _)| o == a)) else { return };
            let view = cx.new(|cx| crate::image_view::ImageView::new(root2.join(n), cx));
            replaced.push((v.view.entity_id(), view.entity_id()));
            v.focus = view.read(cx).focus_handle(cx);
            v.view = view.into();
            v.title = n.rsplit('/').next().unwrap_or(n).to_string().into();
            v.arg = Some(n.clone());
        };
        let mut tabs = std::mem::take(&mut self.tabs);
        tabs.iter_mut().for_each(|t| retarget(t, cx));
        self.tabs = tabs;
        let mut parked = std::mem::take(&mut self.parked);
        for (ts, _) in parked.values_mut() {
            ts.iter_mut().for_each(|t| retarget(t, cx));
        }
        self.parked = parked;
        for (old, new) in replaced {
            if let Some(h) = self.histories.remove(&old) {
                self.histories.insert(new, h);
            }
        }
        for h in self.histories.values_mut() {
            h.renamed(&root, &moves);
        }
        // 4. rewrite links: through the editor if the note is open, else straight to disk
        let (links, failures) = self.apply_note_edits(&plan, cx);
        log::info!("renamed {old} to {new} ({links} link(s) in {} note(s) updated)", plan.len());
        // 5. re-index, tell plugins (bookmarks), keep the recent list pointing at the files
        let fresh = tephra_core::index::VaultIndex::build(&root);
        self.vault.borrow_mut().index = fresh;
        for r in self.recent.iter_mut() {
            if let Some((_, n)) = moves.iter().find(|(o, _)| o == r) {
                *r = n.clone();
            }
        }
        self.save_layout(cx);
        let listeners: Vec<_> = cx.try_global::<PluginHost>().map(|h| h.reg.vault_listeners.iter().map(|(_, l)| l.clone()).collect()).unwrap_or_default();
        for l in listeners {
            l.renamed(old, &new, &moves, cx);
        }
        if old_abs.is_dir() || new_abs.is_dir() {
            // folders inside keep their open/closed state
            let (o, n) = (format!("dir:{old}"), format!("dir:{new}"));
            let moved: Vec<String> = self.expanded.iter().filter(|e| **e == o || e.starts_with(&format!("{o}/"))).cloned().collect();
            for e in moved {
                self.expanded.remove(&e);
                self.expanded.insert(format!("{n}{}", &e[o.len()..]));
            }
            self.expanded.insert(n);
        }
        self.rebuild_tree(cx);
        for e in &self.all_editors() {
            e.update(cx, |e, cx| e.invalidate(cx));
        }
        cx.notify();
        if failures.is_empty() {
            Ok((links, plan.len()))
        } else {
            Err(format!("moved, but links in {} could not be updated: {}", crate::ui::counted(failures.len(), "note"), failures.join(", ")))
        }
    }

    fn listeners(cx: &App) -> Vec<Rc<dyn crate::plugins::VaultListener>> {
        cx.try_global::<PluginHost>().map(|h| h.reg.vault_listeners.iter().map(|(_, l)| l.clone()).collect()).unwrap_or_default()
    }

    /// Applies edits to notes: through the editor when the note is open (undoable, saved at
    /// once), else on disk with the usual "never overwrite a newer file" check. Returns the
    /// number of edits and the notes that could not be written.
    fn apply_note_edits(&mut self, plan: &[tephra_core::index::NoteEdit], cx: &mut Context<Self>) -> (usize, Vec<String>) {
        let root = self.vault.borrow().root.clone();
        let mut n = 0;
        let mut failures = Vec::new();
        for edit in plan {
            n += edit.edits.len();
            let path = root.join(&edit.note);
            if let Some(e) = self.all_editors().iter().find(|e| e.read(cx).path == path) {
                e.update(cx, |e, cx| e.apply_edits(&edit.edits, cx));
                continue;
            }
            let res = tephra_core::file::load(&path).and_then(|l| {
                let text = tephra_core::index::apply_edits(&l.text, &edit.edits);
                tephra_core::file::save(&path, &text, Some(l.disk))
            });
            if !matches!(res, Ok(tephra_core::file::SaveOutcome::Saved(_) | tephra_core::file::SaveOutcome::Unchanged(_))) {
                let why = res.err().map_or("it changed on disk meanwhile".to_string(), |e| e.to_string());
                log::error!("could not update the links in {}: {why}", edit.note);
                failures.push(edit.note.clone());
            }
        }
        (n, failures)
    }

    /// Edits the text of several notes: through the editor when the note is open (undoable there,
    /// saved at once), else on disk with the usual "never overwrite a newer file" check. `edits`
    /// gets a note's path and current text; None: leave the note alone and report it.
    pub fn edit_notes(&mut self, notes: &[String], edits: &dyn Fn(&str, &str) -> Option<Edits>, cx: &mut Context<Self>) -> EditedNotes {
        use tephra_core::file::{load, save, DiskState, SaveOutcome};
        use tephra_core::index::apply_edits;
        let root = self.vault.borrow().root.clone();
        let mut done = EditedNotes::default();
        let mut on_disk = Vec::new();
        for note in notes {
            let path = root.join(note);
            let editor = self.all_editors().into_iter().find(|e| e.read(cx).path == path);
            let old = match &editor {
                Some(e) => {
                    // unsaved typing goes to disk first, and what is newer there is picked up
                    e.update(cx, |e, cx| {
                        e.save(cx);
                        e.on_disk_changed(cx);
                    });
                    if e.read(cx).doc.is_dirty() {
                        log::warn!("{note} not edited: it has changes that could not be saved");
                        done.failed.push(note.clone());
                        continue;
                    }
                    Ok((e.read(cx).doc.text(), None))
                }
                None => load(&path).map(|l| (l.text, Some(l.disk))),
            };
            let (old, disk) = match old {
                Ok(o) => o,
                Err(e) => {
                    log::error!("could not read {note}: {e}");
                    done.failed.push(note.clone());
                    continue;
                }
            };
            let Some(mut edits) = edits(note, &old) else {
                done.failed.push(note.clone());
                continue;
            };
            edits.retain(|(r, new)| old[r.clone()] != **new);
            if edits.is_empty() {
                continue;
            }
            let new = apply_edits(&old, &edits);
            let saved = match &editor {
                Some(e) => {
                    e.update(cx, |e, cx| e.apply_edits(&edits, cx));
                    if e.read(cx).doc.is_dirty() { Err("the editor could not save it".to_string()) } else { Ok(()) }
                }
                None => match save(&path, &new, disk) {
                    Ok(SaveOutcome::Saved(_) | SaveOutcome::Unchanged(_)) => Ok(()),
                    Ok(SaveOutcome::Conflict { .. }) => Err("it changed on disk meanwhile".into()),
                    Err(e) => Err(e.to_string()),
                },
            };
            if let Err(why) = saved {
                log::error!("could not edit {note}: {why}");
                done.failed.push(note.clone());
                continue;
            }
            done.count += edits.len();
            done.undo.push(NoteUndo { note: note.clone(), text: DiskState::of(new.as_bytes()), edits: tephra_core::replace::inverse(&old, &edits) });
            // an editor reports its own save
            if editor.is_none() {
                on_disk.push((note.clone(), old, new));
            }
        }
        let rels: Vec<String> = on_disk.iter().map(|(n, ..)| n.clone()).collect();
        self.vault.borrow_mut().index.refresh_batch(&rels);
        for l in Self::listeners(cx) {
            for (note, old, new) in &on_disk {
                l.modified(note, Some(old), new, false, cx);
            }
        }
        if self.sort.uses_times() {
            self.rebuild_tree(cx);
        }
        for e in &self.all_editors() {
            e.update(cx, |e, cx| e.invalidate(cx));
        }
        cx.notify();
        log::info!("{} edit(s) in {} note(s), {} note(s) failed", done.count, done.undo.len(), done.failed.len());
        done
    }

    /// Takes back [`Self::edit_notes`]. A note that changed since is left as it is and reported.
    pub fn undo_edits(&mut self, undo: &[NoteUndo], cx: &mut Context<Self>) -> EditedNotes {
        let notes: Vec<String> = undo.iter().map(|u| u.note.clone()).collect();
        let edits = |note: &str, text: &str| undo.iter().find(|u| u.note == note && u.text == tephra_core::file::DiskState::of(text.as_bytes())).map(|u| u.edits.clone());
        self.edit_notes(&notes, &edits, cx)
    }

    /// The current text of a note: the open editor's (unsaved edits included), else the disk's.
    pub fn note_text(&self, rel: &str, cx: &App) -> Option<String> {
        let path = self.vault.borrow().root.join(rel);
        match self.all_editors().iter().find(|e| e.read(cx).path == path) {
            Some(e) => Some(e.read(cx).doc.text()),
            None => tephra_core::file::read_text(&path).ok(),
        }
    }

    /// Replaces a note's whole text (through its editor if open). The note must exist.
    pub fn set_note_text(&mut self, rel: &str, text: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let path = self.vault.borrow().root.join(rel);
        if let Some(e) = self.all_editors().into_iter().find(|e| e.read(cx).path == path) {
            let len = e.read(cx).doc.len();
            e.update(cx, |e, cx| e.apply_edits(&[(0..len, text.to_string())], cx));
            return if e.read(cx).doc.is_dirty() { Err(format!("\"{rel}\" could not be saved")) } else { Ok(()) };
        }
        let l = tephra_core::file::load(&path).map_err(|e| failed("read", rel, e))?;
        match tephra_core::file::save(&path, text, Some(l.disk)) {
            Ok(tephra_core::file::SaveOutcome::Saved(_) | tephra_core::file::SaveOutcome::Unchanged(_)) => {
                self.vault.borrow_mut().index.refresh(rel);
                Ok(())
            }
            Ok(_) => {
                log::warn!("{rel} not saved: it changed on disk meanwhile");
                Err(format!("\"{rel}\" changed on disk in the meantime"))
            }
            Err(e) => Err(failed("save", rel, e)),
        }
    }

    /// Creates a note with `text` without opening it; returns its vault path (`.md` added).
    pub fn create_file(&mut self, rel: &str, text: &str, cx: &mut Context<Self>) -> Result<String, String> {
        let mut rel = rel.trim().trim_matches('/').to_string();
        if !is_note(&rel) {
            rel.push_str(".md");
        }
        if rel.split('/').any(|c| c.is_empty() || c == ".." || c.starts_with('.')) {
            return Err("names can't be empty or start with a dot".into());
        }
        let rel = as_on_disk(&self.vault.borrow().root, &rel);
        let path = self.vault.borrow().root.join(&rel);
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| failed("create", &rel, e))?;
        }
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| failed("create", &rel, e))?;
            f.write_all(text.as_bytes()).map_err(|e| failed("write", &rel, e))?;
        }
        log::info!("created {rel}");
        self.vault.borrow_mut().index.refresh(&rel);
        self.rebuild_tree(cx);
        for t in self.all_editors() {
            t.update(cx, |e, cx| e.invalidate(cx));
        }
        Ok(rel)
    }

    /// Merges note `src` into `dst` (note composer): the source text (its own links updated,
    /// then passed through `wrap`, e.g. a template) is added at the end of `dst` (or the
    /// start), every link to `src` is pointed at `dst`, and `src` goes to the trash. Returns the number of links updated.
    pub fn merge_notes(&mut self, src: &str, dst: &str, wrap: &dyn Fn(&str) -> String, prepend: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<usize, String> {
        if src == dst {
            return Err("a note cannot be merged into itself".into());
        }
        for e in &self.all_editors() {
            e.update(cx, |e, cx| e.save(cx));
        }
        if self.all_editors().iter().any(|e| e.read(cx).doc.is_dirty()) {
            return Err("a note has unsaved changes that could not be saved".into());
        }
        let plan = self.vault.borrow_mut().index.current_merge_plan(src, dst);
        // links inside the source move with its text: rewrite them in the text being merged
        let (src_plan, rest): (Vec<_>, Vec<_>) = plan.into_iter().partition(|e| e.note == src);
        let text = self.note_text(src, cx).ok_or_else(|| format!("cannot read \"{src}\""))?;
        let content = wrap(&match src_plan.first() {
            Some(e) => tephra_core::index::apply_edits(&text, &e.edits),
            None => text,
        });
        let (links, failures) = self.apply_note_edits(&rest, cx);
        if !failures.is_empty() {
            return Err(format!("links in {} could not be updated; nothing was merged", failures.join(", ")));
        }
        let old = self.note_text(dst, cx).ok_or_else(|| format!("cannot read \"{dst}\""))?;
        let joined = |a: &str, b: &str| if a.is_empty() { b.to_string() } else if b.is_empty() { a.to_string() } else { format!("{}\n\n{}", a.trim_end_matches(['\n', '\r']), b) };
        let new = if prepend { joined(&content, &old) } else { joined(&old, &content) };
        self.set_note_text(dst, &new, cx)?;
        log::info!("merged {src} into {dst}");
        self.delete_path(src, window, cx)?;
        let root = self.vault.borrow().root.clone();
        self.open_path(root.join(dst), false, window, cx);
        Ok(links + src_plan.first().map_or(0, |e| e.edits.len()))
    }

    /// Moves a file or folder to the system trash (Obsidian's default), closing its tabs.
    pub fn delete_path(&mut self, rel: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let root = self.vault.borrow().root.clone();
        let abs = root.join(rel);
        // tabs of it in other panes go first (saving disabled: the file is going away)
        for (tabs, active) in self.parked.values_mut() {
            tabs.retain(|t| {
                let Some(e) = t.editor() else { return true };
                let gone = e.read(cx).path.starts_with(&abs);
                if gone {
                    e.update(cx, |e, _| e.disable_saving());
                }
                !gone
            });
            *active = (*active).min(tabs.len().saturating_sub(1));
        }
        let doomed: Vec<usize> = self.tabs.iter().enumerate().filter(|(_, t)| t.editor().is_some_and(|e| e.read(cx).path.starts_with(&abs))).map(|(i, _)| i).collect();
        for &i in doomed.iter().rev() {
            if let Some(e) = self.tabs[i].editor() {
                e.update(cx, |e, _| e.disable_saving());
            }
            self.close_tab(i, window, cx);
        }
        // image tabs of what is going away close
        let gone = |t: &Tab| matches!(t, Tab::View(v) if v.kind == crate::image_view::VIEW && v.arg.as_ref().is_some_and(|a| a == rel || a.starts_with(&format!("{rel}/"))));
        for (tabs, active) in self.parked.values_mut() {
            tabs.retain(|t| !gone(t));
            *active = (*active).min(tabs.len().saturating_sub(1));
        }
        while let Some(i) = self.tabs.iter().position(gone) {
            self.close_tab(i, window, cx);
        }
        trash::delete(&abs).map_err(|e| failed("move to the trash", rel, e))?;
        log::info!("moved {rel} to the trash");
        let fresh = tephra_core::index::VaultIndex::build(&root);
        self.vault.borrow_mut().index = fresh;
        let prefix = format!("{rel}/");
        self.recent.retain(|r| r != rel && !r.starts_with(&prefix));
        self.save_layout(cx);
        let listeners: Vec<_> = cx.try_global::<PluginHost>().map(|h| h.reg.vault_listeners.iter().map(|(_, l)| l.clone()).collect()).unwrap_or_default();
        for l in listeners {
            l.deleted(rel, cx);
        }
        self.rebuild_tree(cx);
        for e in &self.all_editors() {
            e.update(cx, |e, cx| e.invalidate(cx));
        }
        cx.notify();
        Ok(())
    }

    fn create_folder(&mut self, rel: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let rel = rel.trim().trim_matches('/');
        if rel.is_empty() || rel.split('/').any(|c| c.is_empty() || c == ".." || c.starts_with('.')) {
            return Err("names can't be empty or start with a dot".into());
        }
        let abs = self.vault.borrow().root.join(rel);
        std::fs::create_dir_all(&abs).map_err(|e| failed("create folder", rel, e))?;
        log::info!("created folder {rel}");
        // empty folders have no files in the index; keep it visible via a placeholder-free rebuild
        self.expanded.insert(format!("dir:{rel}"));
        self.rebuild_tree(cx);
        Ok(())
    }

    /// Renames a note or folder in place: only its name is edited (moving is drag and drop).
    fn rename_dialog(&mut self, rel: String, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (parent, file) = match rel.rsplit_once('/') {
            Some((p, f)) => (p.to_string(), f.to_string()),
            None => (String::new(), rel.clone()),
        };
        let note = !folder && is_note(&rel);
        let shown = if note { file[..file.len() - 3].to_string() } else { file };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(shown));
        input.update(cx, |s, cx| s.select_all(window, cx));
        let weak = cx.entity().downgrade();
        let focus = input.read(cx).focus_handle(cx);
        window.open_dialog(cx, move |dialog, _, _| {
            let input = input.clone();
            let weak = weak.clone();
            let (rel, parent) = (rel.clone(), parent.clone());
            dialog
                .title(if folder { "Rename folder" } else { "Rename note" })
                .child(v_flex().gap_2().child(Input::new(&input)).child(div().text_xs().child("Links to it are updated.")))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().child(Button::new("cancel").label("Cancel").outline()))
                        .child(DialogAction::new().child(Button::new("ok").label("Rename").primary())),
                )
                .on_ok(move |_, window, cx| {
                    let mut name = match file_name_input(&input.read(cx).value()) {
                        Ok(n) => n,
                        Err(e) => {
                            window.push_notification(e, cx);
                            return false;
                        }
                    };
                    if note && !name.to_lowercase().ends_with(".md") {
                        name.push_str(".md");
                    }
                    let new = if parent.is_empty() { name } else { format!("{parent}/{name}") };
                    if new == rel {
                        return true;
                    }
                    let res = weak.update(cx, |ws, cx| ws.rename_path(&rel, &new, cx));
                    match res {
                        Ok(Ok((links, notes))) => {
                            let _ = weak.update(cx, |ws, cx| ws.notify_status(format!("Renamed. Updated {} in {}.", crate::ui::counted(links, "link"), crate::ui::counted(notes, "note")), cx));
                            true
                        }
                        Ok(Err(e)) => {
                            window.push_notification(format!("Rename failed: {e}"), cx);
                            false
                        }
                        Err(_) => true,
                    }
                })
        });
        window.focus(&focus, cx);
    }

    fn new_folder_dialog(&mut self, parent: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Folder name"));
        let weak = cx.entity().downgrade();
        let focus = input.read(cx).focus_handle(cx);
        window.open_dialog(cx, move |dialog, _, _| {
            let input = input.clone();
            let weak = weak.clone();
            let parent = parent.clone();
            dialog
                .title("New folder")
                .child(Input::new(&input))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().child(Button::new("cancel").label("Cancel").outline()))
                        .child(DialogAction::new().child(Button::new("ok").label("Create").primary())),
                )
                .on_ok(move |_, window, cx| {
                    let name = input.read(cx).value().to_string();
                    let rel = if parent.is_empty() { name } else { format!("{parent}/{name}") };
                    match weak.update(cx, |ws, cx| ws.create_folder(&rel, cx)) {
                        Ok(Err(e)) => {
                            window.push_notification(format!("Could not create folder: {e}"), cx);
                            false
                        }
                        _ => true,
                    }
                })
        });
        window.focus(&focus, cx);
    }

    fn delete_dialog(&mut self, rel: String, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let what = if folder { format!("the folder \"{rel}\" and everything in it") } else { format!("\"{rel}\"") };
        window.open_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            let rel = rel.clone();
            dialog
                .title("Delete")
                .child(format!("Move {what} to the system trash? You can restore it from the trash."))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().child(Button::new("cancel").label("Cancel").outline()))
                        .child(DialogAction::new().child(Button::new("ok").label("Move to trash").danger())),
                )
                .on_ok(move |_, window, cx| {
                    if let Ok(Err(e)) = weak.update(cx, |ws, cx| ws.delete_path(&rel, window, cx)) {
                        window.push_notification(format!("Could not delete: {e}"), cx);
                    }
                    true
                })
        });
    }

    // ---- watcher --------------------------------------------------------------------

    fn watch(&self, w: crate::watcher::VaultWatcher, cx: &mut Context<Self>) -> Rc<crate::watcher::VaultWatcher> {
        let w = Rc::new(w);
        let queue = w.clone();
        // files opened from outside the vault: their folders, watched while their tabs are open
        let outside = crate::watcher::FileWatcher::new().ok();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let changed = queue.drain();
            let alive = this.update(cx, |ws, cx| {
                if !changed.is_empty() {
                    ws.on_files_changed(&changed, cx);
                }
                if let Some(o) = &outside {
                    ws.on_outside_files_changed(o, cx);
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        w
    }

    /// Keeps `watcher` on the open files that lie outside the vault and hands their changes to
    /// their tabs, as `on_files_changed` does for vault notes (reload, or keep unsaved edits and
    /// report the conflict).
    fn on_outside_files_changed(&mut self, watcher: &crate::watcher::FileWatcher, cx: &mut Context<Self>) {
        let editors = self.all_editors();
        let mut files: Vec<PathBuf> = editors.iter().map(|e| e.read(cx).path.clone()).filter(|p| !self.inside_vault(p)).collect();
        files.sort();
        files.dedup();
        watcher.set_files(&files);
        let changed = watcher.drain();
        if changed.is_empty() {
            return;
        }
        for e in &editors {
            if changed.contains(&e.read(cx).path) {
                e.update(cx, |e, cx| e.on_disk_changed(cx));
            }
        }
    }

    fn on_files_changed(&mut self, rels: &[String], cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        let timing = std::env::var_os("TEPHRA_TIMING").is_some();
        let before = self.vault.borrow().index.files().count();
        let old: Vec<(String, Option<String>)> = rels.iter().filter(|r| is_note(r)).map(|r| (r.clone(), self.vault.borrow().index.text(r).map(String::from))).collect();
        self.vault.borrow_mut().index.refresh_batch(rels);
        let listeners = Self::listeners(cx);
        if !listeners.is_empty() {
            for (rel, before) in &old {
                let now = self.vault.borrow().index.text(rel).map(String::from);
                if let Some(now) = now.filter(|n| Some(n) != before.as_ref()) {
                    for l in &listeners {
                        l.modified(rel, before.as_deref(), &now, true, cx);
                    }
                }
            }
        }
        let root = self.vault.borrow().root.clone();
        for e in &self.all_editors() {
            let p = e.read(cx).path.clone();
            if rels.iter().any(|r| root.join(r) == p) {
                e.update(cx, |e, cx| e.on_disk_changed(cx));
            }
        }
        let after = self.vault.borrow().index.files().count();
        if before != after || self.sort.uses_times() || rels.iter().any(|r| !root.join(r).exists()) {
            self.rebuild_tree(cx);
        }
        // links may now resolve differently: repaint editors
        for e in &self.all_editors() {
            e.update(cx, |e, cx| e.invalidate(cx));
        }
        cx.notify();
        log::debug!("{} file(s) changed on disk, first {}, handled in {:.1} ms", rels.len(), rels.first().map_or("", String::as_str), t.elapsed().as_secs_f64() * 1000.0);
        if timing {
            eprintln!("TIMING files_changed {} paths ({:?}…) took {:.1} ms", rels.len(), rels.first(), t.elapsed().as_secs_f64() * 1000.0);
        }
    }

    // ---- rendering ------------------------------------------------------------------

    // ---- moving by drag and drop ------------------------------------------------

    /// The file-list row under `pos` (from the rows drawn last frame).
    fn row_at(&self, pos: Point<Pixels>) -> Option<String> {
        self.drag_rows.borrow().iter().find(|(b, _)| b.contains(&pos)).map(|(_, id)| id.clone())
    }

    fn drag_moved(&mut self, ev: &DragMoveEvent<TreeDrag>, cx: &mut Context<Self>) {
        let pos = ev.event.position;
        let inside = ev.bounds.contains(&pos);
        let drag = ev.drag(cx).clone();
        let row = if inside { self.row_at(pos) } else { None };
        let dest = if inside { Some(row.as_deref().map(file_drag::dest_of_row).unwrap_or_default()) } else { None };
        let dest = dest.filter(|d| file_drag::move_target(&drag.rel, drag.folder, d).is_some());
        if dest != self.drop_dest {
            self.drop_dest = dest;
            cx.notify();
        }
        // near the top or bottom edge: scroll, for as long as the pointer stays there
        let edge = px(28.);
        let scroll = if !inside {
            0.0
        } else if pos.y < ev.bounds.top() + edge {
            1.0
        } else if pos.y > ev.bounds.bottom() - edge {
            -1.0
        } else {
            0.0
        };
        if scroll != self.drag_scroll {
            let start = self.drag_scroll == 0.0;
            self.drag_scroll = scroll;
            if start && scroll != 0.0 {
                cx.spawn(async move |this, cx| loop {
                    cx.background_executor().timer(Duration::from_millis(30)).await;
                    let go = this.update(cx, |ws, cx| {
                        if ws.drag_scroll == 0.0 || !cx.has_active_drag() {
                            ws.drag_scroll = 0.0;
                            return false;
                        }
                        let h = ws.tree.read(cx).scroll_handle().0.borrow().base_handle.clone();
                        let (off, max) = (h.offset(), h.max_offset());
                        let y = (off.y + px(8. * ws.drag_scroll)).clamp(-max.y, px(0.));
                        h.set_offset(point(off.x, y));
                        cx.notify();
                        true
                    });
                    if !matches!(go, Ok(true)) {
                        break;
                    }
                })
                .detach();
            }
        }
        // resting on a closed folder opens it
        let hover = row.filter(|r| file_drag::is_dir_row(r) && !self.expanded.contains(r));
        if hover != self.drag_hover {
            self.drag_hover = hover.clone();
            if let Some(h) = hover {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(700)).await;
                    let _ = this.update(cx, |ws, cx| {
                        if ws.drag_hover.as_ref() == Some(&h) && cx.has_active_drag() {
                            ws.expanded.insert(h);
                            ws.rebuild_tree(cx);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
    }

    fn end_drag(&mut self) {
        self.drop_dest = None;
        self.drag_hover = None;
        self.drag_scroll = 0.0;
    }

    /// A file or folder dropped on the file list: moved into the folder under the pointer.
    fn dropped(&mut self, d: &TreeDrag, window: &mut Window, cx: &mut Context<Self>) {
        let dest = self.row_at(window.mouse_position()).map(|r| file_drag::dest_of_row(&r)).unwrap_or_default();
        self.end_drag();
        let Some(new) = file_drag::move_target(&d.rel, d.folder, &dest) else {
            cx.notify();
            return;
        };
        self.move_path(&d.rel, &new, &dest, window, cx);
    }

    /// Moves a file or folder into folder `dest` (`new` = its path there), links updated.
    pub(crate) fn move_path(&mut self, rel: &str, new: &str, dest: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !dest.is_empty() {
            self.expanded.insert(format!("dir:{dest}"));
        }
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        let to = if dest.is_empty() { "the vault's top folder".to_string() } else { format!("\"{dest}\"") };
        match self.rename_path(rel, new, cx) {
            Ok((links, notes)) => self.notify_status(format!("Moved \"{name}\" to {to}. Updated {} in {}.", crate::ui::counted(links, "link"), crate::ui::counted(notes, "note")), cx),
            Err(e) => window.push_notification(format!("Move failed: {e}"), cx),
        }
        cx.notify();
    }

    /// The file list.
    fn render_file_list(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let root = self.vault.borrow().root.clone();
        let target = self.menu_target.clone();
        let menu_ws = cx.entity().downgrade();
        let dragging = cx.has_active_drag();
        if !dragging {
            self.end_drag();
        }
        self.drag_rows.borrow_mut().clear();
        let rows = self.drag_rows.clone();
        let dest = self.drop_dest.clone();
        let drop_bg = cx.theme().primary.opacity(0.12);
        v_flex()
            .size_full()
            .px(crate::ui::r(10.))
            .child({
                let root_target = self.menu_target.clone();
                // right-click on empty space (below the items, also at the end of a long list):
                // the vault root
                div()
                    .id("file-list")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(self.drop_dest.as_deref() == Some(""), |d| d.bg(drop_bg))
                    .on_drag_move::<TreeDrag>(cx.listener(|ws, ev: &DragMoveEvent<TreeDrag>, _, cx| ws.drag_moved(ev, cx)))
                    .on_drop(cx.listener(|ws, d: &TreeDrag, window, cx| ws.dropped(d, window, cx)))
                    .child(
                    file_tree::file_tree(&self.tree, crate::ui::r(LIST_END), move |ix, entry, selected, cx| {
                        let item = entry.item();
                        let id = item.id.to_string();
                        let folder = entry.is_folder();
                        let conflict = !folder && is_sync_conflict(&id);
                        let icon = if folder {
                            if entry.is_expanded() { IconName::ChevronDown } else { IconName::ChevronRight }
                        } else if conflict {
                            IconName::TriangleAlert
                        } else {
                            IconName::FileText
                        };
                        let theme = cx.theme();
                        let (fg, muted, link, warn) = (theme.foreground, theme.muted_foreground, theme.link, theme.warning);
                        let weak = weak.clone();
                        let path = root.join(&id);
                        let rel = id.strip_prefix("dir:").unwrap_or(&id).to_string();
                        let drag = TreeDrag { rel, folder };
                        let chip = (item.label.clone(), icon.clone());
                        let highlighted = dest.as_deref().is_some_and(|d| file_drag::in_dest(&id, d));
                        let rows = rows.clone();
                        let row_id = id.clone();
                        let row = h_flex()
                            .gap(crate::ui::r(8.))
                            .text_size(crate::ui::r(13.5))
                            .text_color(if conflict { warn } else { fg })
                            // a second sign besides the row's colour
                            .when(selected && !folder, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(Icon::new(icon).small().when(!conflict, |i| i.text_color(if selected && !folder { link } else { muted })))
                            .child(item.label.clone())
                            .when(conflict, |d| d.child(div().text_xs().child("sync conflict")));
                        // notes preview on (Ctrl+)hover, like Obsidian's file explorer
                        let row = if !folder && is_note(&id) {
                            use crate::plugins::page_preview::PreviewOnHover as _;
                            div().id(SharedString::from(format!("tree-row:{id}"))).w_full().child(row).preview_on_hover(&WorkspaceHandle(weak.clone()), &id, "").into_any_element()
                        } else {
                            row.into_any_element()
                        };
                        ListItem::new(ix)
                            .relative()
                            .w_full()
                            .h(crate::ui::r(29.))
                            .rounded(crate::ui::r(6.))
                            .py_0()
                            .px_2()
                            .pl(crate::ui::r(16. * entry.depth() as f32 + 8.))
                            .child(row)
                            // an overlay, so it shows over the selected row's colour too
                            .when(highlighted, |li| li.child(div().absolute().top_0().left_0().size_full().bg(drop_bg)))
                            // while dragging, rows tell the list where they are (the drop
                            // folder is the one under the pointer)
                            .when(dragging, |li| {
                                li.child(
                                    canvas(move |b, _, _| rows.borrow_mut().push((b, row_id)), |_, _, _, _| {})
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full(),
                                )
                            })
                            .children(crate::script::probe(|| format!("tree:{id}"), cx))
                            .on_drag(drag, move |_, offset, _, cx| {
                                let (label, icon) = chip.clone();
                                cx.new(|_| TreeChip { label, icon, offset })
                            })
                            .when(!folder, |li| {
                                li.on_click(move |ev, window, cx| {
                                    let new_tab = ev.modifiers().secondary(cx);
                                    let p = path.clone();
                                    let _ = weak.update(cx, |ws, cx| {
                                        ws.open_file(p, new_tab, window, cx);
                                        // keys stay with the file list (Delete deletes the note);
                                        // a click in the note gives the editor the keyboard
                                        let f = ws.focus.clone();
                                        window.focus(&f, cx);
                                    });
                                })
                            })
                    }, move |entry, menu, cx| {
                        let id = entry.item().id.to_string();
                        let folder = entry.is_folder();
                        let rel = id.strip_prefix("dir:").unwrap_or(&id).to_string();
                        *target.borrow_mut() = Some((rel.clone(), folder));
                        let mut menu = menu
                            .when(!folder, |m| m.menu("Open in a new tab", Box::new(OpenInNewTab)))
                            .menu("New note here", Box::new(NewNote))
                            .menu("New folder here", Box::new(NewFolder))
                            .separator()
                            .menu("Rename…", Box::new(RenameItem))
                            .menu("Delete…", Box::new(DeleteItem));
                        let items: Vec<_> = cx.try_global::<PluginHost>().map(|h| h.reg.menu_items.iter().filter(|(_, m)| m.target == MenuTarget::File).map(|(_, m)| m.clone()).collect()).unwrap_or_default();
                        if !items.is_empty() {
                            menu = menu.separator();
                        }
                        for it in items {
                            let rel = rel.clone();
                            let weak = menu_ws.clone();
                            menu = menu.item(gpui_kit::component::menu::PopupMenuItem::new(it.label.clone()).on_click(move |_, window, cx| {
                                let editor = weak.upgrade().and_then(|ws| ws.read(cx).active_editor());
                                let mut ctx = crate::plugins::ActionCtx { window, cx, editor };
                                (it.run)(&mut ctx, Some(&rel));
                            }));
                        }
                        menu
                    }, cx),
                    )
                    .child(crate::touch::vertical_scroll_area())
                    .children(cx.has_global::<crate::script::Probes>().then(|| div().absolute().left_0().right_0().bottom_0().h(crate::ui::r(LIST_END)).children(crate::script::probe(|| "tree:end".to_string(), cx))))
                    .context_menu(move |menu, _, _| {
                        *root_target.borrow_mut() = None;
                        menu.menu("New note", Box::new(NewNote)).menu("New folder", Box::new(NewFolder))
                    })
            })
    }
}

impl Workspace {
    fn render_layout(&mut self, layout: &Layout, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match layout {
            Layout::Pane(id) => self.render_pane(*id, window, cx),
            Layout::Split { id, axis, children } => {
                let group = match axis {
                    Axis::Horizontal => gpui_kit::component::resizable::h_resizable(("split", *id)),
                    Axis::Vertical => gpui_kit::component::resizable::v_resizable(("split", *id)),
                };
                let kids: Vec<AnyElement> = children.iter().map(|c| self.render_layout(c, window, cx)).collect();
                let kids = kids.into_iter().enumerate().map(|(i, k)| {
                    // a strip along the divider before this pane, wide enough for a finger
                    let grip = div().absolute().top_0().left_0().child(crate::touch::mouse_drag_area(Some(*axis)));
                    let grip = match axis {
                        Axis::Horizontal => grip.h_full().w(px(10.)),
                        Axis::Vertical => grip.w_full().h(px(10.)),
                    };
                    gpui_kit::component::resizable::resizable_panel().child(k).when(i > 0, |p| p.child(grip))
                });
                group.children(kids).into_any_element()
            }
        }
    }

    /// One pane: its tab row, and the active tab with its header. A click anywhere in it focuses it.
    fn render_pane(&mut self, id: usize, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let focused = id == self.pane;
        let (tabs, active) = if focused { (self.tabs.clone(), self.active) } else { self.parked.get(&id).cloned().unwrap_or_default() };
        let split = self.pane_ids().len() > 1 && self.focus_mode.is_none();
        let current = tabs.get(active).cloned();
        let editor = current.as_ref().and_then(|t| t.editor().cloned());
        let framed = self.focus_mode.is_none();
        let tab_row = framed.then(|| self.render_tab_row(id, &tabs, active, cx));
        let header = editor.as_ref().filter(|_| framed).map(|e| self.render_note_header(id, e, cx));
        v_flex()
            .id(("pane", id))
            .relative()
            .size_full()
            .min_w_0()
            .capture_any_mouse_down(cx.listener(move |ws, _, w, cx| ws.focus_pane(id, w, cx)))
            .when(split && focused, |d| d.border_t_2().border_color(theme.primary.opacity(0.6)))
            .when(split && !focused, |d| d.border_t_2().border_color(theme.border))
            .child(self.measure_pane(id, cx))
            .children(tab_row)
            .children(header)
            .when(focused && editor.as_ref().is_some_and(|e| !e.read(cx).plain), |d| {
                let slots: Vec<_> = cx.try_global::<PluginHost>().map(|h| h.reg.toolbars.iter().map(|(_, t)| t.clone()).collect()).unwrap_or_default();
                let ctx = ViewCtx { editor: editor.clone(), workspace: WorkspaceHandle(cx.entity().downgrade()), vault: self.vault.clone(), active_note: editor.as_ref().map(|e| self.rel(&e.read(cx).path)), arg: None, width: self.pane_width(id) };
                d.children(slots.iter().filter(|t| t.shown).map(|t| (t.render)(&ctx, _window, cx)))
            })
            .child(match current {
                Some(Tab::Note(e)) => div().flex_1().min_h_0().child(e).into_any_element(),
                Some(Tab::View(v)) => div().flex_1().min_h_0().child(v.view).into_any_element(),
                // The message wraps to the pane's width and is clipped to it: as one unwrappable
                // line centred in a narrow pane it spilled over both sidebars.
                None => div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .px_4()
                    .child(div().w_full().text_center().text_color(theme.muted_foreground).child("No note is open. Choose one from the file list, or create a new note."))
                    .into_any_element(),
            })
            .into_any_element()
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        self.prune_view_tabs(cx);
        self.measure_window(window, cx);
        // focus mode shows the focused pane alone
        let layout = if self.focus_mode.is_some() { Layout::Pane(self.pane) } else { self.layout.clone() };
        let panes = self.render_layout(&layout, window, cx);
        let left = self.docked(Side::Left, window, cx);
        let right = self.docked(Side::Right, window, cx);
        let edges: Vec<AnyElement> = [(Side::Left, left.is_some()), (Side::Right, right.is_some())].into_iter().filter(|(_, shown)| *shown).map(|(s, _)| self.side_edge(s, cx)).collect();
        let overlay = self.render_overlay(window, cx);
        let status = if self.focus_mode.is_some() { None } else { self.render_status_line(cx) };
        let preview = self.render_preview(window, cx);
        div()
            .id("workspace")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(crate::touch::window_input())
            // Ctrl pressed or released over a link: replay the mouse position so the hover
            // handlers (editor, sidebars, graph) see the new keys and show or hide previews
            .on_modifiers_changed(|ev: &ModifiersChangedEvent, window, cx| {
                let (position, modifiers) = (window.mouse_position(), ev.modifiers);
                window.defer(cx, move |window, cx| {
                    window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), cx);
                });
            })
            .on_action(cx.listener(|ws, _: &CloseTab, w, cx| {
                let a = ws.active;
                ws.close_tab(a, w, cx)
            }))
            .on_action(cx.listener(|ws, _: &NextTab, w, cx| {
                let n = ws.tabs.len().max(1);
                let a = (ws.active + 1) % n;
                ws.activate(a, w, cx)
            }))
            .on_action(cx.listener(|ws, _: &PrevTab, w, cx| {
                let n = ws.tabs.len().max(1);
                let a = (ws.active + n - 1) % n;
                ws.activate(a, w, cx)
            }))
            .on_action(cx.listener(|_, _: &OpenSettings, w, cx| crate::settings_ui::open(w, cx)))
            .on_action(cx.listener(|ws, _: &ToggleRightSidebar, _, cx| ws.toggle_sidebar(Side::Right, cx)))
            .on_action(cx.listener(|ws, _: &ToggleSidebar, _, cx| ws.toggle_sidebar(Side::Left, cx)))
            // the side buttons of a mouse
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|ws, _, w, cx| ws.go(true, w, cx)))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Forward), cx.listener(|ws, _, w, cx| ws.go(false, w, cx)))
            .on_action(cx.listener(|ws, _: &NewNote, w, cx| {
                // from the tree's context menu: that folder; otherwise the vault root
                let target = ws.menu_target.borrow_mut().take();
                let folder = match target {
                    Some((p, true)) => p,
                    Some((p, false)) => p.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default(),
                    None => String::new(),
                };
                ws.new_note_in(&folder, w, cx)
            }))
            .on_action(cx.listener(|ws, _: &OpenInNewTab, w, cx| {
                let target = ws.menu_target.borrow_mut().take();
                if let Some((p, false)) = target {
                    let path = ws.vault.borrow().root.join(p);
                    ws.open_file(path, true, w, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &NewFolder, w, cx| {
                let target = ws.menu_target.borrow_mut().take();
                let parent = match target {
                    Some((p, true)) => p,
                    Some((p, false)) => p.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default(),
                    None => String::new(),
                };
                ws.new_folder_dialog(parent, w, cx)
            }))
            .on_action(cx.listener(|ws, _: &RenameItem, w, cx| {
                let target = ws.menu_target.borrow_mut().take();
                if let Some((p, folder)) = target {
                    ws.rename_dialog(p, folder, w, cx)
                }
            }))
            .on_action(cx.listener(|ws, _: &DeleteActive, w, cx| ws.delete_active(w, cx)))
            .on_action(cx.listener(|ws, _: &DeleteItem, w, cx| {
                let target = ws.menu_target.borrow_mut().take();
                if let Some((p, folder)) = target {
                    ws.delete_dialog(p, folder, w, cx)
                }
            }))
            .children(left)
            .child(v_flex().flex_1().min_w_0().h_full().child(div().flex_1().min_h_0().flex().child(panes)).children(status))
            .children(right)
            .children(edges)
            .children(overlay)
            .children(self.side_drag_listener(cx))
            .children(preview)
    }
}

/// Empty space after the last file, to right-click and drop on (at 100% interface scale).
const LIST_END: f32 = 48.0;

/// What follows the pointer while a file or folder is dragged.
struct TreeChip {
    label: SharedString,
    icon: IconName,
    /// Where the row was grabbed: the chip is drawn from there, so it sits by the pointer.
    offset: Point<Pixels>,
}

impl Render for TreeChip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let chip = h_flex()
            .gap_1p5()
            .px_2()
            .py_1()
            .rounded(px(4.))
            .bg(t.popover)
            .border_1()
            .border_color(t.border)
            .shadow_md()
            .text_size(crate::ui::r(13.))
            .child(Icon::new(self.icon.clone()).small())
            .child(self.label.clone());
        div().pl(self.offset.x + px(14.)).pt(self.offset.y + px(6.)).child(chip)
    }
}

/// The file list's order: ours (`fileSortOrder` in the app settings), else the one Obsidian's
/// file explorer uses in this vault (`.obsidian/workspace.json`, read only), else A to Z.
fn initial_sort_order(root: &Path, cx: &App) -> SortOrder {
    if let Some(o) = crate::app_settings::AppSettings::value(cx, "fileSortOrder").and_then(|v| v.as_str().and_then(SortOrder::from_id)) {
        return o;
    }
    fn find(v: &serde_json::Value) -> Option<SortOrder> {
        match v {
            serde_json::Value::Object(m) => {
                if m.get("type").and_then(|t| t.as_str()) == Some("file-explorer") {
                    if let Some(o) = m.get("state").and_then(|s| s.get("state").or(Some(s))).and_then(|s| s.get("sortOrder")).and_then(|o| o.as_str()).and_then(SortOrder::from_id) {
                        return Some(o);
                    }
                }
                m.values().find_map(find)
            }
            serde_json::Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    std::fs::read_to_string(root.join(".obsidian/workspace.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| find(&v)).unwrap_or_default()
}

/// Logs that `what` failed on `rel`, and gives the message shown for it.
fn failed(what: &str, rel: &str, e: impl std::fmt::Display) -> String {
    log::error!("could not {what} {rel}: {e}");
    e.to_string()
}

/// `TEPHRA_BENCH=1` (the typing benchmark) and `TEPHRA_NO_WORKSPACE=1` (`make perf`'s idle and
/// start-up runs) neither restore nor save `.tephra/workspace.json`: every run measures one note,
/// as the Obsidian baseline does, and measuring never rewrites the vault's saved window.
fn workspace_off() -> bool {
    std::env::var_os("TEPHRA_BENCH").is_some() || std::env::var_os("TEPHRA_NO_WORKSPACE").is_some()
}

/// Whether another file or folder is already at `new`. Where the file system ignores case or how
/// accents are written, `old` itself is found there when nothing else in its name changes.
fn taken(old: &Path, new: &Path) -> bool {
    if !new.exists() {
        return false;
    }
    let key = |p: &Path| name_key(&p.to_string_lossy());
    let listed = || new.parent().and_then(|d| std::fs::read_dir(d).ok()).is_some_and(|d| d.flatten().any(|e| Some(e.file_name().as_os_str()) == new.file_name()));
    key(old) != key(new) || listed()
}

/// A file or folder name typed by the user: trimmed, non-empty, no path separators.
fn file_name_input(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err("Enter a name.".into());
    }
    if name.contains(['/', '\\']) {
        return Err("A name can't contain / or \\. Drag a file onto a folder to move it.".into());
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::{as_on_disk, file_name_input, taken};

    #[test]
    fn typed_names_stay_names() {
        assert_eq!(file_name_input("  Plan  ").as_deref(), Ok("Plan"));
        assert!(file_name_input("").is_err());
        assert!(file_name_input("..").is_err());
        assert!(file_name_input("Sub/Plan").is_err(), "moving is not renaming");
        assert!(file_name_input("a\\b").is_err());
    }

    #[test]
    fn a_name_that_differs_only_in_case_may_belong_to_another_note() {
        let dir = std::env::temp_dir().join(format!("tephra-taken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("Città.md"), dir.join("CITTÀ.md"));
        std::fs::write(&a, "a").unwrap();
        assert!(!taken(&a, &b), "a case-only rename");
        assert!(!taken(&a, &dir.join("Other.md")));
        std::fs::write(dir.join("Other.md"), "").unwrap();
        assert!(taken(&a, &dir.join("Other.md")));
        std::fs::write(&b, "b").unwrap();
        if std::fs::read_to_string(&a).unwrap() == "a" {
            assert!(taken(&a, &b), "two notes on this file system");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_differs_only_in_its_accents_is_the_same_name() {
        let dir = std::env::temp_dir().join(format!("tephra-taken-accents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (nfc, nfd) = (dir.join("Citt\u{e0}.md"), dir.join("Citta\u{300}.md"));
        std::fs::write(&nfd, "a").unwrap();
        assert!(!taken(&nfd, &nfc), "only the way its accent is written changes");
        std::fs::write(dir.join("Other.md"), "").unwrap();
        assert!(taken(&dir.join("Other.md"), &dir.join(as_on_disk(&dir, "Citt\u{e0}.md"))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
