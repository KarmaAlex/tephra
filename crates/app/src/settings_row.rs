//! Setting rows: the title and description on the left, the control in a fixed-width column on the
//! right, so that every page of the Settings window shares one layout. Where there is no room for
//! both, a wide control moves below its title.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState, NumberInput};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Width of the column the controls sit in (100% UI scale), right-aligned in every row.
pub const FIELD: f32 = 210.;
/// Height of buttons and text boxes in it.
const CONTROL: f32 = 34.;
/// Below this width a wide control goes under its title.
const STACK: f32 = 420.;

/// Where a row is drawn: the page it belongs to (part of its element ids), and the width there is,
/// in pixels at 100% scale.
#[derive(Clone)]
pub struct Place {
    pub page: SharedString,
    pub room: f32,
}

/// The row a control is drawn in: its element id, its title, which the control uses as its
/// accessible name, and its script key (see [`slug`]).
pub struct Row {
    pub id: SharedString,
    pub title: SharedString,
    pub key: SharedString,
}

type Draw<A> = Rc<dyn Fn(&A, &mut Window, &mut App) -> AnyElement>;

/// One entry of a settings page.
#[derive(Clone)]
pub struct Item {
    /// What the search box finds it by, in lower case.
    text: Rc<str>,
    draw: Draw<Place>,
    line: bool,
}

impl Item {
    /// An entry that draws itself across the page. It is found by `keywords`.
    pub fn custom(keywords: impl IntoIterator<Item = SharedString>, draw: impl Fn(&Place, &mut Window, &mut App) -> AnyElement + 'static) -> Self {
        let text = keywords.into_iter().map(|k| k.to_lowercase()).collect::<Vec<_>>().join("\n");
        Self { text: text.into(), draw: Rc::new(draw), line: false }
    }

    /// Whether every one of `words` (lower case) is in the row's text.
    pub fn matches(&self, words: &[String]) -> bool {
        words.iter().all(|w| self.text.contains(w.as_str()))
    }

    /// `last`: nothing follows, so no line is drawn below.
    pub fn draw(&self, place: &Place, last: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let body = (self.draw)(place, window, cx);
        div().w_full().when(self.line, |d| d.py(crate::ui::r(13.)).when(!last, |d| d.border_b_1().border_color(cx.theme().border))).child(body).into_any_element()
    }
}

/// What a row's right column holds.
pub struct Control {
    /// Takes the whole column.
    wide: bool,
    draw: Draw<Row>,
}

impl Control {
    pub fn new(draw: impl Fn(&Row, &mut Window, &mut App) -> AnyElement + 'static) -> Self {
        Self { wide: false, draw: Rc::new(draw) }
    }
    fn wide(draw: impl Fn(&Row, &mut Window, &mut App) -> AnyElement + 'static) -> Self {
        Self { wide: true, draw: Rc::new(draw) }
    }
    /// `lead` to the left of the control: the button that opens what the switch turns on.
    pub fn after(self, lead: impl Fn(&Row, &mut Window, &mut App) -> Option<AnyElement> + 'static) -> Self {
        let draw = self.draw;
        Self { wide: self.wide, draw: Rc::new(move |row, window, cx| h_flex().gap(crate::ui::r(8.)).children(lead(row, window, cx)).child(draw(row, window, cx)).into_any_element()) }
    }
}

