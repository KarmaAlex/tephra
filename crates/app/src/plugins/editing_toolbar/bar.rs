//! Draws a row of formatting controls: the toolbar and the popup beside selected text. A row
//! never wraps. What doesn't fit goes into its last menu.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::layout::Item;
use super::ops::{self, ColorKind, LineStyle};
use super::{color_key, color_menu, current_color, describe, pick_color, run_op, swatches, Op, Ops, INSERT, MORE, STYLE};
use crate::editor::Editor;
use crate::plugins::{ActionCtx, PluginHost, WorkspaceHandle};
use crate::ui::r;

// Widths at 100% scale. They are fixed so that what fits can be worked out before drawing.
const BUTTON: f32 = 30.0;
const ARROW: f32 = 18.0;
const DIVIDER: f32 = 9.0;
const MENU: f32 = 44.0;
const INSERT_W: f32 = 96.0;
const GAP: f32 = 2.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Toolbar,
    Popup,
}

impl Kind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Toolbar => "tb",
            Self::Popup => "popup",
        }
    }
}

/// What the selection is, for the buttons that show it.
#[derive(Default)]
pub struct At {
    style: Option<LineStyle>,
    /// Commands that would undo what the selection already has.
    on: Vec<&'static str>,
}

impl At {
    pub fn of(e: &Editor, ops: &Ops) -> Self {
        let sel = e.doc.selection().range();
        let lines = e.doc.line_start(e.doc.line_of(sel.start))..e.doc.line_end(e.doc.line_of(sel.end));
        let first = e.doc.slice(lines.start..e.doc.line_end(e.doc.line_of(sel.start)));
        let style = Some(LineStyle::of(first.trim_end_matches(['\n', '\r'])));
        let mut on = Vec::new();
        // looking for markers around a very long selection isn't worth it on every frame
        if !sel.is_empty() && lines.len() < 4000 {
            let text = e.doc.slice(lines.clone());
            let sel = sel.start - lines.start..sel.end - lines.start;
            on = ops.iter().filter(|(_, (_, op))| matches!(op, Op::Wrap(o, c) if ops::is_wrapped(&text, sel.clone(), o, c))).map(|(id, _)| *id).collect();
        }
        Self { style, on }
    }
}

pub struct Bar<'a> {
    pub kind: Kind,
    pub items: &'a [Item],
    pub ops: &'a Rc<Ops>,
    /// The width there is, in pixels at 100% scale.
    pub room: f32,
    pub at: At,
}

fn color_of(it: &Item) -> Option<ColorKind> {
    match it.command_id() {
        "change-font-color" => Some(ColorKind::Font),
        "change-background-color" => Some(ColorKind::Background),
        _ => None,
    }
}

/// The style button's width: the toolbar's names the current style and keeps its size as the
/// caret moves; the popup's is short.
fn style_width(kind: Kind) -> f32 {
    if kind == Kind::Popup { 60.0 } else { 122.0 }
}

fn width(it: &Item, kind: Kind) -> f32 {
    match () {
        _ if it.is_divider() => DIVIDER,
        _ if it.id == STYLE => style_width(kind),
        _ if it.id == INSERT => INSERT_W,
        _ if it.is_submenu() => MENU,
        _ if color_of(it).is_some() => BUTTON + ARROW,
        _ => BUTTON,
    }
}

/// How many of `widths` fit in `room`, and the width that takes. Unless they all fit (with the
/// last menu, when there is one anyway), the last menu's place is kept free.
fn fit(widths: &[f32], room: f32, has_menu: bool) -> (usize, f32) {
    let total = |n: usize, menu: bool| {
        let parts = n + menu as usize;
        widths[..n].iter().sum::<f32>() + if menu { MENU } else { 0. } + GAP * parts.saturating_sub(1) as f32
    };
    if total(widths.len(), has_menu) <= room {
        return (widths.len(), total(widths.len(), has_menu));
    }
    let n = (0..widths.len()).rev().find(|n| total(*n, true) <= room).unwrap_or(0);
    (n, total(n, true))
}

/// The buttons of a row and what its last menu holds.
fn arrange(items: &[Item], room: f32, kind: Kind) -> (&[Item], Vec<Item>, f32) {
    let (body, more) = match items.split_last() {
        Some((last, body)) if last.id == MORE => (body, last.children.clone().unwrap_or_default()),
        _ => (items, Vec::new()),
    };
    let widths: Vec<f32> = body.iter().map(|it| width(it, kind)).collect();
    let (n, mut w) = fit(&widths, room, !more.is_empty());
    let (mut row, rest) = body.split_at(n);
    while let Some((last, before)) = row.split_last().filter(|(l, _)| !rest.is_empty() && l.is_divider()) {
        w -= width(last, kind) + GAP;
        row = before;
    }
    let mut menu: Vec<Item> = rest.iter().skip_while(|it| it.is_divider()).cloned().collect();
    if !menu.is_empty() && !more.is_empty() {
        menu.push(Item::divider(""));
    }
    menu.extend(more);
    (row, menu, w)
}

