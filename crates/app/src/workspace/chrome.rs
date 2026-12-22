//! What frames the note: the sidebars, the tab row, the note's header and the status line.
//! `docs/ui-conventions.md` says what belongs in each.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::Disableable as _;

use super::*;
use crate::editor::ViewMode;
use crate::plugins::api::{NavItem, ToolbarSlot};
use crate::plugins::SidebarView;
use crate::ui::{p, r, segment, segments};
use crate::vaults::{self, OpenAs};

/// Height of the topmost row of each column, so that they line up.
const TOP: f32 = 44.0;
/// Narrower windows (at 100% interface scale) show the left (right) sidebar over the note instead of beside it.
const LEFT_FITS: f32 = 720.0;
const RIGHT_FITS: f32 = 1100.0;

/// The tabs of one sidebar that share a label, shown together.
struct Panel {
    label: &'static str,
    views: Vec<SidebarView>,
}

/// A tab at the top of a sidebar.
struct SideTab {
    label: &'static str,
    /// The view it shows; None = the files.
    view: Option<String>,
    /// Shown beside the label unless zero.
    count: usize,
}

/// How much of a note's header fits its pane.
#[derive(Clone, Copy, PartialEq)]
enum Room {
    /// View modes with their names.
    Wide,
    /// View modes as icons.
    Medium,
    /// View modes in the menu.
    Narrow,
}

impl Room {
    fn of(width: f32) -> Self {
        match width {
            w if w >= 620.0 => Room::Wide,
            w if w >= 420.0 => Room::Medium,
            _ => Room::Narrow,
        }
    }
}

const MODES: [(ViewMode, &str, Lucide, &str); 3] = [
    (ViewMode::LivePreview, "Edit", Lucide::Pencil, "Edit with a live preview"),
    (ViewMode::Reading, "Read", Lucide::BookOpen, "Reading view"),
    (ViewMode::Source, "Source", Lucide::Code, "Markdown source"),
];

/// The views of one sidebar, by tab, in plugin order, extra ones last. Views without a tab are
/// left out.
fn panels(views: &[SidebarView]) -> Vec<Panel> {
    let mut out: Vec<Panel> = Vec::new();
    for v in views.iter().filter(|v| !v.extra).chain(views.iter().filter(|v| v.extra)) {
        let Some(label) = v.tab else { continue };
        match out.iter_mut().find(|p| p.label == label) {
            Some(p) => p.views.push(v.clone()),
            None if v.extra => {}
            None => out.push(Panel { label, views: vec![v.clone()] }),
        }
    }
    out
}

/// `label` with the command's shortcut, as it is set now: "New note (Ctrl+N)".
fn tip(label: &str, command: &str, cx: &App) -> String {
    match shortcut(command, cx) {
        Some(k) => format!("{label} ({k})"),
        None => label.to_string(),
    }
}

fn shortcut(command: &str, cx: &App) -> Option<String> {
    cx.try_global::<PluginHost>()?.shortcut(command)
}

fn has_command(id: &str, cx: &App) -> bool {
    cx.try_global::<PluginHost>().is_some_and(|h| h.reg.commands.iter().any(|(_, c)| c.id == id))
}

/// Runs a command by id on the active editor. Not from inside an update of the workspace, which
/// the command may need.
fn run_command(id: &str, window: &mut Window, cx: &mut App) {
    let run = cx.try_global::<PluginHost>().and_then(|h| h.reg.commands.iter().find(|(_, c)| c.id == id).map(|(_, c)| c.run.clone()));
    if let Some(run) = run {
        run_plugin_action(&run, window, cx);
    }
}

fn run_plugin_action(run: &crate::plugins::api::Action, window: &mut Window, cx: &mut App) {
    let editor = WorkspaceHandle::current(cx).and_then(|w| w.active_editor(cx));
    run_action(run, editor, window, cx);
}

/// An icon button of the tab row or the header.
fn button(id: impl Into<ElementId>, icon: impl Into<Icon>) -> Button {
    crate::ui::icon_button(id, icon).w(r(30.)).h(r(30.))
}

