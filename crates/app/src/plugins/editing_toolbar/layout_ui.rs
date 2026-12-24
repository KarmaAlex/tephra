//! Settings → Toolbar → Buttons: the popup or the toolbar as it looks, rearranged by dragging, and
//! below it every command it can hold. Changes apply to the bar at once and are saved in
//! `.tephra/plugins/editing-toolbar.json`; the Editing Toolbar's own settings in `.obsidian/` are
//! only read (they are what "Reset to default" goes back to).
//!
//! Dropping something on a button puts it just before that button; the rest of the strip adds it at
//! the end, and the commands below take it out. Choosing a button shows the same moves as buttons,
//! for the keyboard and for touch, and a menu's contents. Menus can't go inside menus.

use std::any::Any;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::layout::{self, Item, Path, Slot};
use super::{clean_name, describe, icon_for, ops_map, Ops, ID};
use crate::plugins::PluginHost;
use crate::ui::r;

/// What is being dragged.
#[derive(Clone)]
enum Dragged {
    /// A toolbar entry (`true`: a menu).
    Item(Path, SharedString, bool),
    /// A command from the list below (id, name).
    Command(String, SharedString),
}

/// What follows the mouse while dragging (drawn from where the button was grabbed, so it sits by
/// the pointer).
struct Chip(SharedString, Point<Pixels>);

impl Render for Chip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let chip = div().px_2().py_1().rounded(px(4.)).bg(t.popover).border_1().border_color(t.border).shadow_md().text_sm().child(self.0.clone());
        div().pl(self.1.x + px(14.)).pt(self.1.y + px(6.)).child(chip)
    }
}

fn chip(d: &Dragged, offset: Point<Pixels>, cx: &mut App) -> Entity<Chip> {
    let t = match d {
        Dragged::Item(_, t, _) | Dragged::Command(_, t) => t.clone(),
    };
    cx.new(|_| Chip(t, offset))
}

/// The bar being arranged: the popup, or the toolbar.
struct Arranging {
    popup: bool,
    chosen: Option<Path>,
}
impl Global for Arranging {}

/// The bar being arranged (at first the one in use), and the entry chosen in it.
fn arranging(cx: &App) -> (bool, Option<Path>) {
    let first = || cx.try_global::<PluginHost>().is_some_and(|h| h.setting(ID, "showPopup").as_bool().unwrap_or(true) || !h.setting(ID, "showToolbar").as_bool().unwrap_or(false));
    cx.try_global::<Arranging>().map_or_else(|| (first(), None), |a| (a.popup, a.chosen))
}

fn choose(chosen: Option<Path>, cx: &mut App) {
    let popup = arranging(cx).0;
    cx.set_global(Arranging { popup, chosen });
    cx.refresh_windows();
}

/// The setting that holds the layout being arranged.
fn setting(cx: &App) -> &'static str {
    if arranging(cx).0 { "popupCommands" } else { "menuCommands" }
}

fn current(cx: &App) -> Vec<Item> {
    cx.try_global::<PluginHost>().map(|h| layout::parse(&h.setting(ID, setting(cx)))).unwrap_or_default()
}

/// Applies `f` to the layout and saves it when it changed something (the bar updates).
fn edit(cx: &mut App, f: impl FnOnce(&mut Vec<Item>) -> bool) -> bool {
    let mut items = current(cx);
    let changed = f(&mut items);
    if changed {
        PluginHost::set_setting(cx, ID, setting(cx), layout::to_json(&items));
    }
    changed
}

fn dropped(d: &Dragged, at: Slot, cx: &mut App) {
    match d {
        Dragged::Item(from, _, _) => edit(cx, |l| layout::move_item(l, *from, at)),
        Dragged::Command(id, name) => edit(cx, |l| layout::insert(l, at, Item::command(id, name))),
    };
    // positions shifted; a menu stays open while it is being filled
    let open = arranging(cx).1.filter(|p| at.parent == Some(p.top)).map(|p| Path::top(p.top));
    choose(open.filter(|_| !matches!(d, Dragged::Item(from, ..) if from.child.is_none())), cx);
}

/// Menus only go to the top level.
fn accepts(d: &dyn Any, at: Slot) -> bool {
    at.parent.is_none() || !matches!(d.downcast_ref::<Dragged>(), Some(Dragged::Item(_, _, true)))
}

fn key(p: Path) -> String {
    match p.child {
        None => format!("{}", p.top),
        Some(j) => format!("{}.{j}", p.top),
    }
}