/// The `key` in `settings:<key>:field` and `settings:<key>:control`, the probes scripts click and
/// measure (see [`crate::script::probe`]): the title in lower case, with runs of anything else as
/// one dash.
pub fn slug(title: &str) -> String {
    title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// A setting row: `title` and `description` on the left, `control` in the field column. The row is
/// found by its title, its description and any `keywords` (a settings key, such as `uiScale`).
pub fn item(title: impl Into<SharedString>, description: impl Into<SharedString>, keywords: Vec<SharedString>, control: Control) -> Item {
    let description: SharedString = description.into();
    let words = std::iter::once(description.clone()).chain(keywords);
    let shown = description.clone();
    described(title, move |_| shown.clone(), words, control)
}

/// [`item`] with a description worked out each time it is drawn.
pub fn described(title: impl Into<SharedString>, description: impl Fn(&App) -> SharedString + 'static, keywords: impl IntoIterator<Item = SharedString>, control: Control) -> Item {
    let title: SharedString = title.into();
    let words: Vec<SharedString> = std::iter::once(title.clone()).chain(keywords).collect();
    let mut item = Item::custom(words, move |place, window, cx| {
        let key = slug(&title);
        let row = Row { id: format!("setting-{}-{key}", place.page).into(), title: title.clone(), key: key.clone().into() };
        let muted = cx.theme().muted_foreground;
        let description = description(cx);
        let stacked = place.room < STACK && control.wide;
        let label = v_flex()
            .min_w_0()
            .gap_0p5()
            .child(div().text_size(crate::ui::r(14.)).font_weight(FontWeight::MEDIUM).child(row.title.clone()))
            .when(!description.is_empty(), |this| this.child(div().text_size(crate::ui::r(13.)).text_color(muted).child(description)));
        let field = div()
            .relative()
            .flex_none()
            .when(control.wide || place.room >= STACK, |d| d.w(crate::ui::r(FIELD)))
            .child(h_flex().w_full().justify_end().child((control.draw)(&row, window, cx)))
            .children(crate::script::probe(move || format!("settings:{key}:field"), cx));
        if stacked {
            return v_flex().w_full().gap(crate::ui::r(8.)).child(label).child(field).into_any_element();
        }
        h_flex().w_full().gap(crate::ui::r(24.)).child(label.flex_1()).child(field).into_any_element()
    });
    item.line = true;
    item
}

/// A switch, right-aligned in the field column.
pub fn switch<G, S>(get: G, set: S) -> Control
where
    G: Fn(&App) -> bool + 'static,
    S: Fn(bool, &mut App) + 'static,
{
    let set = Rc::new(set);
    Control::new(move |row, _, cx| {
        let set = set.clone();
        let label = row.title.clone();
        let key = row.key.clone();
        div()
            .relative()
            .flex_none()
            .child(
                Switch::new(row.id.clone())
                    .accessibility_label(label)
                    .checked(get(cx))
                    .on_click(move |on: &bool, _, cx| set(*on, cx)),
            )
            .children(crate::script::probe(move || format!("settings:{key}:control"), cx))
            .into_any_element()
    })
}

/// A dropdown: a button showing the current option, as wide as the field column.
pub fn dropdown<G, S>(options: Vec<(SharedString, SharedString)>, get: G, set: S) -> Control
where
    G: Fn(&App) -> SharedString + 'static,
    S: Fn(SharedString, &mut App) + 'static,
{
    let options = Rc::new(options);
    let set = Rc::new(set);
    Control::wide(move |row, _, cx| {
        let current = get(cx);
        let shown = options.iter().find(|(v, _)| *v == current).map(|(_, l)| l.clone()).unwrap_or_else(|| current.clone());
        let (options, set) = (options.clone(), set.clone());
        field_button(row.id.clone(), shown.clone(), IconName::ChevronDown, cx)
            .accessibility_label(SharedString::from(format!("{}: {}", row.title, shown)))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (value, label) in options.iter() {
                    let set = set.clone();
                    let value = value.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(value == current).on_click(move |_, _, cx| set(value.clone(), cx)));
                }
                menu
            })
            .into_any_element()
    })
}

/// A button as wide as the field column, with `label` on the left and `icon` on the right.
pub fn field_button(id: impl Into<ElementId>, label: SharedString, icon: IconName, cx: &App) -> Button {
    let theme = cx.theme();
    Button::new(id).outline().w(crate::ui::r(FIELD)).h(crate::ui::r(CONTROL)).px(crate::ui::r(10.)).rounded(crate::ui::p(cx, 8.)).bg(theme.background).border_color(theme.input).child(
        h_flex()
            .w_full()
            .justify_between()
            .gap(crate::ui::r(6.))
            .text_size(crate::ui::r(14.))
            .font_weight(FontWeight::NORMAL)
            .child(div().min_w_0().truncate().child(label))
            .child(Icon::new(icon).small().text_color(theme.muted_foreground)),
    )
}