/// Runs a command of the bars on the active editor.
fn runner(ops: &Rc<Ops>, id: &str) -> Rc<dyn Fn(&mut Window, &mut App)> {
    let op = ops.get(id.trim_start_matches("editing-toolbar:")).map(|(_, o)| o.clone());
    Rc::new(move |window, cx| {
        let Some(op) = op.clone() else { return };
        let editor = WorkspaceHandle::current(cx).and_then(|w| w.active_editor(cx));
        run_op(&op, &mut ActionCtx { window, cx, editor });
    })
}

/// The command's shortcut, as the user has set it.
fn shortcut(it: &Item, cx: &App) -> Option<String> {
    cx.try_global::<PluginHost>()?.shortcut(&it.id)
}

/// A command's name inside the Insert menu, where "Insert" goes without saying.
fn insert_label(id: &str, name: String) -> String {
    match id {
        "editor:attach-file" => "Image or file".into(),
        "editor:insert-wikilink" => "Link to a note".into(),
        "hrline" => "Divider".into(),
        _ => match name.strip_prefix("Insert ") {
            Some(rest) => rest[..1].to_uppercase() + &rest[1..],
            None => name,
        },
    }
}

/// A command's name inside the style menu, which lists what a line can be.
fn style_label(id: &str, name: String) -> String {
    [LineStyle::Checklist, LineStyle::Quote].into_iter().find(|s| s.command() == id).map_or(name, LineStyle::label)
}

/// Fills a menu with `items`, which may hold menus themselves (buttons that didn't fit).
fn fill(mut menu: PopupMenu, items: &[Item], ops: &Rc<Ops>, parent: &str, style: Option<LineStyle>, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    menu = menu.min_w(crate::ui::p(cx, 212.));
    for it in items {
        if it.is_divider() {
            menu = menu.separator();
            if !it.name.trim().is_empty() {
                menu = menu.label(super::clean_name(&it.name));
            }
            continue;
        }
        let (name, icon) = describe(it, ops);
        if let Some(kids) = &it.children {
            let (kids, ops, id) = (kids.clone(), ops.clone(), it.id.clone());
            menu = menu.submenu_with_icon(Some(Icon::new(icon)), name, window, cx, move |menu, window, cx| fill(menu, &kids, &ops, &id, style, window, cx));
            continue;
        }
        if let Some(k) = color_of(it) {
            let run = runner(ops, &it.id);
            menu = menu.submenu_with_icon(Some(Icon::new(icon)), name, window, cx, move |menu, _, cx| fill_colors(menu, k, run.clone(), cx));
            continue;
        }
        let label: SharedString = match parent {
            INSERT => insert_label(it.command_id(), name),
            STYLE => style_label(it.command_id(), name),
            _ => name,
        }
        .into();
        let current = parent == STYLE && style.is_some_and(|s| s.command() == it.command_id());
        let (run, keys, shown) = (runner(ops, &it.id), shortcut(it, cx), label.clone());
        let item = PopupMenuItem::element(move |_, cx| {
            let theme = cx.theme();
            h_flex()
                .w_full()
                .justify_between()
                .gap(r(24.))
                .child(shown.clone())
                .children(keys.clone().map(|k| div().text_size(r(12.)).text_color(theme.muted_foreground).child(k)))
        });
        menu = menu.item(item.icon(icon).checked(current).accessibility_label(label).on_click(move |_, window, cx| run(window, cx)));
    }
    menu
}

/// A colour button that didn't fit: apply its colour, change it, or remove the colour.
fn fill_colors(mut menu: PopupMenu, k: ColorKind, apply: Rc<dyn Fn(&mut Window, &mut App)>, cx: &App) -> PopupMenu {
    let row = |c: String, label: SharedString| {
        PopupMenuItem::element(move |_, cx| h_flex().gap(r(8.)).child(dot(&c, cx)).child(label.clone()))
    };
    menu = menu.item(row(current_color(cx, k), "Apply this colour".into()).on_click(move |_, window, cx| apply(window, cx))).separator();
    for c in swatches(k, cx) {
        let pick = c.clone();
        menu = menu.item(row(c.clone(), c.into()).on_click(move |_, window, cx| pick_color(k, pick.clone(), window, cx)));
    }
    menu.separator().item(PopupMenuItem::new("Remove colour").icon(IconName::Eraser).on_click(move |_, window, cx| remove_color(k, window, cx)))
}

