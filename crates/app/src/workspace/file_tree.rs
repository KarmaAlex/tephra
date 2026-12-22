//! The file list's tree: gpui-kit's, drawn as its styled `Tree` draws it, plus space after the
//! last row that scrolls with the list.

use std::cell::Cell;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{PopupMenu, ShowContextMenu};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tree::{TreeEntry, TreeState};

use super::*;

/// `row` draws an entry (index, entry, whether it is selected), `menu` fills its context menu.
pub(super) fn file_tree(
    state: &Entity<TreeState>,
    space_after: Rems,
    row: impl Fn(usize, &TreeEntry, bool, &mut App) -> ListItem + 'static,
    menu: impl Fn(&TreeEntry, PopupMenu, &mut App) -> PopupMenu + 'static,
    cx: &App,
) -> impl IntoElement {
    let scroll = state.read(cx).scroll_handle().clone();
    let menu = Rc::new(menu);
    let entries = state.clone();
    let selected_row: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
    let drawn = selected_row.clone();
    let list = gpui_kit::base::Tree::new(state)
        .item(move |ix, entry, at, _, cx| {
            let id = entry.item().id.clone();
            let (menu, entries, drawn) = (menu.clone(), entries.clone(), drawn.clone());
            div()
                .relative()
                .child(row(ix, entry, at.is_selected(), cx).disabled(entry.is_disabled()).selected(at.is_selected()).secondary_selected(at.is_right_clicked()))
                .when(at.is_selected(), |d| d.child(canvas(move |b, _, _| drawn.set(Some(b)), |_, _, _, _| {}).absolute().size_full()))
                .context_menu(move |m, _, cx| match entries.read(cx).entry(ix).filter(|e| e.item().id == id).cloned() {
                    Some(entry) => menu(&entry, m, cx),
                    None => m,
                })
                .into_any_element()
        })
        .list_style(StyleRefinement::default().flex_grow_1().size_full().pb(space_after))
        .relative()
        .size_full();
    div()
        .id("file-tree")
        .size_full()
        // the rows are inside the focused tree, not around it, so the key opens the selected one's
        // menu from here, as a right-click does
        .on_action(move |_: &ShowContextMenu, window, cx| {
            let Some(row) = selected_row.get() else { return cx.propagate() };
            window.defer(cx, move |window, cx| {
                let (button, position) = (MouseButton::Right, row.center());
                window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, click_count: 1, ..Default::default() }), cx);
                window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, click_count: 1, ..Default::default() }), cx);
            });
        })
        .child(list)
        .vertical_scrollbar(&scroll)
}
