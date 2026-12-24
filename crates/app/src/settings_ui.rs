//! The Settings window (Ctrl+, or Settings in the left sidebar). It has a fixed set of pages; a
//! plugin's settings open from the button beside its switch on the Plugins page, generated from
//! its manifest and any custom sections it registered. Changes apply at once and are saved in
//! `.tephra/`, except for logging's, which are the same for every vault.
//!
//! Every row is built by [`crate::settings_row`], so a title, its description and its control sit
//! in the same two columns on every page. The search box looks through all pages.

use std::rc::Rc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use crate::plugins::api::{PluginGroup, PluginManifest};
use crate::plugins::{editing_toolbar, PluginHost, SettingKind};
use crate::settings_row::{self, Item, Place};
use crate::ui::{p, r};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Editor,
    Toolbar,
    Appearance,
    Files,
    Shortcuts,
    Plugins,
    Advanced,
    About,
}

impl Page {
    const ALL: [(Page, &'static str, Lucide); 8] = [
        (Page::Editor, "Editor", Lucide::Pencil),
        (Page::Toolbar, "Toolbar", Lucide::PanelTop),
        (Page::Appearance, "Appearance", Lucide::Palette),
        (Page::Files, "Files and links", Lucide::Folder),
        (Page::Shortcuts, "Shortcuts", Lucide::Keyboard),
        (Page::Plugins, "Plugins", Lucide::Puzzle),
        (Page::Advanced, "Advanced", Lucide::Wrench),
        (Page::About, "About", Lucide::Info),
    ];

    fn title(self) -> &'static str {
        Self::ALL.iter().find(|p| p.0 == self).map_or("", |p| p.1)
    }
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    /// The list of pages, which has a screen of its own where there is no room beside it.
    List,
    Page(Page),
    /// A plugin's own settings, below the Plugins page.
    Plugin(&'static str),
    /// One of its own pages (see [`SettingsPages`](crate::plugins::SettingsPages)), by path.
    Below(&'static str, SharedString),
}

/// Rows under a small heading.
pub struct Group {
    pub title: SharedString,
    pub items: Vec<Item>,
}

impl Group {
    pub fn new(title: impl Into<SharedString>, items: Vec<Item>) -> Self {
        Self { title: title.into(), items }
    }
}

struct SettingsView {
    at: At,
    query: Entity<InputState>,
    /// The Shortcuts page's own search box.
    keys: Entity<InputState>,
    scroll: ScrollHandle,
    _subs: [Subscription; 2],
}

/// The open Settings window, for rows that lead to another page.
struct Current(WeakEntity<SettingsView>);
impl Global for Current {}

pub fn open(window: &mut Window, cx: &mut App) {
    show(At::List, window, cx);
}

/// Opens Settings at `page`.
pub fn open_at(page: Page, window: &mut Window, cx: &mut App) {
    show(At::Page(page), window, cx);
}

fn show(at: At, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let keys = cx.new(|cx| InputState::new(window, cx).placeholder("Find a command, or press its keys"));
        let top = |v: &mut SettingsView, _: Entity<InputState>, e: &InputEvent, cx: &mut Context<SettingsView>| {
            if matches!(e, InputEvent::Change) {
                v.scroll.set_offset(Point::default());
                cx.notify();
            }
        };
        let subs = [cx.subscribe(&query, top), cx.subscribe(&keys, top)];
        SettingsView { at, query, keys, scroll: ScrollHandle::new(), _subs: subs }
    });
    crate::hotkeys::look_up_in(view.read(cx).keys.clone(), cx);
    cx.set_global(Current(view.downgrade()));
    window.open_dialog(cx, move |dialog, window, cx| {
        let (w, h) = size(window, cx);
        // Enter in a text box would close the window
        dialog.w(w).p_0().rounded(p(cx, 14.)).centered().close_button(false).on_ok(|_, _, _| false).child(div().h(h).child(view.clone()))
    });
}

/// Shows a page of a plugin in the open window: one of its own, or with an empty path its settings.
pub fn open_plugin_page(id: &'static str, path: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    let path: SharedString = path.into();
    go(if path.is_empty() { At::Plugin(id) } else { At::Below(id, path) }, window, cx);
}

/// Tells the open window from ones before it, for pages that keep something while it is open.
pub fn current(cx: &App) -> Option<EntityId> {
    cx.try_global::<Current>().and_then(|c| c.0.upgrade()).map(|v| v.entity_id())
}

/// Shows another page of the open window.
fn go(at: At, window: &mut Window, cx: &mut App) {
    let Some(view) = cx.try_global::<Current>().and_then(|c| c.0.upgrade()) else { return };
    view.update(cx, |v, cx| {
        v.at = at;
        v.scroll.set_offset(Point::default());
        if !v.query.read(cx).value().is_empty() {
            v.query.update(cx, |q, cx| q.set_value("", window, cx));
        }
        cx.notify();
    });
}

/// The window's size: 960×700 at 100% scale, or what fits.
fn size(window: &Window, cx: &App) -> (Pixels, Pixels) {
    let v = window.viewport_size();
    (p(cx, 960.).min(v.width - px(32.)), p(cx, 700.).min(v.height - px(40.)))
}

/// Width of the list of pages.
const NAV: f32 = 216.;
/// Below this width the list of pages and a page are shown one at a time.
const NARROW: f32 = 600.;