fn rename_dialog(p: Path, name: String, window: &mut Window, cx: &mut App) {
    let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
    let focus = input.read(cx).focus_handle(cx);
    window.open_dialog(cx, move |dialog, _, _| {
        let input = input.clone();
        dialog
            .title("Rename")
            .child(Input::new(&input))
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().child(Button::new("cancel").label("Cancel").outline()))
                    .child(DialogAction::new().child(Button::new("ok").label("Rename").primary())),
            )
            .on_ok(move |_, _, cx| {
                let v = input.read(cx).value().trim().to_string();
                edit(cx, |l| match layout::get_mut(l, p) {
                    Some(it) if it.name != v => {
                        it.name = v;
                        true
                    }
                    _ => false,
                });
                true
            })
    });
    window.focus(&focus, cx);
}

/// The row's text.
fn label(it: &Item, ops: &Ops) -> String {
    if it.is_divider() {
        return if it.name.trim().is_empty() { "Divider".into() } else { format!("Divider: {}", clean_name(&it.name)) };
    }
    let (name, _) = describe(it, ops);
    if it.is_submenu() {
        format!("{name} (menu)")
    } else if name.is_empty() {
        it.command_id().to_string()
    } else {
        name
    }
}

/// A drop target with an accent line at its left while something is dragged over it.
fn target<E: InteractiveElement + Styled + 'static>(el: E, at: Slot) -> E {
    el.drag_over::<Dragged>(|s, _, _, cx| s.border_color(cx.theme().primary))
        .can_drop(move |d, _, _| accepts(d, at))
        .on_drop(move |d: &Dragged, _, cx| dropped(d, at, cx))
}

/// An entry of the bar as it looks there, or, inside a menu, with its name.
fn entry(p: Path, it: &Item, popup: bool, chosen: Option<Path>, ops: &Ops, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let text = label(it, ops);
    let available = it.is_divider() || it.is_submenu() || super::available(ops, it.command_id(), cx);
    let on = chosen == Some(p);
    let k = key(p);
    let face = if p.child.is_none() && available {
        super::bar::face(it, popup, ops, cx)
    } else {
        let icon = if it.is_divider() { IconName::Minus } else { describe(it, ops).1 };
        h_flex().h(r(30.)).px(r(8.)).gap(r(6.)).text_size(r(13.5)).child(Icon::new(icon).small()).child(text.clone())
    };
    let tip: SharedString = if available { text.clone().into() } else { format!("{text} isn't available, so it isn't shown").into() };
    let el = div()
        .id(SharedString::from(format!("tb-item-{k}")))
        .relative()
        .flex_none()
        .border_l_2()
        .border_color(theme.transparent)
        .cursor_grab()
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        .child(
            div()
                .rounded(crate::ui::p(cx, 6.))
                .border_1()
                .border_color(if on { theme.primary } else { theme.transparent })
                .when(on, |d| d.bg(theme.primary.opacity(0.22)))
                .when(!available, |d| d.text_color(theme.muted_foreground).line_through())
                .hover(|s| s.bg(cx.theme().accent))
                .child(face),
        )
        .children(crate::script::probe(|| format!("tb-item:{k}"), cx))
        .on_click(move |_, _, cx| choose(Some(p).filter(|_| !on), cx))
        .on_drag(Dragged::Item(p, text.into(), it.is_submenu()), |d, offset, _, cx| chip(d, offset, cx));
    target(el, Slot::before(p)).into_any_element()
}

/// The entries of the bar (`parent` None) or of a menu in a frame that wraps, so all are in reach.
fn strip(parent: Option<usize>, entries: Vec<AnyElement>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let k = parent.map_or("top".into(), |p| p.to_string());
    let at = Slot { parent, index: entries.len() };
    let empty = entries.is_empty();
    // what is left of the last line adds at the end
    let end = div().id(SharedString::from(format!("tb-end-{k}"))).relative().flex_1().min_w(r(10.)).h(r(32.)).border_l_2().border_color(theme.transparent);
    let end = target(end.when(empty, |d| d.px(r(6.)).pt(r(6.)).text_size(r(13.)).text_color(theme.muted_foreground).child("Drop buttons here")), at);
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_y(r(4.))
        .p(r(10.))
        .rounded(crate::ui::p(cx, 10.))
        .border_1()
        .border_color(theme.border)
        .children(entries)
        .child(end.children(crate::script::probe(move || format!("tb-end:{k}"), cx)))
        .into_any_element()
}

