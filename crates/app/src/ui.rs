//! Shared UI pieces sized like Obsidian's at 100% (measured on Obsidian 1.15):
//! 16 px icons in 28×24 buttons. Sizes are in rems, so the UI scale (Settings → Appearance)
//! scales them all. `docs/ui-conventions.md` lists the sizes to use.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::*;

/// Obsidian's pixel size at 100% as rems (1 rem = 16 px at 100%).
pub fn r(px_at_100: f32) -> Rems {
    rems(px_at_100 / 16.0)
}

/// "1 note", "2 notes", "2 matches".
pub fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else if what.ends_with("ch") { "es" } else { "s" })
}

/// An icon button like Obsidian's (panel headers, toolbars).
pub fn icon_button(id: impl Into<ElementId>, icon: impl Into<gpui_kit::component::Icon>) -> Button {
    Button::new(id).ghost().icon(icon).w(r(28.)).h(r(24.))
}

/// `label` with the command's shortcut, as it is set now: "New note (Ctrl+N)".
pub fn tip(label: &str, command: &str, cx: &App) -> String {
    match shortcut(command, cx) {
        Some(k) => format!("{label} ({k})"),
        None => label.to_string(),
    }
}

pub fn shortcut(command: &str, cx: &App) -> Option<String> {
    cx.try_global::<crate::plugins::PluginHost>()?.shortcut(command)
}

/// `button` as a toggle: tinted with the accent while `on`.
pub fn toggled(button: Button, on: bool, cx: &App) -> Button {
    use gpui_kit::component::{ActiveTheme as _, Selectable as _};
    let theme = cx.theme();
    let button = button.selected(on);
    if on { button.bg(theme.primary.opacity(0.2)).text_color(theme.foreground) } else { button }
}

/// A row of alternatives of which one is chosen.
pub fn segments(children: Vec<AnyElement>, cx: &App) -> Div {
    use gpui_kit::component::ActiveTheme as _;
    gpui_kit::component::h_flex().p(r(2.)).gap(r(2.)).rounded(p(cx, 8.)).bg(cx.theme().foreground.opacity(0.06)).children(children)
}

/// One of the alternatives in [`segments`]. The chosen one is raised and in bolder text, so it
/// doesn't rest on a colour.
pub fn segment(id: impl Into<ElementId>, on: bool, cx: &App) -> Button {
    use gpui_kit::component::{ActiveTheme as _, Selectable as _};
    let theme = cx.theme();
    let b = Button::new(id).ghost().selected(on).h(r(26.)).px(r(9.)).rounded(p(cx, 6.)).text_size(r(13.));
    if on {
        b.bg(theme.popover).shadow_xs().text_color(theme.foreground).font_weight(FontWeight::MEDIUM)
    } else {
        b.text_color(theme.muted_foreground)
    }
}

/// Obsidian's pixel size at 100%, scaled (for APIs that take pixels, such as dialog widths).
pub fn p(cx: &App, px_at_100: f32) -> Pixels {
    px(px_at_100 * crate::theme::ui_scale(cx))
}

/// A clickable row of a sidebar list, `depth` levels in.
pub fn list_row(id: impl Into<ElementId>, depth: usize, chosen: bool, cx: &App) -> Stateful<Div> {
    use gpui_kit::component::ActiveTheme as _;
    let theme = cx.theme();
    let row = gpui_kit::component::h_flex().id(id).flex_none().w_full().h(r(28.)).pl(r(8. + 14. * depth as f32)).pr(r(8.)).gap(r(8.)).rounded(p(cx, 6.)).text_size(r(13.5)).cursor_pointer();
    if chosen { row.bg(theme.list_active).font_weight(FontWeight::MEDIUM) } else { row.hover(|s| s.bg(theme.list_hover)) }
}

/// The match-case / whole-word / regex toggles shown at the end of a search box (Alt+C,
/// Alt+W, Alt+R where the box handles them, see [`toggle_for_key`]).
pub fn search_toggles(id: &'static str, o: tephra_core::search::SearchOptions, cx: &App, on_change: impl Fn(tephra_core::search::SearchOptions, &mut Window, &mut App) + 'static) -> Div {
    use gpui_kit::component::Sizable as _;
    let on_change = std::rc::Rc::new(on_change);
    let toggle = |n: usize, label: &'static str, tip: &'static str, on: bool, flip: fn(&mut tephra_core::search::SearchOptions)| {
        let f = on_change.clone();
        let b = Button::new((id, n)).ghost().xsmall().w(r(26.)).h(r(24.)).label(label).tooltip(tip);
        toggled(b, on, cx).on_click(move |_, window, cx| {
            let mut next = o;
            flip(&mut next);
            f(next, window, cx);
        })
    };
    div()
        .flex()
        .items_center()
        .gap_0p5()
        .child(toggle(0, "Aa", "Match case (Alt+C)", o.match_case, |o| o.match_case = !o.match_case))
        .child(toggle(1, "ab", "Match whole word (Alt+W)", o.whole_word, |o| o.whole_word = !o.whole_word))
        .child(toggle(2, ".*", "Use regular expression (Alt+R)", o.regex, |o| o.regex = !o.regex))
}

/// `o` with the option for an Alt+C / Alt+W / Alt+R keystroke flipped; None for other keys.
pub fn toggle_for_key(o: tephra_core::search::SearchOptions, k: &Keystroke) -> Option<tephra_core::search::SearchOptions> {
    let m = &k.modifiers;
    if !m.alt || m.control || m.platform || m.shift {
        return None;
    }
    let mut o = o;
    match k.key.as_str() {
        "c" => o.match_case = !o.match_case,
        "w" => o.whole_word = !o.whole_word,
        "r" => o.regex = !o.regex,
        _ => return None,
    }
    Some(o)
}