fn note(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_size(r(13.)).text_color(color).child(text.into())
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = size(window, cx).0 / px(crate::theme::ui_scale(cx));
        let narrow = width < NARROW;
        let query = self.query.read(cx).value().trim().to_lowercase();
        let at = match self.at.clone() {
            At::List if !narrow => At::Page(Page::Editor),
            at => at,
        };
        let list = narrow && at == At::List;
        let words: Vec<String> = query.split_whitespace().map(String::from).collect();
        let pad = if narrow { 20. } else { 28. };
        let room = width - if narrow { 0. } else { NAV } - 2. * pad;

        let search = div()
            .relative()
            .flex_none()
            // Esc empties the box first, then closes the window
            .on_action(cx.listener(|v, _: &Escape, window, cx| {
                if v.query.read(cx).value().is_empty() {
                    cx.propagate();
                } else {
                    v.query.update(cx, |q, cx| q.set_value("", window, cx));
                }
            }))
            .child(Input::new(&self.query).aria_label("Search settings").prefix(Icon::new(Lucide::Search).small().text_color(cx.theme().muted_foreground)).h(r(34.)).bg(cx.theme().sidebar).text_size(r(14.)))
            .children(crate::script::probe(|| "settings-search".into(), cx));

        if list {
            let body = if words.is_empty() { self.nav(&at, true, cx).into_any_element() } else { self.results(&words, room, window, cx) };
            let header = self.header("Settings".into(), None, None, pad, cx);
            return v_flex().size_full().child(header).child(div().px(r(20.)).pb(r(10.)).child(search)).child(self.body(body, pad, cx)).into_any_element();
        }

        let (header, body) = if !words.is_empty() && !narrow {
            (self.header("Search results".into(), None, None, pad, cx), self.results(&words, room, window, cx))
        } else {
            let name = |id| cx.try_global::<PluginHost>().and_then(|h| h.plugin_name(id)).unwrap_or(id);
            let back = match at {
                At::Plugin(_) => Some(("Plugins", At::Page(Page::Plugins))),
                At::Below(id, _) => Some((name(id), At::Plugin(id))),
                _ if narrow => Some(("Settings", At::List)),
                _ => None,
            };
            let (title, switch): (SharedString, _) = match &at {
                At::Plugin(id) => (name(id).into(), Some(*id)),
                At::Below(id, path) => (plugin_page_at(id, path, cx).map(|p| p.title).unwrap_or_default(), None),
                At::Page(page) => (page.title().into(), None),
                At::List => ("Settings".into(), None),
            };
            let page = self.page(&at, room, window, cx);
            (self.header(title, back, switch, pad, cx), page)
        };
        let main = v_flex().flex_1().min_w_0().h_full().child(header).child(self.body(body, pad, cx));
        if narrow {
            return main.size_full().into_any_element();
        }
        let theme = cx.theme();
        let side = v_flex()
            .flex_none()
            .w(r(NAV))
            .h_full()
            .px(r(10.))
            .py(r(12.))
            .gap(r(10.))
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .rounded_l(p(cx, 13.))
            .child(search)
            .child(self.nav(&at, false, cx));
        h_flex().size_full().items_start().child(side).child(main).into_any_element()
    }
}

impl SettingsView {
    /// The list of pages.
    fn nav(&self, at: &At, screen: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let current = match at {
            At::Page(page) => Some(*page),
            At::Plugin(_) | At::Below(..) => Some(Page::Plugins),
            At::List => None,
        };
        v_flex().w_full().gap(r(2.)).children(Page::ALL.into_iter().map(|(page, title, icon)| {
            let on = current == Some(page);
            let key = settings_row::slug(title);
            let button = Button::new(SharedString::from(format!("settings-page-{key}")))
                .ghost()
                .accessibility_label(title)
                .w_full()
                .h(r(if screen { 40. } else { 34. }))
                .px(r(8.))
                .rounded(p(cx, 6.))
                .selected(on)
                .child(
                    h_flex()
                        .w_full()
                        .gap(r(10.))
                        .text_size(r(if screen { 15. } else { 13.5 }))
                        .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .child(Icon::new(icon).text_color(if on { theme.link } else { theme.muted_foreground }))
                        .child(div().flex_1().child(title))
                        .children(screen.then(|| Icon::new(Lucide::ChevronRight).small().text_color(theme.muted_foreground))),
                )
                .on_click(move |_, window, cx| go(At::Page(page), window, cx));
            div().relative().child(button).children(crate::script::probe(move || format!("settings-page:{key}"), cx))
        }))
    }