fn remove_color(k: ColorKind, window: &mut Window, cx: &mut App) {
    let editor = WorkspaceHandle::current(cx).and_then(|w| w.active_editor(cx));
    run_op(&Op::RemoveColor(k), &mut ActionCtx { window, cx, editor });
}

fn dot(c: &str, cx: &App) -> Div {
    let theme = cx.theme();
    div().size(r(14.)).rounded_full().border_1().border_color(theme.border).bg(crate::css::parse_color(c).unwrap_or(theme.foreground))
}

/// The + beside the caret on an empty line. In an empty note it says what it is for.
pub fn insert_button(menu: &Item, ops: &Rc<Ops>, empty_note: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (kids, ops) = (menu.children.clone().unwrap_or_default(), ops.clone());
    let button = Button::new("insert-button").ghost().icon(Icon::new(IconName::Plus).small()).w(r(24.)).h(r(24.)).border_1().border_color(theme.input).tooltip("Insert");
    let kids: Vec<Item> = kids.into_iter().filter(|k| super::available(&ops, k.command_id(), cx)).collect();
    h_flex()
        .gap(r(8.))
        .child(
            div()
                .relative()
                .occlude()
                .child(button.dropdown_menu(move |menu, window, cx| fill(menu, &kids, &ops, INSERT, None, window, cx)))
                .children(crate::script::probe(|| "insert".into(), cx)),
        )
        .when(empty_note, |d| d.child(div().whitespace_nowrap().text_color(theme.muted_foreground).child("Write, or press + to insert")))
        .into_any_element()
}

/// A button that opens a menu: an icon, a name or both, and an arrow.
fn opener(b: Button, width: f32, icon: Option<IconName>, label: Option<String>) -> Button {
    b.ghost().flex_none().w(r(width)).h(r(30.)).px_0().child(
        h_flex()
            .gap(r(5.))
            .text_size(r(13.5))
            .font_weight(FontWeight::NORMAL)
            .children(icon.map(Icon::new))
            .children(label)
            .child(Icon::new(IconName::ChevronDown).xsmall()),
    )
}

/// What an entry of a bar looks like, for arranging it in Settings: the same symbols and sizes,
/// but nothing that reacts to a click.
pub fn face(it: &Item, popup: bool, ops: &Ops, cx: &App) -> Div {
    let theme = cx.theme();
    if it.is_divider() {
        return div().h(r(30.)).px(r(6.)).flex().items_center().child(div().w(px(1.)).h(r(18.)).bg(theme.foreground.opacity(0.35)));
    }
    let (name, icon) = describe(it, ops);
    let arrow = || Icon::new(IconName::ChevronDown).xsmall();
    let row = h_flex().h(r(30.)).justify_center().gap(r(5.)).text_size(r(13.5));
    match it.id.as_str() {
        STYLE => row.px(r(8.)).child(if popup { "Text".into() } else { LineStyle::Paragraph.label() }).child(arrow()),
        INSERT => row.px(r(8.)).child(Icon::new(IconName::Plus)).child(name).child(arrow()),
        _ if it.is_submenu() => row.w(r(MENU)).child(Icon::new(icon)).child(arrow()),
        _ => match color_of(it) {
            None => row.w(r(BUTTON)).child(Icon::new(icon)),
            Some(k) => {
                let color = crate::css::parse_color(&current_color(cx, k)).unwrap_or(theme.foreground);
                let bar = div().absolute().bottom(r(3.)).left(r(7.)).w(r(16.)).h(r(3.)).rounded(px(1.5)).bg(color);
                row.relative().w(r(BUTTON + ARROW)).pl(r(7.)).gap(r(9.)).justify_start().child(Icon::new(icon)).child(arrow()).child(bar)
            }
        },
    }
}