impl Workspace {
    // ---- sidebars: beside the note, or over it when the window is narrow ----------------

    pub(super) fn fits(&self, side: Side) -> bool {
        self.width
            >= match side {
                Side::Left => LEFT_FITS,
                Side::Right => RIGHT_FITS,
            }
    }

    fn wanted(&mut self, side: Side) -> &mut bool {
        match side {
            Side::Left => &mut self.sidebar,
            Side::Right => &mut self.right_sidebar,
        }
    }

    pub(super) fn side_shown(&self, side: Side) -> bool {
        let wanted = match side {
            Side::Left => self.sidebar,
            Side::Right => self.right_sidebar,
        };
        if self.fits(side) { wanted } else { self.overlay == Some(side) }
    }

    /// How each sidebar is shown, left then right (UI tests).
    pub(crate) fn sides(&self) -> [&'static str; 2] {
        [Side::Left, Side::Right].map(|s| match (self.side_shown(s), self.fits(s)) {
            (false, _) => "hidden",
            (true, true) => "beside",
            (true, false) => "over",
        })
    }

    pub(crate) fn open_side(&mut self, side: Side) {
        if self.fits(side) {
            *self.wanted(side) = true;
        } else {
            self.overlay = Some(side);
        }
    }

    pub(crate) fn toggle_sidebar(&mut self, side: Side, cx: &mut Context<Self>) {
        if self.fits(side) {
            let wanted = self.wanted(side);
            *wanted = !*wanted;
            self.save_layout(cx);
        } else {
            self.overlay = if self.overlay == Some(side) { None } else { Some(side) };
        }
        cx.notify();
    }

    /// Closes the sidebar over the note; false if there is none.
    pub(crate) fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.overlay.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    /// Notes the window's width for this frame; a sidebar that fits again is no longer an overlay.
    pub(super) fn measure_window(&mut self, window: &Window, cx: &App) {
        self.width = f32::from(window.viewport_size().width) / crate::theme::ui_scale(cx);
        if self.focus_mode.is_some() || self.overlay.is_some_and(|s| self.fits(s)) {
            self.overlay = None;
        }
    }