    /// The title line. `back`: the page this one belongs to. `switch`: the plugin it turns on.
    fn header(&self, title: SharedString, back: Option<(&'static str, At)>, switch: Option<&'static str>, pad: f32, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        h_flex()
            .flex_none()
            .w_full()
            .h(r(58.))
            .pl(r(pad))
            .pr(r(16.))
            .gap(r(6.))
            .text_size(r(18.))
            .children(back.map(|(label, to)| {
                h_flex()
                    .relative()
                    .gap(r(6.))
                    .ml(r(-6.))
                    .child(Button::new("settings-back").ghost().h(r(30.)).px(r(6.)).child(div().text_size(r(18.)).font_weight(FontWeight::NORMAL).text_color(theme.muted_foreground).child(label)).on_click(move |_, window, cx| go(to.clone(), window, cx)))
                    .child(div().text_color(theme.muted_foreground).child("/"))
                    .children(crate::script::probe(|| "settings-back".into(), cx))
            }))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(switch.map(|id| plugin_switch(id, "settings-plugin-on", cx)))
            .child(
                div()
                    .relative()
                    .child(crate::ui::icon_button("settings-close", Lucide::X).w(r(30.)).h(r(30.)).tooltip("Close (Esc)").on_click(|_, window, cx| window.close_dialog(cx)))
                    .children(crate::script::probe(|| "settings-close".into(), cx)),
            )
    }

    fn body(&self, content: AnyElement, pad: f32, cx: &App) -> impl IntoElement {
        use gpui_kit::component::scroll::ScrollableElement as _;
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(div().id("settings-body").size_full().overflow_y_scroll().restrict_scroll_to_axis().track_scroll(&self.scroll).child(div().px(r(pad)).pt(r(4.)).pb(r(28.)).child(content)))
            .vertical_scrollbar(&self.scroll)
            .children(crate::script::probe(|| "settings-body".into(), cx))
    }

    fn page(&self, at: &At, room: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let find = self.keys.read(cx).value();
        let groups = groups(at, &find, cx);
        let place = Place { page: at.key(), room };
        let count = groups.iter().map(|g| g.items.len()).sum::<usize>();
        let mut n = 0;
        let muted = cx.theme().muted_foreground;
        let mut out: Vec<AnyElement> = Vec::new();
        if *at == At::Page(Page::Plugins) {
            out.push(div().pb(r(16.)).text_size(r(14.)).text_color(muted).child("Changes apply at once. Turning a plugin off removes everything it adds.").into_any_element());
        }
        if *at == At::Page(Page::Shortcuts) {
            let box_ = Input::new(&self.keys).aria_label("Find a command, or press its keys").cleanable(true).prefix(Icon::new(Lucide::Search).small().text_color(muted)).h(r(36.)).bg(cx.theme().background).text_size(r(14.));
            out.push(div().relative().pb(r(18.)).child(box_).children(crate::script::probe(|| "shortcuts-search".into(), cx)).into_any_element());
        }
        if count == 0 {
            let text = if find.is_empty() { "There are no settings here." } else { "No command matches." };
            out.push(div().text_size(r(14.)).text_color(muted).child(text).into_any_element());
        }
        for (i, g) in groups.iter().enumerate() {
            if !g.title.is_empty() {
                out.push(heading(g.title.clone(), i == 0, cx).into_any_element());
            }
            for it in &g.items {
                n += 1;
                out.push(it.draw(&place, n == count, window, cx));
            }
        }
        v_flex().w_full().children(out).into_any_element()
    }

    /// Every row that has all of `words`, under the page it is on.
    fn results(&self, words: &[String], room: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut places: Vec<(SharedString, At)> = Page::ALL.iter().map(|(page, title, _)| ((*title).into(), At::Page(*page))).collect();
        if let Some(host) = cx.try_global::<PluginHost>() {
            places.extend(host.manifests().iter().filter(|m| m.id != editing_toolbar::ID && host.is_enabled(m.id)).map(|m| (format!("Plugins / {}", m.name).into(), At::Plugin(m.id))));
        }
        let mut out: Vec<AnyElement> = Vec::new();
        for (title, at) in places {
            // the page's own name finds everything on it
            let name = title.to_lowercase();
            let rest: Vec<String> = words.iter().filter(|w| !name.contains(w.as_str())).cloned().collect();
            let items: Vec<Item> = groups(&at, "", cx).into_iter().flat_map(|g| g.items).filter(|it| it.matches(&rest)).collect();
            let place = Place { page: at.key(), room };
            for (i, it) in items.iter().enumerate() {
                if i == 0 {
                    let first = out.is_empty();
                    let id = SharedString::from(format!("result-{}", place.page));
                    let to = at.clone();
                    let link = Button::new(id).ghost().h(r(24.)).px(r(4.)).ml(r(-4.)).child(h_flex().gap(r(4.)).text_size(r(13.)).font_weight(FontWeight::SEMIBOLD).child(title.clone()).child(Icon::new(Lucide::ChevronRight).xsmall())).on_click(move |_, window, cx| go(to.clone(), window, cx));
                    out.push(h_flex().when(!first, |d| d.pt(r(22.))).text_color(cx.theme().muted_foreground).child(link).into_any_element());
                }
                out.push(it.draw(&place, i + 1 == items.len(), window, cx));
            }
        }
        if out.is_empty() {
            out.push(div().text_size(r(14.)).text_color(cx.theme().muted_foreground).child("No setting matches. Try another word.").into_any_element());
        }
        v_flex().w_full().children(out).into_any_element()
    }
}

impl At {
    fn key(&self) -> SharedString {
        match self {
            At::List => "list".into(),
            At::Page(page) => settings_row::slug(page.title()).into(),
            At::Plugin(id) => (*id).into(),
            At::Below(id, path) => format!("{id}/{path}").into(),
        }
    }
}

fn heading(title: SharedString, first: bool, cx: &App) -> Div {
    div().when(!first, |d| d.pt(r(22.))).pb(r(2.)).text_size(r(13.)).font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().muted_foreground).child(title)
}