/// What can be done with the chosen entry without dragging it.
fn chosen_row(p: Path, items: &[Item], ops: &Ops, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    let it = layout::get(items, p)?;
    let count = p.child.map_or(items.len(), |_| items[p.top].children.as_ref().map_or(0, Vec::len));
    let ix = p.child.unwrap_or(p.top);
    let at = move |ix: usize| Path { top: if p.child.is_some() { p.top } else { ix }, child: p.child.map(|_| ix) };
    let slot = move |index: usize| Slot { parent: p.child.map(|_| p.top), index };
    let step = |id: &'static str, icon: IconName, tip: &'static str, enabled: bool, to: usize, then: usize| {
        let b = crate::ui::icon_button(id, icon).w(r(30.)).h(r(30.)).tooltip(tip).disabled(!enabled).on_click(move |_, _, cx| {
            if edit(cx, |l| layout::move_item(l, p, slot(to))) {
                choose(Some(at(then)), cx);
            }
        });
        div().relative().child(b).children(crate::script::probe(move || id.into(), cx))
    };
    let named = it.is_submenu() || (it.is_divider() && p.child.is_some());
    let name = it.name.clone();
    Some(
        h_flex()
            .w_full()
            .gap(r(4.))
            .child(div().flex_1().min_w_0().truncate().text_size(r(14.)).font_weight(FontWeight::MEDIUM).child(label(it, ops)))
            .child(step("tb-earlier", IconName::ArrowLeft, "Move earlier", ix > 0, ix.saturating_sub(1), ix.saturating_sub(1)))
            .child(step("tb-later", IconName::ArrowRight, "Move later", ix + 1 < count, ix + 2, ix + 1))
            .when(named, |d| d.child(crate::ui::icon_button("tb-rename", IconName::Pencil).w(r(30.)).h(r(30.)).tooltip("Rename…").on_click(move |_, window, cx| rename_dialog(p, name.clone(), window, cx))))
            .child(
                div()
                    .relative()
                    .child(Button::new("tb-remove").ghost().h(r(30.)).label("Remove").text_color(theme.foreground).on_click(move |_, _, cx| {
                        edit(cx, |l| layout::remove(l, p).is_some());
                        choose(p.child.map(|_| Path::top(p.top)), cx);
                    }))
                    .children(crate::script::probe(|| "tb-remove".into(), cx)),
            )
            .into_any_element(),
    )
}

/// Where a command chosen below goes: the end of the open menu, or of the bar, before the menu
/// that ends it.
fn place_for(items: &[Item], chosen: Option<Path>) -> Slot {
    match chosen.map(|p| p.top).and_then(|i| Some((i, items.get(i)?.children.as_ref()?))) {
        Some((i, kids)) => Slot { parent: Some(i), index: kids.len() },
        None => Slot { parent: None, index: items.len() - items.last().is_some_and(|l| l.id == super::MORE) as usize },
    }
}

fn add(item: impl FnOnce(&[Item]) -> Item, cx: &mut App) {
    let chosen = arranging(cx).1;
    edit(cx, |l| {
        let it = item(l);
        let at = place_for(l, chosen.filter(|_| !it.is_submenu()));
        layout::insert(l, at, it)
    });
}

/// A command below the strip. A click adds it, or takes it out when the bar has it.
fn command_chip(id: &'static str, name: &'static str, icon: IconName, used: bool, bar: &'static str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let tip: SharedString = if used { format!("Remove from the {bar}").into() } else { format!("Add to the {bar}").into() };
    let el = h_flex()
        .id(SharedString::from(format!("tb-chip-{id}")))
        .relative()
        .h(r(30.))
        .px(r(10.))
        .gap(r(6.))
        .rounded(crate::ui::p(cx, 8.))
        .border_1()
        .text_size(r(13.))
        .cursor_pointer()
        .map(|d| if used { d.border_color(theme.border).text_color(theme.muted_foreground) } else { d.border_color(theme.transparent).bg(theme.foreground.opacity(0.08)) })
        .hover(|s| s.bg(cx.theme().accent))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        .child(Icon::new(icon).small())
        .child(name)
        .child(Icon::new(if used { IconName::Check } else { IconName::Plus }).xsmall().text_color(theme.muted_foreground))
        .children(crate::script::probe(|| format!("tb-chip:{id}"), cx));
    match id {
        NEW_MENU => el.on_click(|_, _, cx| add(|l| Item::submenu(layout::new_submenu_id(l), "New menu"), cx)).into_any_element(),
        layout::DIVIDER => el.on_click(|_, _, cx| add(|_| Item::divider(""), cx)).into_any_element(),
        _ => el
            .on_click(move |_, _, cx| {
                if used {
                    let open = arranging(cx).1;
                    edit(cx, |l| layout::remove_command(l, id));
                    // positions may have shifted
                    let still = open.filter(|p| p.child.is_none() && layout::get(&current(cx), *p).is_some_and(Item::is_submenu));
                    choose(still, cx);
                } else {
                    add(|_| Item::command(id, name), cx);
                }
            })
            .on_drag(Dragged::Command(id.to_string(), name.into()), |d, offset, _, cx| chip(d, offset, cx))
            .into_any_element(),
    }
}

