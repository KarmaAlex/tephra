//! The sidebars' widths: dragging their edges, the commands that do the same, and how much room
//! the note keeps.

use super::*;

/// Widths are at 100% interface scale.
const LEFT: f32 = 264.0;
const RIGHT: f32 = 300.0;
/// Narrower, the tabs of a sidebar no longer fit.
const MIN: f32 = 220.0;
const MAX: f32 = 560.0;
/// What the note keeps beside the sidebars.
const NOTE: f32 = 400.0;
/// What stays visible beside a sidebar that is over the note, to close it with a click.
const BESIDE_OVERLAY: f32 = 48.0;
/// How much one command changes a width.
const STEP: f32 = 20.0;

/// The widths chosen for the sidebars. A narrow window shows less, without changing them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SideWidths {
    left: f32,
    right: f32,
}

impl Default for SideWidths {
    fn default() -> Self {
        Self { left: LEFT, right: RIGHT }
    }
}

impl SideWidths {
    pub(super) fn from_json(v: &serde_json::Value) -> Self {
        let read = |key: &str, default: f32| v.get(key).and_then(|x| x.as_f64()).map_or(default, |w| (w as f32).clamp(MIN, MAX));
        Self { left: read("leftWidth", LEFT), right: read("rightWidth", RIGHT) }
    }

    pub(super) fn write_json(&self, v: &mut serde_json::Value) {
        v["leftWidth"] = serde_json::json!(self.left.round() as i64);
        v["rightWidth"] = serde_json::json!(self.right.round() as i64);
    }

    fn of(&mut self, side: Side) -> &mut f32 {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    /// Both widths as drawn beside the note in a window this wide; None is a sidebar that isn't
    /// there. The right one gives way first.
    fn beside(&self, window: f32, left: bool, right: bool) -> (Option<f32>, Option<f32>) {
        let room = window - NOTE;
        let l = left.then(|| self.left.min(room - if right { MIN } else { 0.0 }).max(MIN));
        let r = right.then(|| self.right.min(room - l.unwrap_or(0.0)).max(MIN));
        (l, r)
    }
}

/// The edge of a sidebar being dragged: how far its width is from the pointer's place.
#[derive(Clone, Copy)]
pub(super) struct SideDrag {
    side: Side,
    offset: f32,
}

impl Workspace {
    /// The sidebar's width as drawn.
    pub(super) fn side_width(&self, side: Side) -> f32 {
        if !self.fits(side) {
            let chosen = match side {
                Side::Left => self.side_widths.left,
                Side::Right => self.side_widths.right,
            };
            return chosen.min(self.width - BESIDE_OVERLAY).max(MIN.min(self.width));
        }
        let other = |s: Side| self.fits(s) && self.side_shown(s);
        match side {
            Side::Left => self.side_widths.beside(self.width, true, other(Side::Right)).0,
            Side::Right => self.side_widths.beside(self.width, other(Side::Left), true).1,
        }
        .unwrap_or(MIN)
    }

    /// Chooses a width, within what the window has room for.
    fn set_side_width(&mut self, side: Side, width: f32, cx: &mut Context<Self>) {
        let other = match side {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        };
        let room = if !self.fits(side) {
            self.width - BESIDE_OVERLAY
        } else if self.fits(other) && self.side_shown(other) {
            self.width - NOTE - self.side_width(other)
        } else {
            self.width - NOTE
        };
        let width = width.min(room.min(MAX)).max(MIN).round();
        if self.side_width(side) != width {
            *self.side_widths.of(side) = width;
            cx.notify();
        }
    }

    /// Widens or narrows a sidebar that is open.
    pub(crate) fn step_side_width(&mut self, side: Side, wider: bool, cx: &mut Context<Self>) {
        if self.side_shown(side) {
            self.set_side_width(side, self.side_width(side) + if wider { STEP } else { -STEP }, cx);
            self.save_layout(cx);
        }
    }

    pub(crate) fn reset_side_widths(&mut self, cx: &mut Context<Self>) {
        self.side_widths = SideWidths::default();
        self.save_layout(cx);
        cx.notify();
    }