fn groups(at: &At, find: &str, cx: &App) -> Vec<Group> {
    match at {
        At::List => Vec::new(),
        At::Page(Page::Editor) => editor_page(cx),
        At::Page(Page::Toolbar) => toolbar_page(cx),
        At::Page(Page::Appearance) => appearance_page(cx),
        At::Page(Page::Files) => files_page(),
        At::Page(Page::Shortcuts) => crate::hotkeys::settings_groups(find, cx),
        At::Page(Page::Plugins) => plugins_page(cx),
        At::Page(Page::Advanced) => advanced_page(),
        At::Page(Page::About) => about_page(),
        At::Plugin(id) => plugin_page(id, cx),
        At::Below(id, path) => plugin_page_at(id, path, cx).map(|p| p.groups).unwrap_or_default(),
    }
}

/// One of [`crate::app_settings::TOGGLES`].
fn app_toggle(key: &str) -> Vec<Item> {
    let toggle = crate::app_settings::TOGGLES.iter().find(|t| t.0 == key);
    toggle
        .map(|&(key, label, description, _)| {
            settings_row::item(
                label,
                description,
                vec![key.into()],
                settings_row::switch(
                    move |cx: &App| crate::app_settings::AppSettings::flag(cx, key),
                    move |on: bool, cx: &mut App| crate::app_settings::AppSettings::set(cx, key, Value::Bool(on)),
                ),
            )
        })
        .into_iter()
        .collect()
}

/// When the popup and the toolbar are shown: (value, label, popup, toolbar).
const FORMATTING: [(&str, &str, bool, bool); 4] = [
    ("popup", "When selecting text", true, false),
    ("toolbar", "In a toolbar", false, true),
    ("both", "In both places", true, true),
    ("never", "Never", false, false),
];

fn formatting_item(description: &'static str) -> Item {
    settings_row::item(
        "Show formatting buttons",
        description,
        vec!["showPopup".into(), "showToolbar".into(), "popup".into(), "toolbar".into(), "bold".into()],
        settings_row::dropdown(
            FORMATTING.iter().map(|f| (f.0.into(), f.1.into())).collect(),
            |cx: &App| {
                let host = cx.global::<PluginHost>();
                let on = |key: &str| host.is_enabled(editing_toolbar::ID) && host.setting(editing_toolbar::ID, key).as_bool().unwrap_or(false);
                let now = (on("showPopup"), on("showToolbar"));
                FORMATTING.iter().find(|f| (f.2, f.3) == now).map_or("never", |f| f.0).into()
            },
            |v: SharedString, cx: &mut App| {
                let Some(f) = FORMATTING.iter().find(|f| f.0 == v.as_ref()) else { return };
                if (f.2 || f.3) && !cx.global::<PluginHost>().is_enabled(editing_toolbar::ID) {
                    PluginHost::set_enabled(cx, editing_toolbar::ID, true);
                }
                PluginHost::set_settings(cx, editing_toolbar::ID, vec![("showPopup", Value::Bool(f.2)), ("showToolbar", Value::Bool(f.3))]);
            },
        ),
    )
}

fn editor_page(cx: &App) -> Vec<Group> {
    let spelling = settings_row::described(
        "Spell check",
        |cx: &App| {
            let languages = cx.global::<PluginHost>().setting(SPELLCHECK, "languages");
            languages.as_str().unwrap_or("").split(',').map(|l| crate::plugins::spellcheck::language_name(l.trim())).collect::<Vec<_>>().join(", ").into()
        },
        ["spellcheck".into(), "dictionary".into(), "languages".into()],
        settings_row::switch(|cx: &App| cx.global::<PluginHost>().is_enabled(SPELLCHECK), |on: bool, cx: &mut App| PluginHost::set_enabled(cx, SPELLCHECK, on)).after(|_, _, cx| gear(SPELLCHECK, cx)),
    );
    let mut typing = app_toggle("autoPairBrackets");
    if cx.try_global::<PluginHost>().is_some_and(|h| h.plugin_name(SPELLCHECK).is_some()) {
        typing.push(spelling);
    }
    vec![
        Group::new(
            "Formatting",
            vec![
                formatting_item("The popup appears next to selected text. The toolbar stays above the note."),
                settings_row::item("Choose buttons", "Choose and order the buttons in the popup and the toolbar.", vec![], settings_row::opener("Open Toolbar settings", |window, cx| go(At::Page(Page::Toolbar), window, cx))),
            ],
        ),
        Group::new("Typing", typing),
        Group::new("Maths", app_toggle("centerDisplayMath")),
    ]
}

const SPELLCHECK: &str = "spellcheck";

fn toolbar_page(cx: &App) -> Vec<Group> {
    let mut items = vec![formatting_item("")];
    if let Some(host) = cx.try_global::<PluginHost>().filter(|h| h.is_enabled(editing_toolbar::ID)) {
        items.extend(plugin_items(host, editing_toolbar::ID));
    }
    vec![Group::new("", items)]
}

/// The switch of a plugin, for the header of its page.
fn plugin_switch(id: &'static str, key: &'static str, cx: &App) -> AnyElement {
    let host = cx.global::<PluginHost>();
    let on = host.is_enabled(id);
    div()
        .relative()
        .pr(r(6.))
        .child(gpui_kit::component::switch::Switch::new(key).accessibility_label(host.plugin_name(id).unwrap_or(id)).checked(on).on_click(move |on: &bool, _, cx| PluginHost::set_enabled(cx, id, *on)))
        .children(crate::script::probe(move || key.into(), cx))
        .into_any_element()
}