/// The chip that adds a menu.
const NEW_MENU: &str = "new-menu";

/// The buttons section of the Toolbar page.
pub fn render(_: &mut Window, cx: &mut App) -> AnyElement {
    let items = current(cx);
    let ops: Rc<Ops> = Rc::new(ops_map());
    let theme = cx.theme().clone();
    let (popup, chosen) = arranging(cx);
    let chosen = chosen.filter(|p| layout::get(&items, *p).is_some());
    let bar = if popup { "popup" } else { "toolbar" };

    let choice = |label: &'static str, on: bool, key: &'static str| {
        let b = crate::ui::segment(SharedString::from(format!("arrange-{key}")), on, cx).label(label).on_click(move |_, window, cx| {
            cx.set_global(Arranging { popup: key == "popup", chosen: None });
            window.refresh();
        });
        div().relative().child(b).children(crate::script::probe(move || format!("arrange:{key}"), cx)).into_any_element()
    };
    let which = crate::ui::segments(vec![choice("Popup", popup, "popup"), choice("Toolbar", !popup, "toolbar")], cx);
    let reset = Button::new("tb-reset").ghost().h(r(28.)).label("Reset to default").text_color(theme.link).on_click(|_, _, cx| {
        let key = setting(cx);
        let d = cx.global::<PluginHost>().setting_default(ID, key);
        if d != cx.global::<PluginHost>().setting(ID, key) {
            PluginHost::set_setting(cx, ID, key, d);
        }
        choose(None, cx);
    });

    let entries = items.iter().enumerate().map(|(i, it)| entry(Path::top(i), it, popup, chosen, &ops, cx)).collect();
    let menu = chosen.and_then(|p| Some((p.top, items.get(p.top)?.children.as_ref()?)));
    let contents = menu.map(|(i, kids)| {
        let name = label(&items[i], &ops);
        let entries = kids.iter().enumerate().map(|(j, c)| entry(Path::child(i, j), c, popup, chosen, &ops, cx)).collect();
        v_flex().w_full().gap(r(6.)).child(div().text_size(r(13.)).text_color(theme.muted_foreground).child(format!("In {name}"))).child(strip(Some(i), entries, cx))
    });

    // every command, by kind; dropping a button here takes it out
    let used = layout::used_commands(&items);
    let all: Vec<(&'static str, &'static str)> = super::table().into_iter().map(|(id, name, _, _)| (id, name)).chain(super::BORROWED.iter().copied()).filter(|(id, _)| super::available(&ops, id, cx)).collect();
    let group = |title: &'static str, chips: Vec<AnyElement>| {
        v_flex()
            .w_full()
            .gap(r(6.))
            .child(div().text_size(r(12.)).text_color(theme.muted_foreground).child(title))
            .child(h_flex().w_full().flex_wrap().gap(r(6.)).children(chips))
    };
    let mut groups: Vec<Div> = super::CATEGORIES
        .iter()
        .map(|cat| group(cat, all.iter().filter(|(id, _)| super::category(id) == *cat).map(|(id, name)| command_chip(id, name, icon_for(id), used.iter().any(|u| u == id), bar, cx)).collect()))
        .collect();
    groups.push(group(
        "Menus and dividers",
        vec![command_chip(NEW_MENU, "Menu", IconName::ListPlus, false, bar, cx), command_chip(layout::DIVIDER, "Divider", IconName::SeparatorVertical, false, bar, cx)],
    ));
    let commands = v_flex()
        .id("tb-commands")
        .relative()
        .w_full()
        .gap(r(12.))
        .rounded(crate::ui::p(cx, 10.))
        .drag_over::<Dragged>(|s, d, _, cx| if matches!(d, Dragged::Item(..)) { s.bg(cx.theme().danger.opacity(0.12)) } else { s })
        .can_drop(|d, _, _| matches!(d.downcast_ref::<Dragged>(), Some(Dragged::Item(..))))
        .on_drop(|d: &Dragged, _, cx| {
            if let Dragged::Item(p, ..) = d {
                edit(cx, |l| layout::remove(l, *p).is_some());
                choose(None, cx);
            }
        })
        .children(groups);

    v_flex()
        .w_full()
        .gap(r(10.))
        .child(h_flex().w_full().justify_between().child(which).child(reset))
        .child(strip(None, entries, cx))
        .children(chosen.and_then(|p| chosen_row(p, &items, &ops, cx)))
        .children(contents)
        .child(div().text_size(r(13.)).text_color(theme.muted_foreground).child("Drag a button to move it, or drag it out to remove it. Click it for more options."))
        .child(commands)
        .into_any_element()
}
