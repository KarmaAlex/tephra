//! The settings pages for the environments of a plugin with `environments` in its manifest: the
//! list below the plugin's settings, a page for each environment, one for adding, and one for
//! exchanging them as a file ([`share`]). Each is a page of the Settings window, so nothing opens
//! over it.
//!
//! What they write is described in `tephra_plugin_api::environments`. The plugin says what its
//! environments are like now and how they come, and draws the preview.

mod share;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{json, Map, Value};
use tephra_plugin_api::environments::{self as env, Appearance, Change, Changes, Custom, Customs, Environment, APPEARANCE, CHANGES, CUSTOM, MAX_CUSTOM, STYLES};
use tephra_plugin_api::{Callout, Item as NoteItem};

use self::share::{Known, Shared, State};
use super::api::*;
use super::draw::hsla_of;
use super::editing_toolbar::hex;
use super::external_notes::{finish, Rules};
use super::{PluginHost, SettingKind};
use crate::settings_row::{self, Item};
use crate::settings_ui::{self, open_plugin_page, Group};
use crate::ui::{p, r};

const ADD: &str = "add";
const SHARE: &str = "share";
/// Paths of environments start with it, so that no type is mistaken for a page.
const ONE: &str = "type/";
/// Notes listed where an environment is used.
const MAX_NOTES: usize = 50;

pub(super) fn pages(rules: Rc<Rules>) -> SettingsPages {
    SettingsPages {
        page: Rc::new(move |path, cx| {
            let page = |title: &str, groups| Some(SettingsPage { title: title.to_string().into(), groups });
            match path {
                "" => page("Environments", list(&rules)),
                ADD => page("Add environment", adding(&rules, cx)),
                SHARE => page("Import and export", sharing(&rules, cx)),
                _ => {
                    let callout = rules.callouts().iter().find(|c| Some(about(c).key.as_str()) == path.strip_prefix(ONE))?;
                    page(&about(callout).name.clone(), one(&rules, callout, cx))
                }
            }
        }),
    }
}

/// What the pages keep while the Settings window is open.
#[derive(Default)]
struct Kept {
    window: Option<EntityId>,
    /// The name and type of an environment being added.
    name: String,
    kind: String,
    /// A file being imported.
    file: Option<Incoming>,
    /// What became of the last import or export, and whether it failed.
    message: Option<(SharedString, bool)>,
    /// What was done last, and the settings from before.
    undo: Option<(SharedString, Vec<(String, Value)>)>,
    /// Notes that use an environment, for one state of the vault.
    used: Option<(String, u64, Rc<Vec<Used>>)>,
}
impl Global for Kept {}

#[derive(Clone)]
struct Incoming {
    from: SharedString,
    shared: Rc<Shared>,
    replace: bool,
    activate: bool,
}

struct Used {
    note: String,
    line: usize,
    times: usize,
}

/// The state of the open window; that of an earlier one is dropped.
fn kept(cx: &mut App) -> &mut Kept {
    let window = settings_ui::current(cx);
    if cx.try_global::<Kept>().is_none_or(|k| k.window != window) {
        cx.set_global(Kept { window, ..Default::default() });
    }
    cx.global_mut::<Kept>()
}

fn read<T>(cx: &App, f: impl FnOnce(&Kept) -> T) -> Option<T> {
    cx.try_global::<Kept>().filter(|k| k.window == settings_ui::current(cx)).map(f)
}

/// Every callout of these plugins has one; without it a page would show an empty row.
fn about(c: &Callout) -> &Environment {
    static NONE: std::sync::LazyLock<Environment> = std::sync::LazyLock::new(Environment::default);
    c.environment.as_ref().unwrap_or(&NONE)
}

fn stock<'a>(rules: &'a Rules, key: &str) -> Option<&'a Callout> {
    rules.stock().iter().find(|c| about(c).key == key)
}

/// How a note names the type: the longest of its names is the one that reads best.
fn kind_of(c: &Callout) -> &str {
    c.kinds.iter().max_by_key(|k| k.len()).map_or("", String::as_str)
}

// ---- changing ------------------------------------------------------------------------------

/// What people changed, as the settings hold it.
#[derive(Clone, PartialEq)]
struct Store {
    customs: Customs,
    changes: Changes,
    appearance: Appearance,
}

fn settings_of(id: &str, cx: &App) -> Map<String, Value> {
    let host = cx.global::<PluginHost>();
    host.manifests().iter().filter(|m| m.id == id).flat_map(|m| &m.settings).map(|s| (s.key.to_string(), host.setting(id, s.key))).collect()
}

fn store(id: &str, cx: &App) -> Store {
    let s = settings_of(id, cx);
    // the plugin has the last word on types of its own
    Store { customs: env::customs(&s, |_| false), changes: env::changes(&s), appearance: env::appearance(&s) }
}

/// Changes the settings. `done`: what to offer to undo.
fn edit(id: PluginId, done: Option<SharedString>, cx: &mut App, f: impl FnOnce(&mut Store)) {
    let before = store(id, cx);
    let mut after = before.clone();
    f(&mut after);
    after.changes.retain(|_, c| *c != Change::default());
    after.appearance.values_mut().for_each(|p| p.retain(|_, e| !e.is_empty()));
    after.appearance.retain(|_, p| !p.is_empty());
    if after == before {
        return;
    }
    let text = |v: Value| Value::from(v.to_string());
    let values = vec![(CUSTOM, text(json!(after.customs))), (CHANGES, text(json!(after.changes))), (APPEARANCE, text(json!(after.appearance)))];
    apply(id, done, values, cx);
}

