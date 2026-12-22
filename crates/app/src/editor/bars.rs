//! Places the controls plugins float over the text ([`EditorBar`]): beside a selection, and next
//! to the caret on an empty line.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::*;

use super::{Editor, ViewMode};
use crate::plugins::{BarPlace, EditorBar, PluginHost};

/// How long a selection made with the keyboard has to stay the same before its bar opens, so that
/// it doesn't flicker while the selection grows.
const SETTLE: Duration = Duration::from_millis(200);
/// The bar's height and its distance from the text, at 100% scale.
const HEIGHT: f32 = 40.0;
const DISTANCE: f32 = 8.0;

#[derive(Default)]
pub(super) struct Bars {
    /// The selection last seen, by document version.
    seen: (u64, Range<usize>),
    settled: bool,
    pub(super) shown: bool,
    /// Closed with Esc; stays closed until the selection is gone.
    dismissed: bool,
    /// Frames drawn since the focus left the editor and its bars.
    blurred: u8,
}

impl Editor {
    /// The selection was finished with the mouse.
    pub(super) fn settle_selection(&mut self, cx: &mut Context<Self>) {
        self.bars.seen = (self.doc.version(), self.doc.selection().range());
        self.bars.settled = true;
        cx.notify();
    }

    /// Closes the bar beside the selection; false if there is none.
    pub(super) fn dismiss_bar(&mut self, cx: &mut Context<Self>) -> bool {
        let shown = std::mem::take(&mut self.bars.shown);
        if shown {
            self.bars.dismissed = true;
            cx.notify();
        }
        shown
    }

    pub(super) fn render_bars(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let sel = self.doc.selection().range();
        if sel.is_empty() {
            self.bars = Bars { blurred: self.bars.blurred, ..Default::default() };
        }
        if self.focus.contains_focused(window, cx) {
            self.bars.blurred = 0;
        } else if self.bars.blurred < 2 {
            // A menu opened from a bar has the focus before it is first drawn, and until then it
            // doesn't count as part of the editor.
            self.bars.blurred += 1;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        if self.mode == ViewMode::Reading || self.plain || self.bars.blurred >= 2 {
            self.bars.shown = false;
            return Vec::new();
        }
        if sel.is_empty() { self.empty_line_bar(sel.start, window, cx) } else { self.selection_bar(sel, window, cx) }
    }

    fn bars_at(place: BarPlace, cx: &App) -> Vec<EditorBar> {
        cx.try_global::<PluginHost>().map(|h| h.reg.editor_bars.iter().map(|(_, b)| b).filter(|b| b.place == place).cloned().collect()).unwrap_or_default()
    }

    fn selection_bar(&mut self, sel: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.dragging || self.bars.dismissed {
            self.bars.shown = false;
            return Vec::new();
        }
        let bars = Self::bars_at(BarPlace::Selection, cx);
        if bars.is_empty() {
            return Vec::new();
        }
        let now = (self.doc.version(), sel.clone());
        if !self.bars.shown {
            if self.bars.seen != now {
                self.bars.seen = now.clone();
                self.bars.settled = false;
                cx.spawn(async move |e, cx| {
                    cx.background_executor().timer(SETTLE).await;
                    let _ = e.update(cx, |e, cx| {
                        if e.bars.seen == now {
                            e.bars.settled = true;
                            cx.notify();
                        }
                    });
                })
                .detach();
                return Vec::new();
            }
            if !self.bars.settled {
                return Vec::new();
            }
        }
        self.bars.shown = true;
        let scale = crate::theme::ui_scale(cx);
        let room = f32::from(self.scroll.bounds().size.width) / scale - 16.0;
        let editor = cx.entity();
        bars.iter()
            .filter_map(|b| (b.render)(self, room, window, cx))
            .map(|(width, bar)| Float::new(&editor, bar, move |e| e.beside_selection(width, scale)))
            .collect()
    }

    /// Below the selection, else above it. A selection that fills the view has no free side.
    fn beside_selection(&self, width: f32, scale: f32) -> Option<Point<Pixels>> {
        let sel = self.doc.selection().range();
        let area = self.scroll.bounds();
        let (height, gap) = (px(HEIGHT * scale), px(DISTANCE * scale));
        let (first, last) = (self.caret_bounds(sel.start), self.caret_bounds(sel.end));
        let free = |y: &Pixels| *y >= area.top() && *y + height <= area.bottom();
        let y = last.map(|b| b.bottom() + gap).filter(free).or(first.map(|b| b.top() - gap - height).filter(free))?;
        let left = first.iter().chain(last.iter()).map(|b| b.left()).fold(area.right(), Pixels::min);
        Some(point(left.min(area.right() - px((width + 8.0) * scale)).max(area.left() + px(8.0 * scale)), y))
    }

    fn empty_line_bar(&mut self, head: usize, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let line = self.doc.line_of(head);
        if self.suggest.is_some() || self.doc.line_start(line) != self.doc.line_end(line) || self.inside_block(head) {
            return Vec::new();
        }
        let scale = crate::theme::ui_scale(cx);
        let room = f32::from(self.scroll.bounds().size.width) / scale;
        let editor = cx.entity();
        Self::bars_at(BarPlace::EmptyLine, cx)
            .iter()
            .filter_map(|b| (b.render)(self, room, window, cx))
            .map(|(width, bar)| {
                Float::new(&editor, bar, move |e| {
                    let area = e.scroll.bounds();
                    let caret = e.caret_bounds(e.doc.selection().head).filter(|c| c.top() >= area.top() && c.bottom() <= area.bottom())?;
                    Some(point(caret.left() - px((width + 6.0) * scale), caret.center().y - px(12.0 * scale)))
                })
            })
            .collect()
    }

    /// Whether an empty line at `at` belongs to a block that goes on after it: code, math or
    /// properties, where a table or a callout makes no sense.
    fn inside_block(&self, at: usize) -> bool {
        self.proj.locate(at).and_then(|(key, _)| self.proj.leaf(key)).is_some_and(|leaf| leaf.src.start < at && at < leaf.src.end)
    }
}

type Place = Box<dyn Fn(&Editor) -> Option<Point<Pixels>>>;

/// Puts a bar where `place` says once the text is laid out: this frame's text, not the last one's,
/// or a click right after a change would hit the wrong place.
struct Float {
    editor: Entity<Editor>,
    place: Place,
    bar: AnyElement,
}

impl Float {
    fn new(editor: &Entity<Editor>, bar: AnyElement, place: impl Fn(&Editor) -> Option<Point<Pixels>> + 'static) -> AnyElement {
        // a click on the bar must not move the caret in the text under it
        let bar = div().block_mouse_except_scroll().child(bar).into_any_element();
        deferred(Self { editor: editor.clone(), place: Box::new(place), bar }).with_priority(1).into_any_element()
    }
}

impl Element for Float {
    type RequestLayoutState = ();
    /// Whether there is a place for it.
    type PrepaintState = bool;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let bar = self.bar.request_layout(window, cx);
        (window.request_layout(Style { position: Position::Absolute, ..Default::default() }, [bar], cx), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> bool {
        let Some(at) = (self.place)(self.editor.read(cx)) else { return false };
        window.with_element_offset(at - bounds.origin, |window| self.bar.prepaint(window, cx));
        true
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), placed: &mut bool, window: &mut Window, cx: &mut App) {
        if *placed {
            self.bar.paint(window, cx);
        }
    }
}