/// The button beside a plugin's switch that opens its settings, when it is on and has any.
fn gear(id: &'static str, cx: &App) -> Option<AnyElement> {
    let host = cx.try_global::<PluginHost>().filter(|h| h.is_enabled(id))?;
    let name = host.plugin_name(id)?;
    let toolbar = id == editing_toolbar::ID;
    if !toolbar && plugin_items(host, id).is_empty() {
        return None;
    }
    let to = if toolbar { At::Page(Page::Toolbar) } else { At::Plugin(id) };
    let button = crate::ui::icon_button(SharedString::from(format!("gear-{id}")), Lucide::Settings).w(r(30.)).h(r(30.)).tooltip(format!("{name} settings")).on_click(move |_, window, cx| go(to.clone(), window, cx));
    Some(div().relative().child(button).children(crate::script::probe(move || format!("gear:{id}"), cx)).into_any_element())
}

fn plugins_page(cx: &App) -> Vec<Group> {
    let Some(host) = cx.try_global::<PluginHost>() else { return Vec::new() };
    let manifests = host.manifests();
    let row = |m: &PluginManifest| {
        let id = m.id;
        settings_row::item(
            m.name,
            m.description,
            vec![id.into()],
            settings_row::switch(move |cx: &App| cx.global::<PluginHost>().is_enabled(id), move |on: bool, cx: &mut App| PluginHost::set_enabled(cx, id, on)).after(move |_, _, cx| gear(id, cx)),
        )
    };
    PluginGroup::ALL.iter().map(|(group, title)| Group::new(*title, manifests.iter().filter(|m| m.group == *group).map(row).collect())).filter(|g| !g.items.is_empty()).collect()
}

fn plugin_page(id: &'static str, cx: &App) -> Vec<Group> {
    let mut groups = cx.try_global::<PluginHost>().map(|h| vec![Group::new("", plugin_items(h, id))]).unwrap_or_default();
    groups.extend(plugin_page_at(id, "", cx).into_iter().flat_map(|p| p.groups));
    groups
}

/// A page a plugin builds itself.
fn plugin_page_at(id: &str, path: &str, cx: &App) -> Option<crate::plugins::SettingsPage> {
    let pages = cx.try_global::<PluginHost>()?.reg.settings_pages.iter().find(|(p, _)| *p == id)?.1.clone();
    (pages.page)(path, cx)
}

/// A plugin's settings: a row for each one in its manifest, then its custom sections.
fn plugin_items(host: &PluginHost, id: &'static str) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for spec in host.manifests().iter().filter(|m| m.id == id).flat_map(|m| m.settings.iter()) {
        let key = spec.key;
        let get = move |cx: &App| cx.global::<PluginHost>().setting(id, key);
        let get_text = move |cx: &App| get(cx).as_str().unwrap_or("").to_string();
        // reload the plugin only when the value really changed (typing fires per keystroke)
        let set_text = move |v: String, cx: &mut App| {
            if cx.global::<PluginHost>().setting(id, key).as_str() != Some(v.as_str()) {
                PluginHost::set_setting(cx, id, key, Value::from(v));
            }
        };
        let text = move || settings_row::input(move |cx: &App| get_text(cx).into(), move |v: SharedString, cx: &mut App| set_text(v.to_string(), cx));
        let control = match &spec.kind {
            SettingKind::Hidden => continue,
            SettingKind::Toggle => settings_row::switch(move |cx: &App| get(cx).as_bool().unwrap_or(false), move |on: bool, cx: &mut App| PluginHost::set_setting(cx, id, key, Value::Bool(on))),
            SettingKind::Number => settings_row::number(move |cx: &App| get(cx).as_f64().unwrap_or(0.0), move |v: f64, cx: &mut App| PluginHost::set_setting(cx, id, key, serde_json::json!(v))),
            SettingKind::Choice(opts) => settings_row::dropdown(
                opts.iter().map(|(v, l)| (SharedString::from(*v), SharedString::from(*l))).collect(),
                move |cx: &App| get_text(cx).into(),
                move |v: SharedString, cx: &mut App| PluginHost::set_setting(cx, id, key, Value::from(v.to_string())),
            ),
            SettingKind::Note => settings_row::note(get_text, set_text),
            SettingKind::Text => text(),
            SettingKind::Format => {
                let description = spec.description;
                let example = move |cx: &App| description.replacen("{}", &crate::moment::format(&get_text(cx), &crate::moment::now()), 1).into();
                items.push(settings_row::described(spec.label, example, [key.into(), "moment.js".into()], text()));
                continue;
            }
        };
        items.push(settings_row::item(spec.label, spec.description, vec![key.into()], control));
    }
    for (_, tab) in host.reg.settings_tabs.iter().filter(|(p, _)| *p == id) {
        let render = tab.render.clone();
        items.push(Item::custom([tab.title.clone().into()], move |_, window, cx| div().pt(r(16.)).child(render(window, cx)).into_any_element()));
    }
    items
}