fn apply(id: PluginId, done: Option<SharedString>, values: Vec<(&str, Value)>, cx: &mut App) {
    let host = cx.global::<PluginHost>();
    let before = values.iter().map(|(k, _)| (k.to_string(), host.setting(id, k))).collect();
    kept(cx).undo = done.map(|d| (d, before));
    PluginHost::set_settings(cx, id, values);
}

fn undo(id: PluginId, cx: &mut App) {
    if let Some((_, values)) = kept(cx).undo.take() {
        PluginHost::set_settings(cx, id, values.iter().map(|(k, v)| (k.as_str(), v.clone())).collect());
    }
}

/// The palette in use and the name of the colour in it: ("lightPalette", "light").
fn palette(id: &str, setting: &str, cx: &App) -> (String, SharedString) {
    let host = cx.global::<PluginHost>();
    let value = host.setting(id, setting).as_str().unwrap_or_default().to_string();
    let label = palettes(id, setting, cx).into_iter().find(|(v, _)| *v == value).map_or("", |(_, l)| l);
    (value, label.into())
}

fn palettes(id: &str, setting: &str, cx: &App) -> Vec<(&'static str, &'static str)> {
    let spec = cx.global::<PluginHost>().manifests().into_iter().find(|m| m.id == id).and_then(|m| m.settings.into_iter().find(|s| s.key == setting));
    match spec.map(|s| s.kind) {
        Some(SettingKind::Choice(options)) => options,
        _ => Vec::new(),
    }
}

// ---- the list ------------------------------------------------------------------------------

fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_size(r(13.)).text_color(cx.theme().muted_foreground).child(text.into())
}

fn button(id: &'static str, label: impl Into<SharedString>, cx: &App) -> Button {
    Button::new(id).label(label).outline().h(r(34.)).px(r(12.)).rounded(p(cx, 8.)).text_size(r(14.)).font_weight(FontWeight::NORMAL)
}

fn probed(key: impl Into<String>, child: impl IntoElement, cx: &App) -> Div {
    let key = key.into();
    div().relative().flex_none().child(child).children(crate::script::probe(move || key, cx))
}

fn list(rules: &Rc<Rules>) -> Vec<Group> {
    let id = rules.id();
    let intro = Item::custom(["environments", "import", "export", "add"].map(SharedString::from), move |_, _, cx| {
        let done = read(cx, |k| k.undo.as_ref().map(|(done, _)| done.clone())).flatten();
        let add = button("env-add", "Add environment…", cx).icon(Icon::new(IconName::Plus).small()).on_click(move |_, window, cx| {
            let k = kept(cx);
            (k.name, k.kind) = Default::default();
            open_plugin_page(id, ADD, window, cx);
        });
        let share = button("env-share", "Import and export…", cx).on_click(move |_, window, cx| {
            let k = kept(cx);
            (k.file, k.message) = Default::default();
            open_plugin_page(id, SHARE, window, cx);
        });
        let undo = done.map(|done| {
            let button = Button::new("env-undo").label("Undo").ghost().h(r(26.)).px(r(8.)).text_size(r(13.)).on_click(move |_, _, cx| undo(id, cx));
            h_flex().gap(r(8.)).pl(r(12.)).pr(r(6.)).py(r(5.)).rounded(p(cx, 8.)).bg(cx.theme().foreground.opacity(0.06)).child(div().flex_1().min_w_0().text_size(r(13.)).child(done)).child(probed("env:undo", button, cx))
        });
        v_flex()
            .w_full()
            .pt(r(4.))
            .pb(r(12.))
            .gap(r(12.))
            .child(muted("Environments are callouts for theorems, definitions, figures and similar parts of a note. Most are numbered automatically, and links to them show the number. Choose one to change its name, link text and colours.", cx))
            .child(h_flex().flex_wrap().gap(r(8.)).child(probed("env:add", add, cx)).child(probed("env:share", share, cx)))
            .children(undo)
            .into_any_element()
    });
    let (built_in, added): (Vec<&Callout>, Vec<&Callout>) = rules.callouts().iter().partition(|c| stock(rules, &about(c).key).is_some());
    let rows = |callouts: Vec<&Callout>| callouts.into_iter().map(|c| row(rules, c)).collect::<Vec<_>>();
    let mut groups = vec![Group::new("Environments", vec![intro])];
    if !added.is_empty() {
        groups.push(Group::new("Added by you", rows(added)));
        groups.push(Group::new("Built in", rows(built_in)));
    } else {
        groups[0].items.extend(rows(built_in));
    }
    groups
}