/// A few short choices, all in view.
pub fn segmented<G, S>(options: &'static [(&'static str, &'static str)], get: G, set: S) -> Control
where
    G: Fn(&App) -> SharedString + 'static,
    S: Fn(&'static str, &mut App) + 'static,
{
    let set = Rc::new(set);
    Control::wide(move |row, _, cx| {
        let current = get(cx);
        let children = options.iter().map(|(value, label)| {
            let (set, key) = (set.clone(), format!("settings:{}:{value}", row.key));
            let button = crate::ui::segment(SharedString::from(format!("{}-{value}", row.id)), current == *value, cx)
                .label(*label)
                .accessibility_label(SharedString::from(format!("{}: {label}", row.title)))
                .on_click(move |_, _, cx| set(value, cx));
            div().relative().child(button).children(crate::script::probe(move || key, cx)).into_any_element()
        });
        crate::ui::segments(children.collect(), cx).into_any_element()
    })
}

/// A button that opens something else.
pub fn opener(label: &'static str, open: impl Fn(&mut Window, &mut App) + 'static) -> Control {
    action(label, IconName::ChevronRight, open)
}

/// A button that does something.
pub fn action(label: &'static str, icon: IconName, open: impl Fn(&mut Window, &mut App) + 'static) -> Control {
    let open = Rc::new(open);
    Control::wide(move |row, _, cx| {
        let open = open.clone();
        field_button(row.id.clone(), label.into(), icon.clone(), cx).on_click(move |_, window, cx| open(window, cx)).into_any_element()
    })
}

/// The vault path of a note, picked from a list of the vault's notes. Empty: none.
pub fn note<G, S>(get: G, set: S) -> Control
where
    G: Fn(&App) -> String + 'static,
    S: Fn(String, &mut App) + 'static,
{
    let set: Rc<dyn Fn(String, &mut App)> = Rc::new(set);
    Control::wide(move |row, _, cx| {
        let path = get(cx);
        let none = path.is_empty();
        let name = path.rsplit('/').next().unwrap_or("").trim_end_matches(".md").to_string();
        let (pick, clear) = (set.clone(), set.clone());
        let shown: SharedString = if none { "Choose a note".into() } else { name.into() };
        let button = field_button(row.id.clone(), shown.clone(), IconName::FileText, cx)
            .accessibility_label(SharedString::from(format!("{}: {shown}", row.title)))
            .when(none, |b| b.text_color(cx.theme().muted_foreground))
            .on_click(move |_, window, cx| crate::plugins::switcher::pick_note(pick.clone(), window, cx));
        if none {
            return button.into_any_element();
        }
        let id = SharedString::from(format!("{}-clear", row.id));
        h_flex()
            .w_full()
            .gap(crate::ui::r(4.))
            .child(button.w_auto().flex_1().min_w_0().tooltip(path))
            .child(crate::ui::icon_button(id, IconName::X).tooltip("Use no note").on_click(move |_, _, cx| clear(String::new(), cx)))
            .into_any_element()
    })
}

/// A one-line text box, as wide as the field column.
pub fn input<G, S>(get: G, set: S) -> Control
where
    G: Fn(&App) -> SharedString + 'static,
    S: Fn(SharedString, &mut App) + 'static,
{
    let set = Rc::new(set);
    Control::wide(move |row, window, cx| {
        let value = get(cx);
        let on_change = set.clone();
        let state = window.use_keyed_state(row.id.clone(), cx, {
            let value = value.clone();
            move |window, cx| {
                let text = cx.new(|cx| InputState::new(window, cx).default_value(value));
                let sub = cx.subscribe(&text, move |_: &mut TextBox, text, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        on_change(text.read(cx).value(), cx);
                    }
                });
                TextBox { text, _sub: sub }
            }
        });
        // Show a value changed elsewhere: another page, or a reset.
        state.update(cx, |field, cx| {
            if field.text.read(cx).value() != value {
                field.text.update(cx, |text, cx| text.set_value(value.clone(), window, cx));
            }
        });
        Input::new(&state.read(cx).text).aria_label(row.title.clone()).w_full().h(crate::ui::r(CONTROL)).bg(cx.theme().background).into_any_element()
    })
}

/// A one-line text box that shows `placeholder` while it is empty. Unlike in [`input`], what is typed
/// stays as it is when `set` doesn't take it, or stores it differently.
pub fn text_or<P, G, S>(placeholder: P, get: G, set: S) -> Control
where
    P: Fn(&App) -> SharedString + 'static,
    G: Fn(&App) -> SharedString + 'static,
    S: Fn(SharedString, &mut App) + 'static,
{
    let set = Rc::new(set);
    Control::wide(move |row, window, cx| {
        let (value, placeholder) = (get(cx), placeholder(cx));
        let on_change = set.clone();
        let state = window.use_keyed_state(row.id.clone(), cx, {
            let value = value.clone();
            move |window, cx| {
                let text = cx.new(|cx| InputState::new(window, cx).default_value(value.clone()));
                let sub = cx.subscribe(&text, move |_: &mut LooseBox, text, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        on_change(text.read(cx).value(), cx);
                    }
                });
                LooseBox { text, placeholder: SharedString::default(), stored: value, _sub: sub }
            }
        });
        state.update(cx, |field, cx| {
            if field.placeholder != placeholder {
                field.placeholder = placeholder.clone();
                field.text.update(cx, |text, cx| text.set_placeholder(placeholder, window, cx));
            }
            // a value that changed: by typing here, or elsewhere (a reset)
            if field.stored != value {
                field.stored = value.clone();
                if field.text.read(cx).value().trim() != value.trim() {
                    field.text.update(cx, |text, cx| text.set_value(value, window, cx));
                }
            }
        });
        Input::new(&state.read(cx).text).aria_label(row.title.clone()).w_full().h(crate::ui::r(CONTROL)).bg(cx.theme().background).into_any_element()
    })
}

