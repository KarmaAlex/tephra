//! Shared UI pieces sized like Obsidian's at 100% (measured on Obsidian 1.15):
//! 16 px icons in 28×24 buttons, 25 px list rows with 13 px text, a 44 px ribbon, 300 px
//! sidebars. Sizes are in rems, so the UI scale (Settings → Appearance) scales them all.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::*;

/// Obsidian's pixel size at 100% as rems (1 rem = 16 px at 100%).
pub fn r(px_at_100: f32) -> Rems {
    rems(px_at_100 / 16.0)
}

/// An icon button like Obsidian's (ribbon, sidebar headers, toolbars).
pub fn icon_button(id: impl Into<ElementId>, icon: impl Into<gpui_kit::component::Icon>) -> Button {
    Button::new(id).ghost().icon(icon).w(r(28.)).h(r(24.))
}

/// Obsidian's pixel size at 100%, scaled (for APIs that take pixels, such as dialog widths).
pub fn p(cx: &App, px_at_100: f32) -> Pixels {
    px(px_at_100 * crate::theme::ui_scale(cx))
}

/// Ribbon width and sidebar width.
pub const RIBBON: f32 = 44.0;
pub const SIDEBAR: f32 = 300.0;

/// The match-case / whole-word / regex toggles shown at the end of a search box (Alt+C,
/// Alt+W, Alt+R where the box handles them, see [`toggle_for_key`]).
pub fn search_toggles(id: &'static str, o: tephra_core::search::SearchOptions, on_change: impl Fn(tephra_core::search::SearchOptions, &mut Window, &mut App) + 'static) -> Div {
    use gpui_kit::component::{Selectable as _, Sizable as _};
    let on_change = std::rc::Rc::new(on_change);
    let toggle = |n: usize, label: &'static str, tip: &'static str, on: bool, flip: fn(&mut tephra_core::search::SearchOptions)| {
        let f = on_change.clone();
        // fixed size: the outline's border must not shift the neighbours when toggled
        let b = Button::new((id, n)).xsmall().w(r(26.)).h(r(22.)).label(label).selected(on).tooltip(tip);
        // ghost's selected tint is too faint to read as "on"
        let b = if on { b.outline() } else { b.ghost() };
        b.on_click(move |_, window, cx| {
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