/// An environment in the list: its colour and name, what to write for it and what links show.
fn row(rules: &Rc<Rules>, c: &Callout) -> Item {
    let (id, about, kind) = (rules.id(), about(c).clone(), kind_of(c).to_string());
    let (light, dark) = (hsla_of(&c.light), hsla_of(&c.dark));
    let words = [about.name.clone(), about.abbr.clone(), "environment".into()].into_iter().chain(c.kinds.clone()).map(SharedString::from);
    let rules = rules.clone();
    Item::custom(words, move |place, _, cx| {
        let theme = cx.theme();
        let color = if theme.mode.is_dark() { dark } else { light };
        let dot = div().flex_none().size(r(12.)).rounded(r(4.)).when(about.colored, |d| d.bg(color)).when(!about.colored, |d| d.border_1().border_color(theme.muted_foreground));
        let written: SharedString = if kind.is_empty() { "$$ … $$".into() } else { format!("[!{kind}]").into() };
        let path = format!("{ONE}{}", about.key);
        let key = about.key.clone();
        let link = sample(&rules, &about.key).map(|(_, link)| link).unwrap_or_default();
        let content = h_flex()
            .w_full()
            .gap(r(10.))
            .text_size(r(14.))
            .font_weight(FontWeight::NORMAL)
            .child(dot)
            .child(h_flex().flex_1().min_w_0().child(div().truncate().font_weight(FontWeight::MEDIUM).child(about.name.clone())))
            .when(place.room >= 420., |d| d.child(div().flex_none().w(r(150.)).truncate().text_size(r(13.)).font_family(theme.mono_font_family.clone()).text_color(theme.muted_foreground).child(written)))
            .child(h_flex().flex_none().w(r(110.)).justify_end().child(div().truncate().text_size(r(13.)).text_color(theme.muted_foreground).child(link)))
            .child(Icon::new(IconName::ChevronRight).small().text_color(theme.muted_foreground));
        let button = Button::new(SharedString::from(format!("env-{}-{key}", place.page)))
            .ghost()
            .accessibility_label(SharedString::from(format!("Change {}", about.name)))
            .w_full()
            .h(r(36.))
            .px(r(8.))
            .rounded(p(cx, 6.))
            .child(content)
            .on_click(move |_, window, cx| open_plugin_page(id, path.clone(), window, cx));
        // the row's text lines up with the page, its highlight reaches past it
        let row = div().relative().mx(r(-8.)).child(button).children(crate::script::probe(move || format!("env:{key}"), cx));
        div().w_full().child(row).into_any_element()
    })
}

// ---- one environment -----------------------------------------------------------------------

/// The title and the text of the callout in a preview.
fn example(key: &str) -> (&'static str, &'static str) {
    match key {
        "algorithm" => ("Euclid", "\\WHILE{$b \\ne 0$}\n\\STATE $(a, b) \\gets (b, a \\bmod b)$\n\\ENDWHILE"),
        "figure" | "subfigure" => ("The unit circle", "$x^2 + y^2 = 1$"),
        "table" => ("Small squares", "| $n$ | 1 | 2 | 3 |\n| --- | --- | --- | --- |\n| $n^2$ | 1 | 4 | 9 |"),
        _ => ("Triangle inequality", "For all real $x$ and $y$, $|x + y| \\le |x| + |y|$."),
    }
}

/// The label an environment gets and what links to it show, in a note's first section.
fn sample(rules: &Rules, key: &str) -> Option<(String, SharedString)> {
    let c = rules.callouts().iter().find(|c| about(c).key == key)?;
    let callout = |kind: &str, parent| NoteItem::Callout { kind: kind.into(), parent };
    let mut items = vec![NoteItem::Heading { level: 2 }];
    match c.kinds.first() {
        None => items.push(NoteItem::Equation { tag: None, referenced: true }),
        Some(kind) if key == "subfigure" => items.extend([callout("figure", None), callout(kind, Some(1))]),
        Some(kind) => items.push(callout(kind, None)),
    }
    let label = rules.sample(items)?;
    let title = if c.kinds.is_empty() { "" } else { example(key).0 };
    Some((label.text, finish(&label.reference, title, "Note.md").into()))
}