/// A colour, chosen in a picker that opens below it. It is stored once the picker closes, because
/// the picker's sliders change it all the time.
pub fn color<G, S>(get: G, set: S) -> Control
where
    G: Fn(&App) -> Hsla + 'static,
    S: Fn(Hsla, &mut App) + 'static,
{
    let set = Rc::new(set);
    Control::new(move |row, window, cx| {
        let value = get(cx);
        let set = set.clone();
        let state = window.use_keyed_state(row.id.clone(), cx, move |window, cx| {
            let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(value));
            let store = set.clone();
            let picked = cx.subscribe(&picker, move |field: &mut ColorBox, picker, event: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(Some(color)) = event else { return };
                if picker.read(cx).is_open() {
                    field.pending = Some(*color);
                } else {
                    field.pending = None;
                    store(*color, cx);
                }
            });
            let closed = cx.observe(&picker, move |field: &mut ColorBox, picker, cx| {
                if !picker.read(cx).is_open() {
                    if let Some(color) = field.pending.take() {
                        set(color, cx);
                    }
                }
            });
            ColorBox { picker, stored: value, pending: None, _subs: [picked, closed] }
        });
        state.update(cx, |field, cx| {
            if field.stored != value {
                field.stored = value;
                field.picker.update(cx, |picker, cx| picker.set_value(value, window, cx));
            }
        });
        let key = row.key.clone();
        div()
            .relative()
            .flex_none()
            .child(ColorPicker::new(&state.read(cx).picker).accessibility_label(row.title.clone()).anchor(Anchor::TopRight))
            .children(crate::script::probe(move || format!("settings:{key}:control"), cx))
            .into_any_element()
    })
}

/// A number box, as wide as the field column.
pub fn number<G, S>(get: G, set: S) -> Control
where
    G: Fn(&App) -> f64 + 'static,
    S: Fn(f64, &mut App) + 'static,
{
    let set = Rc::new(set);
    Control::wide(move |row, window, cx| {
        let value = get(cx);
        let on_change = set.clone();
        let state = window.use_keyed_state(row.id.clone(), cx, move |window, cx| {
            let text = cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()).step(1.0));
            let sub = cx.subscribe(&text, move |field: &mut NumberBox, text, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    // Unparsable intermediates ("-", "", "1.") are left alone so the next
                    // keystroke can finish them.
                    if let Ok(parsed) = text.read(cx).value().parse::<f64>() {
                        if parsed != field.value {
                            field.value = parsed;
                            on_change(parsed, cx);
                        }
                    }
                }
            });
            NumberBox { text, value, _sub: sub }
        });
        // Show a value changed elsewhere, and leave the text alone while it is being typed.
        state.update(cx, |field, cx| {
            if field.value != value {
                field.value = value;
                field.text.update(cx, |text, cx| text.set_value(SharedString::from(value.to_string()), window, cx));
            }
        });
        NumberInput::new(&state.read(cx).text).accessibility_label(row.title.clone()).w_full().h(crate::ui::r(CONTROL)).bg(cx.theme().background).into_any_element()
    })
}

struct TextBox {
    text: Entity<InputState>,
    _sub: Subscription,
}

struct LooseBox {
    text: Entity<InputState>,
    placeholder: SharedString,
    /// What was stored when it was last drawn.
    stored: SharedString,
    _sub: Subscription,
}

struct ColorBox {
    picker: Entity<ColorPickerState>,
    stored: Hsla,
    pending: Option<Hsla>,
    _subs: [Subscription; 2],
}

struct NumberBox {
    text: Entity<InputState>,
    value: f64,
    _sub: Subscription,
}