fn files_page() -> Vec<Group> {
    use tephra_core::sort::SortOrder;
    let sort = settings_row::item(
        "Sort by",
        "The order of the file list. It can also be changed from the menu above the list.",
        vec!["fileSortOrder".into(), "order".into()],
        settings_row::dropdown(
            SortOrder::ALL.iter().map(|o| (o.id().into(), o.label().into())).collect(),
            |cx: &App| crate::plugins::WorkspaceHandle::current(cx).and_then(|w| w.0.upgrade()).map_or("".into(), |ws| ws.read(cx).sort.id().into()),
            |id: SharedString, cx: &mut App| {
                let Some(order) = SortOrder::from_id(&id) else { return };
                if let Some(ws) = crate::plugins::WorkspaceHandle::current(cx).and_then(|w| w.0.upgrade()) {
                    ws.update(cx, |ws, cx| ws.set_sort(order, cx));
                }
            },
        ),
    );
    vec![Group::new("Attachments", attachment_items()), Group::new("File list", vec![sort])]
}

/// A path as shown in descriptions: `~/.config/tephra/themes` rather than the whole home path.
fn home_relative(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from);
    match home.and_then(|h| path.strip_prefix(&h).ok().map(|p| p.to_path_buf())) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// How much is logged, and how many past logs are kept (see `logging.rs`).
fn advanced_page() -> Vec<Group> {
    use crate::logging;
    let place = logging::dir().map_or("the app's global settings folder, in logs/".to_string(), |d| home_relative(&d));
    let mut counts = vec![1, 2, 5, 10, 20, logging::MAX_KEEP];
    counts.dedup();
    let items = vec![
        settings_row::item(
            "Log level",
            "Logs include file names and paths, but never note text.",
            vec!["logLevel".into(), "logging".into(), "level".into(), "verbosity".into(), "debug".into()],
            settings_row::dropdown(
                logging::LEVELS.iter().map(|(id, label, _)| (SharedString::from(*id), SharedString::from(*label))).collect(),
                |_: &App| SharedString::from(logging::level()),
                |id: SharedString, cx: &mut App| {
                    logging::set_level(&id);
                    cx.refresh_windows();
                },
            ),
        ),
        settings_row::item(
            "Past logs to keep",
            format!("Logs are saved in {place}. The log settings apply to all vaults."),
            vec!["logsKept".into(), "logging".into()],
            settings_row::dropdown(
                counts.iter().map(|n| (n.to_string().into(), n.to_string().into())).collect(),
                |_: &App| logging::keep().to_string().into(),
                |n: SharedString, cx: &mut App| {
                    logging::set_keep(n.parse().unwrap_or(logging::MIN_KEEP));
                    cx.refresh_windows();
                },
            ),
        ),
    ];
    vec![Group::new("Logs", items)]
}

const REPOSITORY: &str = "https://github.com/KarmaAlex/tephra";

/// Name, link and role of the main works Tephra builds on; the README has the full list.
const ATTRIBUTIONS: &[(&str, &str, &str)] = &[
    ("GPUI", "https://gpui.rs", "UI framework, by Zed"),
    ("RaTeX", "https://crates.io/crates/ratex-parser", "Maths typesetting, a Rust port of KaTeX"),
    ("MathJax", "https://www.mathjax.org", "Maths typesetting in PDF export, and for formulas RaTeX doesn't support"),
    ("Typst", "https://typst.app", "PDF export"),
    ("CodeMirror", "https://codemirror.net", "Source-mode editing engine"),
    ("Spellbook", "https://crates.io/crates/spellbook", "Spell checking with Hunspell dictionaries"),
    ("Catppuccin", "https://catppuccin.com", "Colours of the Catppuccin Macchiato theme, MIT license"),
    ("IBM Plex Sans", "https://github.com/IBM/plex", "Interface font, SIL Open Font License 1.1"),
    ("DejaVu", "https://dejavu-fonts.github.io", "Interface font, Bitstream Vera license"),
];

/// The version, the author, the repository and the works the app builds on.
fn about_page() -> Vec<Group> {
    let app = Item::custom(["about", "version", "Tephra", "KarmaAlex"].map(SharedString::from), |_, _, cx| {
        h_flex()
            .relative()
            .gap(r(16.))
            .pb(r(8.))
            .child(img(crate::icons::LOGO).w(r(52.)).h(r(52.)))
            .child(
                v_flex()
                    .child(div().text_size(r(19.)).font_weight(FontWeight::SEMIBOLD).child("Tephra"))
                    .child(div().text_size(r(14.)).text_color(cx.theme().muted_foreground).child(concat!("Version ", env!("CARGO_PKG_VERSION"), ", by KarmaAlex"))),
            )
            .children(crate::script::probe(|| "about:app".into(), cx))
            .into_any_element()
    });
    let source = settings_row::item(
        "Source code",
        "MIT license",
        vec!["GitHub".into(), "repository".into(), "license".into()],
        settings_row::Control::new(|_, _, _| Button::new("about-repository").label("github.com/KarmaAlex/tephra").link().p_0().h_auto().on_click(|_, _, cx| cx.open_url(REPOSITORY)).into_any_element()),
    );
    let works = Item::custom(std::iter::once("attributions".into()).chain(ATTRIBUTIONS.iter().map(|(name, _, _)| SharedString::from(*name))), |_, _, cx| {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .relative()
            .pt(r(8.))
            .gap(r(6.))
            .children(ATTRIBUTIONS.iter().map(|(name, url, role)| {
                let link = Button::new(*name).label(*name).link().p_0().h_auto().on_click(move |_, _, cx| cx.open_url(url));
                h_flex().w_full().gap(r(16.)).child(h_flex().w(r(120.)).flex_none().child(link)).child(note(*role, muted).flex_1().min_w_0())
            }))
            .children(crate::script::probe(|| "about:attributions".into(), cx))
            .into_any_element()
    });
    vec![Group::new("", vec![app, source]), Group::new("Built with", vec![works])]
}