impl Bar<'_> {
    /// The row, and its width in pixels at 100% scale.
    pub fn draw(&self, window: &mut Window, cx: &mut App) -> (f32, Div) {
        let (row, rest, width) = arrange(self.items, self.room, self.kind);
        let mut out: Vec<AnyElement> = row.iter().enumerate().map(|(i, it)| self.item(i, it, window, cx)).collect();
        if !rest.is_empty() {
            let b = opener(Button::new((self.kind.prefix(), usize::MAX)).tooltip("More"), MENU, Some(IconName::Ellipsis), None);
            out.push(self.menu("more", b, rest, MORE, cx));
        }
        (width, h_flex().overflow_hidden().gap(r(GAP)).children(out))
    }

    /// `button` as the opener of a menu holding `items`.
    fn menu(&self, key: &str, button: Button, items: Vec<Item>, id: &str, cx: &App) -> AnyElement {
        let (ops, id, style) = (self.ops.clone(), id.to_string(), self.at.style);
        let probe = format!("{}-menu:{key}", self.kind.prefix());
        div()
            .relative()
            .child(button.dropdown_menu(move |menu, window, cx| fill(menu, &items, &ops, &id, style, window, cx)))
            .children(crate::script::probe(move || probe, cx))
            .into_any_element()
    }

    fn item(&self, i: usize, it: &Item, window: &mut Window, cx: &mut App) -> AnyElement {
        let theme = cx.theme().clone();
        let prefix = self.kind.prefix();
        if it.is_divider() {
            return div().flex_none().w(px(1.)).h(r(18.)).mx(r((DIVIDER - 1.) / 2.)).bg(theme.foreground.opacity(0.17)).into_any_element();
        }
        let (name, icon) = describe(it, self.ops);
        if let Some(kids) = &it.children {
            let b = Button::new((prefix, i)).tooltip(name.clone());
            let b = match it.id.as_str() {
                STYLE => {
                    let label = if self.kind == Kind::Popup { "Text".into() } else { self.at.style.unwrap_or(LineStyle::Paragraph).label() };
                    opener(b, style_width(self.kind), None, Some(label))
                }
                INSERT => opener(b, INSERT_W, Some(IconName::Plus), Some(name)),
                _ => opener(b, MENU, Some(icon), None),
            };
            return self.menu(it.id.trim_start_matches("SubmenuCommands-"), b, kids.clone(), &it.id, cx);
        }
        let tip = match shortcut(it, cx) {
            Some(k) => format!("{name} ({k})"),
            None => name,
        };
        let id = it.command_id();
        let b = crate::ui::icon_button((prefix, i), icon).w(r(BUTTON)).h(r(30.)).tooltip(tip);
        let b = crate::ui::toggled(b, self.at.on.contains(&id), cx);
        let run = runner(self.ops, &it.id);
        let b = b.on_click(move |_, window, cx| run(window, cx));
        let probe = format!("{prefix}:{id}");
        let b = div().relative().flex_none().child(b).children(crate::script::probe(move || probe, cx));
        match color_of(it) {
            None => b.into_any_element(),
            Some(k) => {
                // the button applies its colour, shown as a bar under the icon; the arrow picks another
                let color = crate::css::parse_color(&current_color(cx, k)).unwrap_or(theme.foreground);
                h_flex()
                    .flex_none()
                    .child(b.child(div().absolute().bottom(r(3.)).left(r(7.)).w(r(16.)).h(r(3.)).rounded(px(1.5)).bg(color)))
                    .child(self.color_arrow(k, window, cx))
                    .into_any_element()
            }
        }
    }

    /// The arrow beside a colour button, and the menu it opens.
    fn color_arrow(&self, k: ColorKind, window: &mut Window, cx: &mut App) -> AnyElement {
        let prefix = self.kind.prefix();
        let menu = color_menu(k, self.kind == Kind::Popup, window, cx);
        let title = match k {
            ColorKind::Font => "Text colour",
            ColorKind::Background => "Background colour",
        };
        let trigger = Button::new((prefix, 1000 + k as usize)).ghost().icon(Icon::new(IconName::ChevronDown).xsmall()).w(r(ARROW)).h(r(30.)).tooltip(format!("Choose the {}", title.to_lowercase()));
        let (open, picker) = (menu.open.clone(), menu.picker.clone());
        let popover = Popover::new(SharedString::from(format!("{prefix}-colours-{}", color_key(k))))
            .trigger(trigger)
            .open(menu.open.get())
            .on_open_change(move |now, window, _| {
                open.set(*now);
                window.refresh();
            })
            .p(r(6.))
            .content(move |_, _, cx| color_card(k, title, prefix, &menu.open, &picker, cx));
        div().relative().flex_none().child(popover).children(crate::script::probe(move || format!("{prefix}-picker:{}", color_key(k)), cx)).into_any_element()
    }
}