    /// The strip along a sidebar's edge that resizes it; a double-click restores the width. It
    /// covers more of the side without a scrollbar next to it.
    pub(super) fn side_edge(&self, side: Side, cx: &mut Context<Self>) -> AnyElement {
        let dragging = self.side_drag.is_some_and(|d| d.side == side);
        let accent = cx.theme().primary;
        let at = crate::ui::r(self.side_width(side));
        let strip = div().id(match side {
            Side::Left => "resize-left",
            Side::Right => "resize-right",
        });
        let line = div().absolute().top_0().bottom_0().left(px(1.)).w(px(2.));
        strip
            .group("side-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(8.))
            .map(|d| match side {
                Side::Left => d.left(at).ml(px(-2.)),
                Side::Right => d.right(at).mr(px(-6.)),
            })
            .cursor_col_resize()
            .occlude()
            .child(if dragging { line.bg(accent) } else { line.group_hover("side-edge", |s| s.bg(accent)) })
            .children(crate::script::probe(move || format!("resize-{}", if side == Side::Left { "left" } else { "right" }), cx))
            .child(crate::touch::mouse_drag_area(None))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count == 2 {
                        ws.side_drag = None;
                        *ws.side_widths.of(side) = *SideWidths::default().of(side);
                        ws.save_layout(cx);
                    } else {
                        ws.side_drag = Some(SideDrag { side, offset: ws.side_width(side) - ws.width_to(side, ev.position, cx) });
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// The distance from the window's edge on `side` to `at`.
    fn width_to(&self, side: Side, at: Point<Pixels>, cx: &App) -> f32 {
        let x = f32::from(at.x) / crate::theme::ui_scale(cx);
        match side {
            Side::Left => x,
            Side::Right => self.width - x,
        }
    }

    /// While an edge is dragged: follows the pointer anywhere in the window, and saves the width
    /// on release.
    pub(super) fn side_drag_listener(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let SideDrag { side, offset } = self.side_drag?;
        let weak = cx.entity().downgrade();
        let listen = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.set_window_cursor_style(CursorStyle::ResizeLeftRight);
                let ws = weak.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    cx.stop_propagation();
                    let _ = ws.update(cx, |ws, cx| {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            let width = ws.width_to(side, ev.position, cx) + offset;
                            ws.set_side_width(side, width, cx);
                        } else {
                            ws.end_side_drag(cx); // released outside the window
                        }
                    });
                });
                let ws = weak.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                        let _ = ws.update(cx, |ws, cx| ws.end_side_drag(cx));
                    }
                });
            },
        );
        Some(listen.absolute().size_0())
    }

    fn end_side_drag(&mut self, cx: &mut Context<Self>) {
        if self.side_drag.take().is_some() {
            self.save_layout(cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SideWidths, LEFT, MAX, MIN, NOTE, RIGHT};
    use serde_json::json;

    #[test]
    fn the_note_keeps_its_room() {
        let w = SideWidths { left: 500.0, right: 500.0 };
        assert_eq!(w.beside(2000.0, true, true), (Some(500.0), Some(500.0)));
        assert_eq!(w.beside(1100.0, true, true), (Some(480.0), Some(MIN)));
        assert_eq!(w.beside(1100.0, false, true), (None, Some(500.0)));
        assert_eq!(w.beside(720.0, true, false), (Some(720.0 - NOTE), None));
        assert_eq!(SideWidths::default().beside(1100.0, true, true), (Some(LEFT), Some(RIGHT)));
    }

    #[test]
    fn saved_widths_are_read_back_within_limits() {
        let w = SideWidths { left: 300.0, right: 410.0 };
        let mut v = json!({});
        w.write_json(&mut v);
        assert_eq!(SideWidths::from_json(&v), w);
        assert_eq!(SideWidths::from_json(&json!({})), SideWidths::default());
        assert_eq!(SideWidths::from_json(&json!({"leftWidth": 5, "rightWidth": 9000})), SideWidths { left: MIN, right: MAX });
    }
}