fn preview(rules: &Rc<Rules>, c: &Callout) -> Item {
    let (key, kind, rules) = (about(c).key.clone(), kind_of(c).to_string(), rules.clone());
    Item::custom(["preview".into()], move |_, window, cx| {
        let (title, body) = example(&key);
        let text = if kind.is_empty() { "$$\ne^{i\\pi} + 1 = 0\n$$".to_string() } else { format!("> [!{kind}] {title}\n> {}", body.replace('\n', "\n> ")) };
        let (label, link) = sample(&rules, &key).unwrap_or_default();
        let numbers = [(0, label)].into_iter().filter(|(_, l)| !l.is_empty()).collect();
        let shown = MarkdownRenderer::new(Rc::new(|_: &str| None)).with_numbers(numbers).render(&text, window, cx);
        let theme = cx.theme();
        v_flex()
            .relative()
            .w_full()
            .px(r(16.))
            .py(r(12.))
            .gap(r(8.))
            .rounded(p(cx, 10.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(shown)
            .child(h_flex().gap(r(6.)).child(muted("Links to it look like this:", cx)).child(div().text_size(r(14.)).text_color(theme.link).underline().child(link)))
            .children(crate::script::probe(|| "env:preview".into(), cx))
            .into_any_element()
    })
}

fn one(rules: &Rc<Rules>, c: &Callout, cx: &App) -> Vec<Group> {
    let id = rules.id();
    let now = about(c).clone();
    let key: Rc<str> = now.key.as_str().into();
    let built_in = stock(rules, &key).cloned();
    let added = built_in.is_none();
    let mut groups = vec![Group::new("", vec![preview(rules, c)])];

    // an added one holds its own names; of a built-in one, only what differs is kept
    let field = |title: &'static str, description: &'static str, default: String, get: fn(&Store, &str) -> Option<String>, set: fn(&mut Store, &str, Option<String>)| {
        let (k1, k2) = (key.clone(), key.clone());
        settings_row::item(
            title,
            description,
            vec![],
            settings_row::text_or(
                move |_: &App| default.clone().into(),
                move |cx: &App| get(&store(id, cx), &k1).unwrap_or_default().into(),
                move |v: SharedString, cx: &mut App| {
                    let v = v.trim();
                    edit(id, None, cx, |s| set(s, &k2, (!v.is_empty()).then(|| v.to_string())));
                },
            ),
        )
    };
    let original = built_in.as_ref().map(|c| about(c).clone()).unwrap_or_else(|| Environment { name: now.name.clone(), abbr: key.to_string(), ..Default::default() });
    let name = field(
        "Name",
        if c.kinds.is_empty() { "Used in links whose text contains {name}." } else { "Shown on its callouts, as in \"Theorem 1.1\"." },
        original.name,
        |s, k| s.changes.get(k).and_then(|c| c.name.clone()).or_else(|| Some(s.customs.get(k)?.name.clone())),
        |s, k, v| match (s.customs.get_mut(k), v) {
            (Some(custom), Some(v)) => {
                custom.name = v;
                s.changes.entry(k.into()).or_default().name = None;
            }
            // one without a name isn't an environment
            (Some(_), None) => {}
            (None, v) => s.changes.entry(k.into()).or_default().name = v,
        },
    );
    let abbr = field(
        "Short name",
        "Used in links instead of the full name, as in \"thm 1.1\" for \"Theorem 1.1\".",
        original.abbr,
        |s, k| s.changes.get(k).and_then(|c| c.abbr.clone()).or_else(|| Some(s.customs.get(k)?.abbr.clone()).filter(|a| a != k)),
        |s, k, v| match s.customs.get_mut(k) {
            Some(custom) => {
                custom.abbr = v.unwrap_or_else(|| k.to_string());
                s.changes.entry(k.into()).or_default().abbr = None;
            }
            None => s.changes.entry(k.into()).or_default().abbr = v,
        },
    );
    let inherited = {
        let theorem = || cx.global::<PluginHost>().setting(id, "theoremFormat").as_str().unwrap_or("{type} {number}").to_string();
        built_in.as_ref().map(|c| about(c).format.clone()).unwrap_or_else(theorem)
    };
    let format = field(
        "Link text",
        "The text shown for links to it. {number}, {name}, {abbr} (the short name), {title} and {file} (the note's name) are replaced by their values.",
        inherited,
        |s, k| s.changes.get(k)?.format.clone(),
        |s, k, v| s.changes.entry(k.into()).or_default().format = v,
    );
    let mut naming = vec![name, abbr];
    if now.numbered {
        naming.push(format);
    }
    groups.push(Group::new("Name and links", naming));

    if added {
        let looks: Vec<(SharedString, SharedString)> = STYLES.iter().filter_map(|s| Some(((*s).into(), stock(rules, s).map(|c| about(c).name.clone())?.into()))).collect();
        let (k1, k2, k3, k4) = (key.clone(), key.clone(), key.clone(), key.clone());
        let looks = settings_row::item(
            "Base style",
            "The environment whose frame and colours are used.",
            vec![],
            settings_row::dropdown(
                looks,
                move |cx: &App| store(id, cx).customs.get(&*k1).map(|c| c.style.clone()).unwrap_or_default().into(),
                move |v: SharedString, cx: &mut App| edit(id, None, cx, |s| if let Some(c) = s.customs.get_mut(&*k2) { c.style = v.to_string() }),
            ),
        );
        let numbered = settings_row::item(
            "Numbering",
            "Its callouts are numbered, and links show the number. When off, links show the title instead.",
            vec![],
            settings_row::switch(
                move |cx: &App| store(id, cx).customs.get(&*k3).is_some_and(|c| c.numbered),
                move |on: bool, cx: &mut App| edit(id, None, cx, |s| if let Some(c) = s.customs.get_mut(&*k4) { c.numbered = on }),
            ),
        );
        groups.push(Group::new("Look", vec![looks, numbered]));
    }
    if now.colored {
        let colors = [("Colour in light themes", "lightPalette", "light", c.light), ("Colour in dark themes", "darkPalette", "dark", c.dark)];
        let items = colors.into_iter().map(|(title, setting, mode, color)| color_item(id, &key, title, setting, mode, hsla_of(&color), cx));
        match groups.last_mut().filter(|_| added) {
            Some(look) => look.items.extend(items),
            None => groups.push(Group::new("Look", items.collect())),
        }
    }
    if !c.kinds.is_empty() {
        groups.push(Group::new("In your notes", vec![written(c), used(&key, c)]));
    }
    let store = store(id, cx);
    let changed = store.changes.contains_key(&*key) || store.appearance.values().any(|p| p.contains_key(&*key));
    if added || changed {
        groups.push(Group::new("", vec![last(id, key, now.name, added)]));
    }
    groups
}

fn color_item(id: PluginId, key: &Rc<str>, title: &'static str, setting: &'static str, mode: &'static str, color: Hsla, cx: &App) -> Item {
    let (name, label) = palette(id, setting, cx);
    let own = store(id, cx).appearance.get(&name).and_then(|p| p.get(&**key)).is_some_and(|e| e.contains_key(mode));
    let (k1, k2, name2) = (key.clone(), key.clone(), name.clone());
    let set = move |v: Option<String>, key: &str, palette: &str, cx: &mut App| {
        edit(id, None, cx, |s| {
            let entry = s.appearance.entry(palette.into()).or_default().entry(key.into()).or_default();
            match v {
                Some(v) => entry.insert(mode.into(), v.into()),
                None => entry.remove(mode),
            };
        })
    };
    let picker = settings_row::color(
        move |_: &App| color,
        // the picker can make a colour see-through, which the setting can't hold
        move |c: Hsla, cx: &mut App| set(Some(hex(Hsla { a: 1., ..c })), &k1, &name, cx),
    );
    let picker = picker.after(move |row, _, cx| {
        let (key, palette) = (k2.clone(), name2.clone());
        let label = "Reset to the palette's colour";
        let button = crate::ui::icon_button(SharedString::from(format!("{}-reset", row.id)), IconName::RotateCcw).w(r(30.)).h(r(30.)).accessibility_label(label).tooltip(label);
        own.then(|| probed(format!("env:{mode}-reset"), button.on_click(move |_, _, cx| set(None, &key, &palette, cx)), cx).into_any_element())
    });
    settings_row::item(title, format!("Used with the {label} palette. Each palette has its own colour."), vec![], picker)
}

fn written(c: &Callout) -> Item {
    let kinds: Vec<String> = c.kinds.iter().map(|k| format!("[!{k}]")).collect();
    Item::custom([kinds.join(" ").into()], move |_, _, cx| {
        let theme = cx.theme();
        let code = |k: &String| div().px(r(6.)).py(r(2.)).rounded(p(cx, 6.)).bg(theme.foreground.opacity(0.06)).font_family(theme.mono_font_family.clone()).text_size(r(13.)).child(k.clone());
        h_flex().w_full().flex_wrap().pt(r(8.)).gap(r(6.)).child(muted(if kinds.len() == 1 { "Start a callout with" } else { "Start a callout with any of these:" }, cx)).children(kinds.iter().map(code)).into_any_element()
    })
}

/// The notes with these types, once for each state of the vault.
fn uses(key: &str, kinds: &[String], cx: &mut App) -> Rc<Vec<Used>> {
    let Some(vault) = WorkspaceHandle::current(cx).and_then(|w| w.vault(cx)) else { return Rc::default() };
    let vault = vault.borrow();
    let generation = vault.index.generation();
    if let Some((_, _, used)) = kept(cx).used.as_ref().filter(|(k, g, _)| k == key && *g == generation) {
        return used.clone();
    }
    let mut used: Vec<Used> = vault
        .index
        .notes()
        .filter_map(|n| {
            let mut found = n.callouts.iter().filter(|c| kinds.contains(&c.kind));
            let line = found.next()?.line;
            Some(Used { note: n.path.clone(), line, times: 1 + found.count() })
        })
        .collect();
    used.sort_by(|a, b| b.times.cmp(&a.times).then_with(|| a.note.cmp(&b.note)));
    let used = Rc::new(used);
    kept(cx).used = Some((key.to_string(), generation, used.clone()));
    used
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn used(key: &Rc<str>, c: &Callout) -> Item {
    let (key, kinds) = (key.clone(), c.kinds.clone());
    Item::custom(["used".into()], move |_, _, cx| {
        let used = uses(&key, &kinds, cx);
        let total: usize = used.iter().map(|u| u.times).sum();
        let summary = if used.is_empty() { "Not used in any note yet.".to_string() } else { format!("Used {} in {}.", count(total, "time"), count(used.len(), "note")) };
        let rows = used.iter().take(MAX_NOTES).enumerate().map(|(i, u)| {
            let (note, line) = (u.note.clone(), u.line);
            let name = u.note.strip_suffix(".md").unwrap_or(&u.note).to_string();
            crate::ui::list_row(("env-used", i), 0, false, cx)
                .child(Icon::new(IconName::FileText).small().text_color(cx.theme().muted_foreground))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(muted(u.times.to_string(), cx))
                .on_click(move |_, window, cx| {
                    let Some(ws) = WorkspaceHandle::current(cx) else { return };
                    let at = ws.note_text(&note, cx).map_or(0, |t| t.split_inclusive('\n').take(line).map(str::len).sum());
                    window.close_dialog(cx);
                    ws.open(&note, OpenAt::Offset(at), false, window, cx);
                })
        });
        let more = used.len().saturating_sub(MAX_NOTES);
        v_flex()
            .relative()
            .w_full()
            .pt(r(8.))
            .gap(r(4.))
            .child(muted(summary, cx))
            .child(v_flex().mx(r(-8.)).children(rows))
            .children((more > 0).then(|| muted(format!("And {more} more."), cx)))
            .children(crate::script::probe(|| "env:used".into(), cx))
            .into_any_element()
    })
}

/// Goes back to how the environment came, or deletes an added one. Both can be undone.
fn last(id: PluginId, key: Rc<str>, name: String, added: bool) -> Item {
    Item::custom([if added { "delete" } else { "reset" }.into()], move |_, _, cx| {
        let (key, name) = (key.clone(), name.clone());
        let forget = |s: &mut Store, key: &str| {
            s.customs.remove(key);
            s.changes.remove(key);
            s.appearance.values_mut().for_each(|p| drop(p.remove(key)));
        };
        let (label, hint) = if added { ("Delete environment", "The text of your notes stays the same, but its callouts are no longer numbered or coloured.") } else { ("Reset to default", "Restores its original name, link text and colours.") };
        let button = button("env-last", label, cx).on_click(move |_, window, cx| {
            let done = if added { format!("Deleted {name}.") } else { format!("Reset {name}.") };
            edit(id, Some(done.into()), cx, |s| forget(s, &key));
            open_plugin_page(id, "", window, cx);
        });
        h_flex().w_full().pt(r(16.)).flex_wrap().gap(r(12.)).child(probed("env:last", button, cx)).child(muted(hint, cx).flex_1().min_w(r(240.))).into_any_element()
    })
}

// ---- adding one ----------------------------------------------------------------------------

/// The type being added, or what is wrong with it. `None`: nothing was typed yet.
fn draft(rules: &Rules, cx: &App) -> Result<(String, String), Option<&'static str>> {
    let (name, kind) = read(cx, |k| (k.name.trim().to_string(), k.kind.trim().to_string())).unwrap_or_default();
    let key = if kind.is_empty() { suggested(&name) } else { kind.clone() };
    if rules.callouts().iter().any(|c| about(c).key == key || c.kinds.contains(&key)) {
        return Err(Some("An environment with this type already exists. Choose another type."));
    }
    if store(rules.id(), cx).customs.len() >= MAX_CUSTOM {
        return Err(Some("You can add up to 64 environments. Delete one first."));
    }
    if key.is_empty() && !name.is_empty() {
        return Err(Some("Enter a type as well. None can be suggested, because the name has no letters from a to z."));
    }
    if !env::valid_key(&key) && (!kind.is_empty() || !name.is_empty()) {
        return Err(Some("Use only lowercase letters from a to z, digits and hyphens in the type. Start with a letter, and use 40 characters at most."));
    }
    if name.is_empty() {
        return Err(None);
    }
    Ok((name, key))
}

/// The type a name suggests: "Open problem" is `open-problem`.
fn suggested(name: &str) -> String {
    settings_row::slug(name).chars().take(40).collect::<String>().trim_end_matches('-').to_string()
}

fn adding(rules: &Rc<Rules>, _: &App) -> Vec<Group> {
    let id = rules.id();
    let name = settings_row::item(
        "Name",
        "Shown on its callouts, as in \"Theorem 1.1\". Any language works.",
        vec![],
        settings_row::text_or(|_: &App| "Observation".into(), |cx: &App| read(cx, |k| k.name.clone()).unwrap_or_default().into(), |v: SharedString, cx: &mut App| {
            kept(cx).name = v.to_string();
            cx.refresh_windows();
        }),
    );
    let kind = settings_row::described(
        "Type",
        |cx: &App| {
            let (name, kind) = read(cx, |k| (k.name.trim().to_string(), k.kind.trim().to_string())).unwrap_or_default();
            let key = [kind, suggested(&name), "observation".into()].into_iter().find(|k| !k.is_empty()).unwrap_or_default();
            format!("The word that starts its callouts in a note, as in > [!{key}]. It can't be changed later.").into()
        },
        [],
        settings_row::text_or(
            |cx: &App| Some(suggested(&read(cx, |k| k.name.clone()).unwrap_or_default())).filter(|k| !k.is_empty()).unwrap_or_else(|| "observation".into()).into(),
            |cx: &App| read(cx, |k| k.kind.clone()).unwrap_or_default().into(),
            |v: SharedString, cx: &mut App| {
                kept(cx).kind = v.to_string();
                cx.refresh_windows();
            },
        ),
    );
    let rules = rules.clone();
    let create = Item::custom([], move |_, _, cx| {
        let draft = draft(&rules, cx);
        let problem = draft.as_ref().err().copied().flatten();
        let button = button("env-create", "Add environment", cx).primary().disabled(draft.is_err()).when(draft.is_err(), |b| b.tooltip(problem.unwrap_or("Enter a name first."))).on_click(move |_, window, cx| {
            let Ok((name, key)) = &draft else { return };
            let custom = Custom { name: name.clone(), abbr: key.clone(), style: STYLES[0].into(), numbered: true, retired: false, light: None, dark: None };
            edit(id, None, cx, |s| drop(s.customs.insert(key.clone(), custom)));
            open_plugin_page(id, format!("{ONE}{key}"), window, cx);
        });
        v_flex()
            .w_full()
            .pt(r(16.))
            .gap(r(12.))
            .children(problem.map(|p| div().text_size(r(13.)).text_color(cx.theme().danger).child(p)))
            .child(h_flex().gap(r(12.)).child(probed("env:create", button, cx)).child(muted("You can set its colours and link text afterwards.", cx).flex_1().min_w_0()))
            .into_any_element()
    });
    vec![Group::new("", vec![name, kind, create])]
}

// ---- import and export ---------------------------------------------------------------------

/// Calls `f` with what a file can hold here.
fn with_known<T>(rules: &Rules, cx: &App, f: impl FnOnce(&Known) -> T) -> T {
    let keys = |colored: bool| rules.stock().iter().map(about).filter(|e| !colored || e.colored).map(|e| e.key.as_str()).collect::<Vec<_>>();
    let names = |setting| palettes(rules.id(), setting, cx).into_iter().map(|(v, _)| v).collect();
    let all = keys(false);
    let taken = all.iter().copied().chain(rules.stock().iter().flat_map(|c| c.kinds.iter().map(String::as_str))).collect();
    f(&Known { keys: all, taken, colored: keys(true), palettes: [names("lightPalette"), names("darkPalette")] })
}

fn mine(rules: &Rules, cx: &App) -> Shared {
    with_known(rules, cx, |known| Shared::of(rules.settings(), known))
}

fn say(message: impl Into<SharedString>, failed: bool, cx: &mut App) {
    kept(cx).message = Some((message.into(), failed));
    cx.refresh_windows();
}

fn receive(rules: &Rules, from: &str, text: &str, cx: &mut App) {
    match with_known(rules, cx, |known| Shared::from_file(text, known)) {
        Ok(shared) => {
            let k = kept(cx);
            k.message = None;
            k.file = Some(Incoming { from: from.to_string().into(), shared: Rc::new(shared), replace: false, activate: false });
            cx.refresh_windows();
        }
        Err(e) => say(e, true, cx),
    }
}

fn save(rules: &Rules, window: &mut Window, cx: &mut App) {
    let text = mine(rules, cx).to_file();
    let folder = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map_or_else(|| ".".into(), std::path::PathBuf::from);
    let picked = cx.prompt_for_new_path(&folder, Some("environments.json"));
    window
        .spawn(cx, async move |cx| {
            let picked = picked.await;
            let _ = cx.update(|_, cx| match picked {
                Ok(Ok(Some(path))) => match std::fs::write(&path, text) {
                    Ok(()) => say(format!("Saved {}.", path.display()), false, cx),
                    Err(e) => {
                        log::error!("could not save environments to {}: {e}", path.display());
                        say(format!("Could not save the file: {e}. Choose another place for it."), true, cx);
                    }
                },
                Ok(Err(e)) => say(format!("Could not open the file picker: {e}. Use the clipboard instead."), true, cx),
                _ => {}
            });
        })
        .detach();
}

fn choose(rules: Rc<Rules>, window: &mut Window, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Import environments".into()) });
    window
        .spawn(cx, async move |cx| {
            let picked = picked.await;
            let _ = cx.update(|_, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else { return };
                    match std::fs::read_to_string(&path) {
                        Ok(text) => receive(&rules, &path.file_name().unwrap_or_default().to_string_lossy(), &text, cx),
                        Err(e) => say(format!("Could not read the file: {e}. Choose another file."), true, cx),
                    }
                }
                Ok(Err(e)) => say(format!("Could not open the file picker: {e}. Use the clipboard instead."), true, cx),
                _ => {}
            });
        })
        .detach();
}