/// The themes as small previews, in the light or dark colours in use; clicking one applies it.
fn theme_picker(cx: &App) -> Item {
    use crate::ui::r;
    use gpui_kit::component::IconName;
    let mut keywords: Vec<SharedString> = ["Theme", "cssTheme", "Default", "colours", "colors"].map(SharedString::from).to_vec();
    keywords.extend(cx.try_global::<crate::theme::ThemeCss>().into_iter().flat_map(|t| &t.themes).map(SharedString::from));
    let installed_in = crate::theme::themes_dir().map_or("the app's global settings folder, in themes/".to_string(), |d| home_relative(&d));
    Item::custom(keywords, move |place, _, cx| {
        let theme = cx.theme();
        let (muted, accent) = (theme.muted_foreground, theme.primary);
        let root = cx.try_global::<crate::theme::ThemeCss>().map(|t| t.root.clone()).unwrap_or_default();
        let current = crate::theme::css_theme(cx, &root);
        let cards = crate::theme::swatches(cx);
        v_flex()
            .w_full()
            .pt(r(12.))
            .gap(r(8.))
            .child(div().grid().grid_cols(((place.room / 125.) as u16).clamp(2, 5)).gap(r(10.)).children(cards.iter().enumerate().map(|(i, s)| {
                let on = s.theme == current;
                let full = if s.theme.is_empty() { SharedString::from("Default") } else { SharedString::from(s.theme.clone()) };
                let name = SharedString::from(crate::theme::short_name(&full).to_string());
                let bar = |w: f32, c: Hsla| div().w(r(w)).h(r(5.)).rounded(r(3.)).bg(c);
                let (value, key) = (s.theme.clone(), settings_row::slug(&full));
                // the outline keeps its width when the card is chosen, so nothing shifts
                Button::new(("theme", i))
                    .ghost()
                    .selected(on)
                    .accessibility_label(full.clone())
                    .tooltip(full)
                    .h_auto()
                    .p_0()
                    .rounded(crate::ui::p(cx, 11.))
                    .border_2()
                    .border_color(if on { accent } else { s.edge })
                    .bg(s.page)
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .relative()
                            .w_full()
                            .child(h_flex().h(r(26.)).px(r(9.)).gap(r(5.)).bg(s.side).child(bar(26., s.accent)).child(bar(18., s.edge)).child(div().flex_1()).children(on.then(|| Icon::new(IconName::Check).small().text_color(s.link))))
                            .child(
                                v_flex()
                                    .px(r(9.))
                                    .py(r(8.))
                                    .gap(r(2.))
                                    .items_start()
                                    .child(div().w_full().truncate().text_size(r(14.)).font_weight(FontWeight::SEMIBOLD).text_color(s.text).child(name))
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .text_size(r(13.))
                                            .font_weight(FontWeight::NORMAL)
                                            .text_color(s.text)
                                            .child(div().text_color(s.link).underline().child("Link"))
                                            .child("and text"),
                                    ),
                            )
                            .children(crate::script::probe(move || format!("theme:{key}"), cx)),
                    )
                    .on_click(move |_, _, cx| {
                        crate::app_settings::AppSettings::set(cx, "cssTheme", Value::from(value.clone()));
                        crate::theme::reload(cx);
                    })
            })))
            .child(note(format!("Obsidian themes from this vault and your themes folder ({installed_in}) are listed here too."), muted))
            .into_any_element()
    })
}