    /// The sidebar beside the note.
    pub(super) fn docked(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.fits(side) && self.side_shown(side)).then(|| self.render_side(side, window, cx)).flatten()
    }

    /// The sidebar over the note, with what is around it dimmed; a click there closes it.
    pub(super) fn render_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = self.overlay?;
        let panel = self.render_side(side, window, cx)?;
        let place = div().absolute().top_0().bottom_0().shadow_lg().occlude().child(panel);
        Some(
            div()
                .absolute()
                .inset_0()
                .child(div().id("overlay-backdrop").absolute().inset_0().bg(gpui_kit::black().opacity(0.35)).occlude().on_click(cx.listener(|ws, _, _, cx| {
                    ws.overlay = None;
                    cx.notify();
                })))
                .child(match side {
                    Side::Left => place.left_0(),
                    Side::Right => place.right_0(),
                })
                .child(self.side_edge(side, cx))
                .into_any_element(),
        )
    }

    fn render_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        match side {
            Side::Left => Some(self.render_left(window, cx)),
            Side::Right => self.render_right(window, cx),
        }
    }

    /// The left sidebar: the vault, search, the ways to find a note, and places to go.
    fn render_left(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let views = Self::views(cx, Side::Left);
        let panels = panels(&views);
        let shown = self.left_view.clone().and_then(|id| views.iter().find(|v| v.id == id).cloned());
        let body = match &shown {
            // a view without a tab: under its own title, with a way back
            Some(v) if v.tab.is_none() => {
                let title = h_flex()
                    .flex_none()
                    .justify_between()
                    .pl(r(18.))
                    .pr(r(10.))
                    .child(div().text_size(r(13.5)).font_weight(FontWeight::SEMIBOLD).child(v.title.clone()))
                    .child(crate::ui::icon_button("left-view-close", IconName::Close).tooltip("Back to files").on_click(cx.listener(|ws, _, _, cx| ws.pick_view(Side::Left, None, cx))));
                let view = self.render_view(v, window, cx);
                v_flex().size_full().child(title).child(div().flex_1().min_h_0().overflow_hidden().px(r(10.)).pt(r(4.)).child(view)).into_any_element()
            }
            _ => {
                let current = shown.as_ref().and_then(|v| panels.iter().position(|p| Some(p.label) == v.tab));
                let mut tabs = vec![SideTab { label: "Files", view: None, count: 0 }];
                tabs.extend(self.panel_tabs(&panels, Side::Left, cx));
                let tabs = Self::side_tabs(Side::Left, tabs, current.map_or(0, |i| i + 1), 3, cx);
                let head = h_flex().flex_none().gap(r(4.)).px(r(10.)).pb(r(6.)).child(div().flex_1().min_w_0().child(tabs)).when(current.is_none(), |d| d.child(self.render_sort_button(cx)));
                let view = match current {
                    None => self.render_file_list(cx).into_any_element(),
                    Some(i) => self.render_panel(&panels[i], window, cx),
                };
                v_flex().size_full().child(head).child(div().flex_1().min_h_0().child(view)).into_any_element()
            }
        };
        v_flex()
            .w(r(self.side_width(Side::Left)))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(
                h_flex()
                    .flex_none()
                    .h(r(TOP))
                    .pl(r(8.))
                    .pr(r(10.))
                    .gap(r(4.))
                    .child(div().flex_1().min_w_0().flex().child(self.render_vault_menu(cx)))
                    .child(button("new-note", Lucide::SquarePen).tooltip(tip("New note", "app:new-note", cx)).on_click(|_, window, cx| run_command("app:new-note", window, cx))),
            )
            .children(self.render_search_box(cx))
            .child(div().flex_1().min_h_0().child(body))
            .child(self.render_places(cx))
            .into_any_element()
    }

    /// Looks like a text field and opens the quick switcher, or the command palette if only that
    /// is on.
    fn render_search_box(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (command, label) = [("switcher:open", "Search or run"), ("command-palette:open", "Run a command")].into_iter().find(|(id, _)| has_command(id, cx))?;
        let theme = cx.theme();
        let small = theme.muted_foreground;
        let content = h_flex()
            .w_full()
            .gap(r(8.))
            .text_size(r(13.5))
            .text_color(theme.muted_foreground)
            .child(Icon::new(IconName::Search).small())
            .child(label)
            .child(div().flex_1())
            .children(shortcut(command, cx).map(|k| div().text_size(r(12.)).text_color(small).child(k)));
        let field = Button::new("search-box").ghost().accessibility_label(label).w_full().h(r(32.)).px(r(8.)).rounded(p(cx, 8.)).border_1().border_color(theme.input).child(content);
        Some(
            div()
                .relative()
                .flex_none()
                .px(r(10.))
                .pb(r(8.))
                .child(field.on_click(move |_, window, cx| run_command(command, window, cx)))
                .children(crate::script::probe(|| "search-box".into(), cx))
                .into_any_element(),
        )
    }

    /// Places plugins add, then the settings.
    fn render_places(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<NavItem> = cx.try_global::<PluginHost>().map(|h| h.reg.nav.iter().map(|(_, n)| n.clone()).collect()).unwrap_or_default();
        let place = |id: ElementId, icon: Lucide, label: SharedString| {
            Button::new(id).ghost().accessibility_label(label.clone()).w_full().h(r(28.)).px(r(8.)).child(h_flex().w_full().gap(r(9.)).text_size(r(13.5)).child(Icon::new(icon).small()).child(label))
        };
        v_flex()
            .flex_none()
            .px(r(10.))
            .py(r(8.))
            .border_t_1()
            .border_color(cx.theme().border)
            .children(items.into_iter().enumerate().map(|(i, it)| {
                let key = it.id.clone();
                div()
                    .relative()
                    .child(place(("place", i).into(), it.icon, it.label.into()).on_click(move |_, window, cx| run_plugin_action(&it.run, window, cx)))
                    .children(crate::script::probe(move || format!("place:{key}"), cx))
            }))
            .child(
                div()
                    .relative()
                    .child(place("place-settings".into(), Lucide::Settings, "Settings".into()).tooltip(tip("Settings", "app:open-settings", cx)).on_click(|_, window, cx| crate::settings_ui::open(window, cx)))
                    .children(crate::script::probe(|| "place:settings".into(), cx)),
            )
    }

    /// The vault's name, which opens the list of vaults.
    fn render_vault_menu(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let current = self.vault.borrow().root.clone();
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string());
        let title: SharedString = name(&current).into();
        let content = h_flex()
            .min_w_0()
            .gap(r(6.))
            .text_size(r(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().min_w_0().truncate().child(title.clone()))
            .child(Icon::new(IconName::ChevronDown).xsmall().text_color(cx.theme().muted_foreground));
        let menu = Button::new("vault-menu").ghost().accessibility_label(format!("Vault: {title}")).tooltip("Switch vault").max_w_full().h(r(30.)).px(r(8.)).child(content).dropdown_menu(move |menu, _, _| {
            let weak = weak.clone();
            let recent: Vec<PathBuf> = vaults::Known::load().recent.into_iter().filter(|p| *p != current && p.is_dir()).take(8).collect();
            let mut menu = menu.min_w(px(230.)).item(PopupMenuItem::new(title.clone()).checked(true));
            for path in recent {
                menu = menu.item(PopupMenuItem::new(name(&path)).on_click(move |_, window, cx| vaults::open(path.clone(), OpenAs::Folder, window, cx)));
            }
            menu.separator()
                .item(PopupMenuItem::new("Create new vault…").on_click(|_, window, cx| vaults::create_vault_dialog(window, cx)))
                .item(PopupMenuItem::new("Open folder as vault…").on_click(|_, window, cx| vaults::pick_and_open(OpenAs::Vault, window, cx)))
                .item(PopupMenuItem::new("Open folder…").on_click(|_, window, cx| vaults::pick_and_open(OpenAs::Folder, window, cx)))
                .item(PopupMenuItem::new("Vault manager…").on_click(|_, _, cx| crate::welcome::open(cx)))
                .separator()
                .item(PopupMenuItem::new("New folder…").on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |ws, cx| ws.new_folder_dialog(String::new(), window, cx));
                }))
        });
        div().relative().min_w_0().child(menu).children(crate::script::probe(|| "vault-menu".into(), cx))
    }

    fn panel_tabs(&self, panels: &[Panel], side: Side, cx: &mut Context<Self>) -> Vec<SideTab> {
        let ctx = self.view_ctx(side, cx);
        panels.iter().map(|p| SideTab { label: p.label, view: Some(p.views[0].id.clone()), count: p.views.iter().filter_map(|v| v.count.as_ref()).map(|n| n(&ctx, cx)).sum() }).collect()
    }

    /// The tabs of a sidebar. At most `max` are drawn; the rest are in a menu at the end, and the
    /// current one is always drawn.
    fn side_tabs(side: Side, mut tabs: Vec<SideTab>, current: usize, max: usize, cx: &mut Context<Self>) -> Div {
        let chosen = tabs[current].label;
        let hidden = if tabs.len() > max {
            tabs.swap(current, current.min(max - 2));
            tabs.split_off(max - 1)
        } else {
            Vec::new()
        };
        let mut row: Vec<AnyElement> = tabs
            .into_iter()
            .map(|SideTab { label, view, count }| {
                let on = label == chosen;
                let small = cx.theme().muted_foreground;
                let face = h_flex().gap(r(5.)).child(label).when(count > 0, |d| d.child(div().text_size(r(12.)).font_weight(FontWeight::NORMAL).text_color(small).child(count.to_string())));
                div()
                    .relative()
                    .flex_1()
                    .child(segment(SharedString::from(format!("side-{label}")), on, cx).w_full().px(r(4.)).accessibility_label(label).child(face).on_click(cx.listener(move |ws, _, _, cx| ws.pick_view(side, view.clone(), cx))))
                    .children(crate::script::probe(move || format!("side:{}", label.to_lowercase()), cx))
                    .into_any_element()
            })
            .collect();
        if !hidden.is_empty() {
            let weak = cx.entity().downgrade();
            let more = crate::ui::icon_button(SharedString::from(format!("side-more-{side:?}")), IconName::Ellipsis).tooltip("More panels").dropdown_menu(move |mut menu, _, _| {
                for SideTab { label, view, .. } in &hidden {
                    let (weak, view) = (weak.clone(), view.clone());
                    menu = menu.item(PopupMenuItem::new(*label).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |ws, cx| ws.pick_view(side, view.clone(), cx));
                    }));
                }
                menu
            });
            row.push(more.into_any_element());
        }
        segments(row, cx).w_full()
    }

    fn pick_view(&mut self, side: Side, view: Option<String>, cx: &mut Context<Self>) {
        match side {
            Side::Left => self.left_view = view,
            Side::Right => self.right_view = view,
        }
        self.save_layout(cx);
        cx.notify();
    }

    /// The views of one tab: one fills it, several are stacked, each after the first under its title.
    fn render_panel(&mut self, panel: &Panel, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let [view] = panel.views.as_slice() {
            let view = self.render_view(view, window, cx);
            return div().size_full().overflow_hidden().px(r(10.)).pb(r(8.)).child(view).into_any_element();
        }
        let muted = cx.theme().muted_foreground;
        let mut stack = v_flex().id(panel.label).size_full().overflow_y_scroll().restrict_scroll_to_axis().px(r(10.)).pb(r(12.));
        for (i, v) in panel.views.iter().enumerate() {
            let view = self.render_view(v, window, cx);
            // the tab names the first
            let title = (i > 0).then(|| div().flex_none().px(r(8.)).pt(r(18.)).pb(r(6.)).text_size(r(13.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(v.title.clone()));
            stack = stack.children(title).child(div().flex_none().child(view));
        }
        stack.into_any_element()
    }

    /// The right sidebar: views of the open note.
    fn render_right(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panels = panels(&Self::views(cx, Side::Right));
        if panels.is_empty() {
            return None;
        }
        let ix = self.right_view.as_ref().and_then(|id| panels.iter().position(|p| p.views.iter().any(|v| &v.id == id))).unwrap_or(0);
        let tabs = self.panel_tabs(&panels, Side::Right, cx);
        let tabs = Self::side_tabs(Side::Right, tabs, ix, if self.side_width(Side::Right) < 290.0 { 3 } else { 4 }, cx);
        let body = self.render_panel(&panels[ix], window, cx);
        let theme = cx.theme();
        Some(
            v_flex()
                .w(r(self.side_width(Side::Right)))
                .h_full()
                .flex_none()
                .border_l_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .child(h_flex().flex_none().h(r(TOP)).px(r(10.)).child(tabs))
                .child(div().flex_1().min_h_0().pt(r(4.)).child(body))
                .into_any_element(),
        )
    }

    // ---- above the note ----------------------------------------------------------------

    /// A pane's top row: Back and Forward, its tabs, and the sidebar buttons in the window's
    /// corners.
    pub(super) fn render_tab_row(&mut self, id: usize, tabs: &[Tab], active: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (first, last) = if self.focus_mode.is_some() { (id, id) } else { (self.layout.corner(false), self.layout.corner(true)) };
        let history = tabs.get(active).and_then(|t| self.histories.get(&t.key()));
        let (can_back, can_forward) = (history.is_some_and(|h| h.can_go(true)), history.is_some_and(|h| h.can_go(false)));
        let has_right = Self::views(cx, Side::Right).iter().any(|v| v.tab.is_some());
        let step = |back: bool| {
            let (key, icon, label, command) = if back { ("back", Lucide::ArrowLeft, "Back to the previous note", "app:go-back") } else { ("forward", Lucide::ArrowRight, "Forward to the next note", "app:go-forward") };
            let b = button(SharedString::from(format!("{key}-{id}")), icon).tooltip(tip(label, command, cx)).disabled(!if back { can_back } else { can_forward });
            div()
                .relative()
                .child(b.on_click(cx.listener(move |ws, _, w, cx| {
                    ws.focus_pane(id, w, cx);
                    ws.go(back, w, cx)
                })))
                .children(crate::script::probe(move || format!("{key}:{id}"), cx))
        };
        let toggle = |side: Side| {
            let (key, icon, label, command) = match side {
                Side::Left => ("toggle-left", Lucide::PanelLeft, "Left sidebar", "app:toggle-left-sidebar"),
                Side::Right => ("toggle-right", Lucide::PanelRight, "Right sidebar", "app:toggle-right-sidebar"),
            };
            // the left one is open most of the time, so only the right one is marked while open
            let marked = side == Side::Right && self.side_shown(side);
            div()
                .relative()
                .child(crate::ui::toggled(button(key, icon), marked, cx).tooltip(tip(label, command, cx)).on_click(cx.listener(move |ws, _, _, cx| ws.toggle_sidebar(side, cx))))
                .children(crate::script::probe(move || key.into(), cx))
        };
        let names: Vec<(SharedString, bool)> = tabs.iter().map(|t| t.label(cx)).collect();
        let new_tab = has_command("switcher:open-new-tab", cx).then(|| {
            button(SharedString::from(format!("new-tab-{id}")), IconName::Plus).tooltip(tip("Open in a new tab", "switcher:open-new-tab", cx)).on_click(|_, window, cx| run_command("switcher:open-new-tab", window, cx))
        });
        let prefix = h_flex().flex_none().gap(r(2.)).px(r(8.)).when(id == first, |d| d.child(toggle(Side::Left))).child(step(true)).child(step(false));
        let suffix = h_flex().flex_none().px(r(8.)).when(id == last && has_right, |d| d.child(toggle(Side::Right)));
        TabBar::new(("tabs", id))
            .folder()
            // the size whose tabs reach down to the note at this height
            .large()
            .h(r(TOP))
            .bg(theme.sidebar)
            .max_width(p(cx, 220.))
            .prefix(prefix)
            .suffix(suffix)
            // raised to the middle of the row, where the tabs have their names
            .last_empty_space(h_flex().flex_none().pl(r(4.)).pb(r(8.)).children(new_tab))
            .selected_index(active)
            .on_click(cx.listener(move |ws, ix: &usize, w, cx| {
                ws.focus_pane(id, w, cx);
                ws.activate(*ix, w, cx)
            }))
            .children(names.into_iter().enumerate().map(|(ix, (name, unsaved))| {
                let close = Button::new(SharedString::from(format!("close-tab-{id}-{ix}"))).ghost().xsmall().w(r(24.)).h(r(24.)).icon(IconName::Close).accessibility_label(format!("Close {name}"));
                TabButton::new().aria_label(name.clone()).child(div().min_w_0().truncate().text_size(r(13.5)).child(if unsaved { format!("{name} •").into() } else { name })).suffix(close.on_click(cx.listener(move |ws, _, w, cx| {
                    ws.focus_pane(id, w, cx);
                    ws.close_tab(ix, w, cx)
                })))
            }))
            .into_any_element()
    }

    /// The note's header: where it is, how it is shown and what can be done
    /// with it.
    pub(super) fn render_note_header(&mut self, id: usize, editor: &Entity<Editor>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (path, mode, plain) = {
            let e = editor.read(cx);
            (e.path.clone(), e.mode, e.plain)
        };
        let room = self.room(id);
        let rel = self.rel(&path);
        let folder = rel.rsplit_once('/').map(|(d, _)| d.replace('/', " / "));
        let name = if plain { path.file_name() } else { path.file_stem() }.map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let toolbars: Vec<ToolbarSlot> = if plain { Vec::new() } else { cx.try_global::<PluginHost>().map(|h| h.reg.toolbars.iter().map(|(_, t)| t.clone()).collect()).unwrap_or_default() };
        let modes = (!plain && room != Room::Narrow).then(|| {
            let choices = MODES.iter().enumerate().map(|(i, (m, label, icon, hint))| {
                let (m, editor) = (*m, editor.clone());
                let command = match m {
                    ViewMode::LivePreview => "",
                    ViewMode::Reading => "app:toggle-reading",
                    ViewMode::Source => "app:toggle-source",
                };
                let key = label.to_lowercase();
                let b = segment(SharedString::from(format!("mode-{id}-{i}")), m == mode, cx).tooltip(tip(hint, command, cx)).accessibility_label(*label);
                let content = h_flex().gap(r(6.)).child(Icon::new(icon.clone()).small()).when(room == Room::Wide, |d| d.child(*label));
                div()
                    .relative()
                    .child(b.child(content).on_click(cx.listener(move |ws, _, w, cx| {
                        ws.focus_pane(id, w, cx);
                        show_as(&editor, m, w, cx);
                    })))
                    .children(crate::script::probe(move || format!("mode:{key}"), cx))
                    .into_any_element()
            });
            segments(choices.collect(), cx).flex_none()
        });
        h_flex()
            .flex_none()
            .h(r(TOP))
            .pl(r(18.))
            .pr(r(8.))
            .gap(r(6.))
            .text_size(r(13.5))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(r(6.))
                    .when_some(folder.filter(|_| room != Room::Narrow), |d, f| d.child(div().min_w_0().flex_shrink(1.).truncate().text_color(theme.muted_foreground).child(f)).child(div().flex_none().text_color(theme.muted_foreground).child("/")))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(name)),
            )
            .children(toolbars.into_iter().enumerate().map(|(i, t)| {
                let b = crate::ui::toggled(button(SharedString::from(format!("toolbar-{id}-{i}")), Lucide::PanelTop), t.shown, cx);
                div()
                    .relative()
                    .child(b.tooltip(if t.shown { "Hide the toolbar" } else { "Show the toolbar" }).on_click(move |_, window, cx| run_plugin_action(&t.toggle, window, cx)))
                    .children(crate::script::probe(|| "toggle-toolbar".into(), cx))
            }))
            .children(modes)
            .child(self.render_note_menu(id, editor, rel, room, cx))
            .into_any_element()
    }

    /// What can be done with the open note, including what plugins offer for files.
    fn render_note_menu(&self, id: usize, editor: &Entity<Editor>, rel: String, room: Room, cx: &mut Context<Self>) -> impl IntoElement {
        let (weak, editor) = (cx.entity().downgrade(), editor.clone());
        let in_vault = self.inside_vault(&editor.read(cx).path);
        let split = self.pane_ids().len() > 1;
        let menu = button(SharedString::from(format!("note-menu-{id}")), IconName::Ellipsis).tooltip("More actions").dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
            let on_workspace = |menu: PopupMenu, label: &'static str, run: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
                let weak = weak.clone();
                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |ws, cx| run(ws, window, cx));
                }))
            };
            let (mode, plain) = {
                let e = editor.read(cx);
                (e.mode, e.plain)
            };
            if room == Room::Narrow && !plain {
                for (m, label, _, _) in MODES {
                    let editor = editor.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(m == mode).on_click(move |_, window, cx| show_as(&editor, m, window, cx)));
                }
                menu = menu.separator();
            }
            menu = on_workspace(menu, "Split right", |ws, w, cx| ws.split(Axis::Horizontal, w, cx));
            menu = on_workspace(menu, "Split down", |ws, w, cx| ws.split(Axis::Vertical, w, cx));
            if split {
                menu = on_workspace(menu, "Close this pane", |ws, w, cx| ws.close_pane(w, cx));
            }
            if !in_vault {
                return menu;
            }
            menu = on_workspace(menu.separator(), "Rename…", |ws, w, cx| ws.rename_active(w, cx));
            menu = on_workspace(menu, "Show in file list", |ws, _, cx| ws.reveal_active(cx));
            let items: Vec<_> = cx.try_global::<PluginHost>().map(|h| h.reg.menu_items.iter().map(|(_, m)| m.clone()).filter(|m| matches!(m.target, MenuTarget::File | MenuTarget::Note)).collect()).unwrap_or_default();
            if !items.is_empty() {
                menu = menu.separator();
            }
            for it in items {
                let (rel, editor) = (rel.clone(), editor.clone());
                menu = menu.item(PopupMenuItem::new(it.label.clone()).on_click(move |_, window, cx| {
                    let mut ctx = crate::plugins::ActionCtx { window, cx, editor: Some(editor.clone()) };
                    (it.run)(&mut ctx, Some(&rel));
                }));
            }
            on_workspace(menu.separator(), "Move to trash…", |ws, w, cx| ws.delete_active(w, cx))
        });
        div().relative().child(menu).children(crate::script::probe(move || format!("note-menu:{id}"), cx))
    }

    fn room(&self, pane: usize) -> Room {
        Room::of(self.pane_width(pane))
    }

    /// A pane's width at 100% scale. Before it was first drawn, its share of the window is a guess
    /// that is off for one frame at most.
    pub(super) fn pane_width(&self, pane: usize) -> f32 {
        self.pane_widths.borrow().get(&pane).copied().unwrap_or(self.width - self.side_width(Side::Left))
    }

    /// Measures a pane, and draws the window once more when that isn't the width it was drawn for.
    pub(super) fn measure_pane(&self, pane: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let (widths, drawn, weak) = (self.pane_widths.clone(), self.pane_width(pane), cx.entity().downgrade());
        canvas(
            move |bounds, window, cx| {
                let width = f32::from(bounds.size.width) / crate::theme::ui_scale(cx);
                widths.borrow_mut().insert(pane, width);
                if (width - drawn).abs() > 0.5 {
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    // ---- below the note ----------------------------------------------------------------

    /// What plugins report about the active note.
    pub(super) fn render_status_line(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let items: Vec<_> = cx.try_global::<PluginHost>().map(|h| h.reg.status.iter().map(|(_, s)| s.clone()).collect()).unwrap_or_default();
        let editor = self.active_editor();
        let texts: Vec<SharedString> = {
            let e = editor.as_ref().map(|e| e.read(cx));
            items.iter().filter_map(|s| (s.text)(e)).collect()
        };
        if texts.is_empty() {
            return None;
        }
        Some(h_flex().flex_none().justify_end().gap(r(16.)).px(r(16.)).h(r(26.)).text_size(r(12.)).text_color(cx.theme().muted_foreground).children(texts).into_any_element())
    }
}

/// Shows the note in `mode` and gives it the keyboard.
fn show_as(editor: &Entity<Editor>, mode: ViewMode, window: &mut Window, cx: &mut App) {
    editor.update(cx, |e, cx| {
        window.focus(&e.focus, cx);
        e.set_mode(mode, cx);
    });
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use gpui_kit::{div, IntoElement as _};

    use super::{panels, Lucide, Side, SidebarView};

    fn view(id: &str, tab: Option<&'static str>) -> SidebarView {
        SidebarView { id: id.into(), title: id.into(), icon: Lucide::Star, side: Side::Right, tab, count: None, extra: false, render: Rc::new(|_, _, _| div().into_any_element()) }
    }

    #[test]
    fn views_of_one_tab_are_shown_together() {
        let p = panels(&[view("back", Some("Links")), view("search", None), view("outline", Some("Outline")), view("out", Some("Links"))]);
        let got: Vec<(&str, Vec<&str>)> = p.iter().map(|p| (p.label, p.views.iter().map(|v| v.id.as_str()).collect())).collect();
        assert_eq!(got, vec![("Links", vec!["back", "out"]), ("Outline", vec!["outline"])]);
    }

    #[test]
    fn extra_views_come_last_and_make_no_tab() {
        let extra = |id, tab| SidebarView { extra: true, ..view(id, Some(tab)) };
        let p = panels(&[extra("mentions", "Outline"), view("outline", Some("Outline")), extra("alone", "Links")]);
        let got: Vec<(&str, Vec<&str>)> = p.iter().map(|p| (p.label, p.views.iter().map(|v| v.id.as_str()).collect())).collect();
        assert_eq!(got, vec![("Outline", vec!["outline", "mentions"])]);
    }
}