fn sharing(rules: &Rc<Rules>, cx: &App) -> Vec<Group> {
    let mut groups = Vec::new();
    if let Some((message, failed)) = read(cx, |k| k.message.clone()).flatten() {
        let line = Item::custom([], move |_, _, cx| {
            let theme = cx.theme();
            let color = if failed { theme.danger } else { theme.foreground };
            div().relative().w_full().px(r(12.)).py(r(8.)).rounded(p(cx, 8.)).bg(theme.foreground.opacity(0.06)).text_size(r(13.)).text_color(color).child(message.clone()).children(crate::script::probe(|| "env:message".into(), cx)).into_any_element()
        });
        groups.push(Group::new("", vec![line]));
    }
    if let Some(file) = read(cx, |k| k.file.clone()).flatten() {
        groups.extend(reviewing(rules, file, cx));
        return groups;
    }
    let [r1, r2, r3, r4] = std::array::from_fn(|_| rules.clone());
    groups.push(Group::new(
        "Import",
        vec![
            settings_row::item(
                "Import from a file",
                "Add environments exported from Tephra or from Academic Notes in Obsidian. You can review them before anything changes.",
                vec![],
                settings_row::action("Choose file…", IconName::FolderOpen, move |window, cx| choose(r1.clone(), window, cx)),
            ),
            settings_row::item(
                "Import from the clipboard",
                "Paste the text of an exported file.",
                vec![],
                settings_row::action("Paste", IconName::ClipboardPaste, move |_, cx| match cx.read_from_clipboard().and_then(|c| c.text()) {
                    Some(text) => receive(&r2, "the clipboard", &text, cx),
                    None => say("There is no text on the clipboard. Copy the text of an exported file first.", true, cx),
                }),
            ),
        ],
    ));
    groups.push(Group::new(
        "Export",
        vec![
            settings_row::item(
                "Export to a file",
                "Save your environments, with their names, link text and colours, and your choice of palettes. The format is the one of Academic Notes in Obsidian.",
                vec![],
                settings_row::action("Save as…", IconName::FileDown, move |window, cx| save(&r3, window, cx)),
            ),
            settings_row::item(
                "Export to the clipboard",
                "Copy the same content as text.",
                vec![],
                settings_row::action("Copy", IconName::Copy, move |_, cx| {
                    let text = mine(&r4, cx).to_file();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    say("Copied to the clipboard.", false, cx);
                }),
            ),
        ],
    ));
    groups
}