/// The colours a button can take, a picker for any other, and removing the colour.
fn color_card(k: ColorKind, title: &'static str, prefix: &'static str, open: &Rc<std::cell::Cell<bool>>, picker: &Entity<gpui_kit::component::color_picker::ColorPickerState>, cx: &App) -> Div {
    let theme = cx.theme();
    let current = crate::css::parse_color(&current_color(cx, k)).map(super::hex);
    let dots = swatches(k, cx).into_iter().enumerate().map(|(i, c)| {
        let chosen = current.as_ref() == Some(&c);
        let (open, pick) = (open.clone(), c.clone());
        let button = Button::new(("swatch", i))
            .ghost()
            .w(r(28.))
            .h(r(28.))
            .p_0()
            .rounded(crate::ui::p(cx, 14.))
            .when(chosen, |b| b.border_2().border_color(theme.foreground))
            .tooltip(c.clone())
            .child(dot(&c, cx).size(r(22.)))
            .on_click(move |_, window, cx| {
                open.set(false);
                pick_color(k, pick.clone(), window, cx);
            });
        div().relative().child(button).children(crate::script::probe(move || format!("{prefix}-swatch:{}:{i}", color_key(k)), cx))
    });
    let row = |id: &'static str| h_flex().id(id).h(r(30.)).px(r(8.)).gap(r(8.)).rounded(r(6.)).cursor_pointer().hover(|s| s.bg(cx.theme().accent));
    let (open, state) = (open.clone(), picker.clone());
    v_flex()
        .w(r(204.))
        .gap(r(2.))
        .text_size(r(13.5))
        .child(div().px(r(4.)).font_weight(FontWeight::SEMIBOLD).text_size(r(13.)).child(title))
        .child(h_flex().py(r(4.)).justify_between().children(dots))
        .child(div().h(px(1.)).my(r(4.)).bg(theme.foreground.opacity(0.17)))
        .child(
            row("custom-colour")
                .on_click(move |_, _, cx| state.update(cx, |s, cx| s.set_open(true, cx)))
                .child(ColorPicker::new(picker).icon(IconName::Palette).xsmall().accessibility_label("Custom colour"))
                .child("Custom colour"),
        )
        .child(
            row("remove-colour")
                .on_click(move |_, window, cx| {
                    open.set(false);
                    remove_color(k, window, cx);
                })
                .child(div().w(r(20.)).flex().justify_center().child(Icon::new(IconName::Eraser).small()))
                .child("Remove colour"),
        )
}

#[cfg(test)]
mod tests {
    use super::{arrange, Item, Kind};
    use crate::plugins::editing_toolbar::{default_popup, default_toolbar};

    fn ids(items: &[Item]) -> Vec<String> {
        items.iter().map(|i| if i.is_divider() { "|".into() } else { i.command_id().trim_start_matches("SubmenuCommands-").to_string() }).collect()
    }

    #[test]
    fn everything_shows_when_there_is_room() {
        let bar = default_toolbar();
        let (row, menu, w) = arrange(&bar, 2000., Kind::Toolbar);
        assert_eq!(row.len(), bar.len() - 1, "all but the last menu, which is drawn on its own");
        assert_eq!(ids(&menu), ids(bar.last().unwrap().children.as_ref().unwrap()));
        assert_eq!(arrange(&bar, w, Kind::Toolbar).0.len(), row.len(), "exactly enough room is enough");
        assert!(arrange(&bar, w - 1., Kind::Toolbar).0.len() < row.len());
    }

    #[test]
    fn what_does_not_fit_goes_into_the_last_menu() {
        for bar in [default_toolbar(), default_popup()] {
            for room in (60..900).step_by(7) {
                let (row, menu, w) = arrange(&bar, room as f32, Kind::Toolbar);
                assert!(w <= room as f32, "{w} in {room}");
                assert!(!row.last().is_some_and(|i| i.is_divider()) || menu.len() <= 6, "no divider before the menu");
                let all: Vec<String> = ids(row).into_iter().chain(ids(&menu)).filter(|i| i != "|").collect();
                for id in ids(&bar).iter().filter(|i| *i != "|" && *i != "more") {
                    assert!(all.contains(id), "{id} is lost at {room}");
                }
            }
        }
    }

    #[test]
    fn a_layout_without_a_last_menu_gets_one_only_when_needed() {
        let bar: Vec<Item> = ["a", "b", "c"].iter().map(|i| Item::command(i, "")).collect();
        assert!(arrange(&bar, 94., Kind::Toolbar).1.is_empty());
        let (row, menu, _) = arrange(&bar, 93., Kind::Toolbar);
        assert_eq!((ids(row), ids(&menu)), (vec!["a".to_string()], vec!["b".to_string(), "c".into()]));
    }
}