/// "1 variable", "4 variables".
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Light or dark, the theme, the scale and CSS snippets (GPUI has no CSS engine: only variables
/// apply; see `theme.rs`).
fn appearance_page(cx: &App) -> Vec<Group> {
    let Some(t) = cx.try_global::<crate::theme::ThemeCss>() else { return Vec::new() };
    let set_and_reload = |key: &'static str, v: Value, cx: &mut App| {
        crate::app_settings::AppSettings::set(cx, key, v);
        crate::theme::reload(cx);
    };
    let colours = settings_row::item(
        "Colours",
        "System uses the light or dark mode of your desktop.",
        vec!["baseTheme".into(), "colors".into(), "dark".into(), "light".into()],
        settings_row::segmented(
            &[("system", "System"), ("light", "Light"), ("dark", "Dark")],
            |cx: &App| SharedString::from(crate::theme::base_theme(cx)),
            move |v: &'static str, cx: &mut App| set_and_reload("baseTheme", Value::from(v), cx),
        ),
    );
    let scale = settings_row::item(
        "Interface scale",
        "Changes the size of text, icons and panels.",
        vec!["uiScale".into(), "size".into(), "zoom".into()],
        settings_row::dropdown(
            [75, 80, 90, 100, 110, 125, 150, 175, 200].iter().map(|p| (SharedString::from(format!("{}", *p as f32 / 100.0)), SharedString::from(format!("{p}%")))).collect(),
            |cx: &App| SharedString::from(format!("{}", (crate::theme::ui_scale(cx) * 100.0).round() / 100.0)),
            |v: SharedString, cx: &mut App| {
                if let Ok(f) = v.parse::<f64>() {
                    crate::app_settings::AppSettings::set(cx, "uiScale", Value::from(f));
                    crate::theme::apply(None, cx);
                }
            },
        ),
    );
    let mut snippets = Vec::new();
    for rep in t.reports.iter().filter(|r| !r.is_theme) {
        let name = rep.name.clone();
        let mut about = Vec::new();
        if rep.callouts > 0 {
            about.push(count(rep.callouts, "callout colour"));
        }
        if rep.global_vars > 0 {
            about.push(count(rep.global_vars, "variable"));
        }
        if !rep.classes.is_empty() {
            about.push(format!("{} for notes with the class {}, even when this is off", count(rep.class_vars, "variable"), rep.classes.join(", ")));
        }
        if rep.ignored > 0 {
            about.push(format!("{} ignored", count(rep.ignored, "rule")));
        }
        let n1 = name.clone();
        snippets.push(settings_row::item(
            name.clone(),
            about.join(" · "),
            vec!["CSS snippet".into()],
            settings_row::switch(
                move |cx: &App| cx.try_global::<crate::theme::ThemeCss>().is_some_and(|t| t.reports.iter().any(|r| r.name == n1 && r.enabled && !r.is_theme)),
                move |on: bool, cx: &mut App| {
                    let root = cx.try_global::<crate::theme::ThemeCss>().map(|t| t.root.clone()).unwrap_or_default();
                    let mut list = crate::theme::enabled_snippets(cx, &root);
                    list.retain(|n| *n != name);
                    if on {
                        list.push(name.clone());
                    }
                    set_and_reload("enabledCssSnippets", Value::from(list), cx);
                },
            ),
        ));
    }
    // what applies, with examples of the rules that don't
    let reports: Rc<Vec<_>> = Rc::new(t.reports.iter().filter(|r| r.ignored > 0).cloned().collect());
    snippets.push(Item::custom(["CSS snippets".into(), "reload themes and snippets".into()], move |_, _, cx| {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .w_full()
            .pt(r(10.))
            .gap(r(10.))
            .child(note("Snippets are read from .obsidian/snippets. Only their CSS variables are used. Rules that style elements directly are ignored.", muted))
            .children(reports.iter().map(|r| {
                v_flex()
                    .gap_0p5()
                    .child(note(format!("Ignored in {}, for example:", r.name), muted))
                    .children(r.examples.iter().map(|e| div().pl_3().text_xs().text_color(muted).font_family(cx.theme().mono_font_family.clone()).child(e.clone())))
            }))
            .child(h_flex().child(Button::new("reload-css").label("Reload themes and snippets").small().outline().on_click(|_, _, cx| crate::theme::reload(cx))))
            .into_any_element()
    }));
    vec![Group::new("Theme", vec![colours, theme_picker(cx)]), Group::new("Size", vec![scale]), Group::new("CSS snippets", snippets)]
}

/// Where pasted and dropped images are saved.
fn attachment_items() -> Vec<Item> {
    use crate::app_settings::{attachment_folder, AppSettings, AttachmentMode, ATTACHMENT_FOLDER};
    // the vault's own setting applies until one is chosen here
    let current = |cx: &App| -> String {
        let vault = cx.try_global::<crate::embeds::VaultRoot>().map(|r| crate::embeds::Vault::obsidian_attachment_setting(&r.0));
        attachment_folder(cx).or(vault.flatten()).unwrap_or_else(|| "/".into())
    };
    vec![
        settings_row::item(
            "Save new attachments in",
            "Where pasted and dropped images are saved.",
            vec!["attachment".into(), "image".into(), "paste".into()],
            settings_row::dropdown(
                AttachmentMode::ALL.iter().map(|(_, id, label)| (SharedString::from(*id), SharedString::from(*label))).collect(),
                move |cx: &App| {
                    let (m, _) = AttachmentMode::parse(&current(cx));
                    SharedString::from(AttachmentMode::ALL.iter().find(|a| a.0 == m).map_or("vault", |a| a.1))
                },
                move |id: SharedString, cx: &mut App| {
                    let Some((m, _, _)) = AttachmentMode::ALL.iter().find(|a| a.1 == id.as_ref()) else { return };
                    let (_, folder) = AttachmentMode::parse(&current(cx));
                    AppSettings::set(cx, ATTACHMENT_FOLDER, Value::from(m.value(&folder)));
                },
            ),
        ),
        settings_row::item(
            "Attachment folder",
            "The path of the folder, or the name of the subfolder, if one is chosen above.",
            vec!["attachment".into(), "folder".into()],
            settings_row::input(
                move |cx: &App| SharedString::from(AttachmentMode::parse(&current(cx)).1),
                move |v: SharedString, cx: &mut App| {
                    let (m, folder) = AttachmentMode::parse(&current(cx));
                    if folder == v.as_ref() || matches!(m, AttachmentMode::VaultFolder | AttachmentMode::NoteFolder) {
                        return;
                    }
                    AppSettings::set(cx, ATTACHMENT_FOLDER, Value::from(m.value(&v)));
                },
            ),
        ),
    ]
}