/// An environment in a file, compared with the one here.
struct Row {
    name: String,
    kind: String,
    key: String,
    built_in: bool,
    state: State,
}

/// What is in a file, and what to do with it.
fn reviewing(rules: &Rc<Rules>, file: Incoming, cx: &App) -> Vec<Group> {
    let id = rules.id();
    let compared = mine(rules, cx).compare(&file.shared).into_iter().map(|(k, s)| (k.to_string(), s)).collect::<Vec<_>>();
    let differ = compared.iter().filter(|(_, s)| *s == State::Differs).count();
    let name = |key: &str| {
        let theirs = file.shared.changes.get(key).and_then(|c| c.name.clone()).or_else(|| file.shared.customs.get(key).map(|c| c.name.clone()));
        let ours = || rules.callouts().iter().find(|c| about(c).key == key).map(|c| about(c).name.clone());
        theirs.or_else(ours).unwrap_or_else(|| key.to_string())
    };
    let built_in = |key: &str| stock(rules, key).map(|c| kind_of(c).to_string());
    let rows: Vec<Row> = compared.iter().map(|(k, s)| Row { name: name(k), kind: built_in(k).unwrap_or_else(|| k.clone()), key: k.clone(), built_in: built_in(k).is_some(), state: *s }).collect();
    let (replace, nothing) = (file.replace, rows.is_empty());
    let list = Item::custom([], move |place, _, cx| {
        let row = |Row { name, kind, key, built_in, state }: &Row| {
            let what = match state {
                State::New if *built_in => "Will be changed",
                State::New => "Will be added",
                State::Same => "No change",
                State::Differs if replace => "Will be replaced",
                State::Differs => "Will be kept",
            };
            let key = key.clone();
            h_flex()
                .relative()
                .w_full()
                .h(r(30.))
                .gap(r(12.))
                .text_size(r(14.))
                .child(div().flex_1().min_w_0().truncate().when(*state != State::Same, |d| d.font_weight(FontWeight::MEDIUM)).child(name.clone()))
                .when(place.room >= 420. && !kind.is_empty(), |d| d.child(muted(format!("[!{kind}]"), cx).flex_none().w(r(150.)).truncate().font_family(cx.theme().mono_font_family.clone())))
                .child(h_flex().flex_none().w(r(120.)).justify_end().child(muted(what, cx)))
                .children(crate::script::probe(move || format!("env:incoming:{key}"), cx))
        };
        v_flex().w_full().py(r(4.)).when(nothing, |d| d.child(muted("This file contains palettes and options, but no environments.", cx))).children(rows.iter().map(row)).into_any_element()
    });
    let mut choices = Vec::new();
    if differ > 0 {
        choices.push(settings_row::item(
            "Environments you already have",
            "Choose which version is used when the file has a different one.",
            vec![],
            settings_row::segmented(
                &[("keep", "Keep current"), ("replace", "Use the file's")],
                |cx: &App| if read(cx, |k| k.file.as_ref().is_some_and(|f| f.replace)) == Some(true) { "replace".into() } else { "keep".into() },
                |v: &'static str, cx: &mut App| {
                    if let Some(f) = &mut kept(cx).file {
                        f.replace = v == "replace";
                    }
                    cx.refresh_windows();
                },
            ),
        ));
    }
    choices.push(settings_row::item(
        "Import palettes and options",
        "The palettes, short names in links and link text from the file replace the current ones. When off, only environments are imported.",
        vec![],
        settings_row::switch(
            |cx: &App| read(cx, |k| k.file.as_ref().is_some_and(|f| f.activate)) == Some(true),
            |on: bool, cx: &mut App| {
                if let Some(f) = &mut kept(cx).file {
                    f.activate = on;
                }
                cx.refresh_windows();
            },
        ),
    ));
    let changes = file.activate || compared.iter().any(|(_, s)| *s == State::New || (*s == State::Differs && file.replace));
    let (title, rules) = (SharedString::from(format!("Environments in {}", file.from)), rules.clone());
    let buttons = Item::custom([], move |_, _, cx| {
        let (file, rules) = (file.clone(), rules.clone());
        let import = button("env-import", "Import", cx).primary().disabled(!changes).when(!changes, |b| b.tooltip("Nothing would change with these options.")).on_click(move |_, window, cx| {
            let mut merged = mine(&rules, cx);
            match with_known(&rules, cx, |known| merged.merge(&file.shared, file.replace, file.activate, known)) {
                Ok(()) => {
                    let values = merged.to_settings();
                    kept(cx).file = None;
                    apply(id, Some(format!("Imported environments from {}.", file.from).into()), values.iter().map(|(k, v)| (k.as_str(), v.clone())).collect(), cx);
                    open_plugin_page(id, "", window, cx);
                }
                Err(e) => say(e, true, cx),
            }
        });
        let cancel = button("env-cancel", "Cancel", cx).on_click(|_, _, cx| {
            let k = kept(cx);
            (k.file, k.message) = Default::default();
            cx.refresh_windows();
        });
        h_flex().pt(r(16.)).gap(r(8.)).child(probed("env:import", import, cx)).child(probed("env:cancel", cancel, cx)).into_any_element()
    });
    choices.push(buttons);
    vec![Group::new(title, vec![list]), Group::new("Options", choices)]
}

#[cfg(test)]
mod tests {
    use super::{count, suggested};

    #[test]
    fn a_name_suggests_a_type() {
        assert_eq!((suggested("Open problem"), suggested("  Fact!  "), suggested("命题")), ("open-problem".into(), "fact".into(), String::new()));
        let long = suggested(&"abc ".repeat(30));
        assert!(long.len() <= 40 && !long.ends_with('-') && tephra_plugin_api::environments::valid_key(&long));
        assert_eq!((count(1, "note"), count(0, "note")), ("1 note".into(), "0 notes".into()));
    }
}
