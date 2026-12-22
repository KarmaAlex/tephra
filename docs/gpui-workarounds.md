# GPUI and gpui-kit workarounds

Code in Tephra that exists because of a bug or a gap in GPUI or gpui-kit. Go through this list
when upgrading either one: check the "Remove when" condition, delete the code, and run the test
named with it. Add an entry with every new workaround, and drop the entry with the code.

Checked against gpui-kit 0.13.0 (gpui-pre 0.3.16), GPUI `main` at 204a8c36 and gpui-kit `main`
at bb798f4, in December 2026.

## Ready to remove

| Workaround | Why it exists | Remove when |
|---|---|---|
| `register_languages` in `editor/render.rs`, called from `main.rs` | gpui-kit registered C++ with only the C++-specific highlight rules, so types, strings and comments had no colour | Now: gpui-kit 0.13 combines the C and C++ rules itself ([gpui-kit#4367](https://github.com/longbridge/gpui-kit/pull/4367)) and the function returns early. Keep the unit test in `render.rs` |
| The `dir:` checks that replace `TreeItem::is_folder` (`is_dir_row` in `file_drag.rs`, `toggle_dir` in `workspace.rs`) | `is_folder` means "has children", so empty folders behaved like notes | gpui-kit is at 1.0 or later, which has `TreeItem::folder` ([gpui-kit#4734](https://github.com/longbridge/gpui-kit/pull/4734)). The `dir:` prefix itself stays, as row ids need it. Test: `emptyfolder.sh` |

## Touch (`touch.rs`)

`tests/ui/touch.sh` covers all of these except reading `wl_touch`, which needs a touchscreen or
a compositor that can fake one.

| Workaround | Why it exists | Remove when |
|---|---|---|
| `mod wayland`, `attach`, and the Linux-only dependencies in `crates/app/Cargo.toml` | GPUI's Wayland backend never binds `wl_touch` ([gpui#106](https://github.com/zed-industries/gpui/issues/106)) | GPUI delivers `TouchEvent`s on Wayland ([gpui#446](https://github.com/zed-industries/gpui/pull/446)). Remove it in the same change as the upgrade, or every touch arrives twice. `deliver` and `Contacts` are fed from here, so what is left of them needs another way in |
| `Contacts`, the second-finger half | GPUI's recogniser ignores a second finger, so it never sends `PinchEvent` for touches. gpui#446 doesn't change that | GPUI recognises a touch pinch. Then only the graph's `on_pinch` is needed |
| `release_pointer`, `leave_window`, `allow_tooltips`, `LastScroll`, `Settling` | GPUI leaves the pointer where the finger was and still reports hover to `on_hover` listeners, which gpui-kit's tooltips use, so a tap opened a tooltip ([gpui#934](https://github.com/zed-industries/gpui/issues/934)) | gpui#934 is fixed. Check that holding a finger on a button still shows its tooltip: that comes from the next entry |
| `Resting`, `hover`, `exit` (a held finger replayed as mouse movement) | GPUI turns hover styles off after touch input, so holding an element gave no feedback | GPUI or gpui-kit offers a style for an element under a held finger |
| `MouseDrag`, `mouse_drag_area` (dividers) and `on_drag` | gpui-kit's resize handles only follow the mouse, and GPUI hit-tests every phase of a touch drag at its start, which a moving handle leaves | gpui-kit's resize handles follow a touch drag. `on_drag` is also how the graph pans, so it stays unless GPUI has an element-level equivalent |
| The long-press part of `window_input` | gpui-kit menus close on a mouse press outside them, and a long press is not one, so several could be open | A long press outside an open gpui-kit menu closes it |
| `vertical_scroll_area` | GPUI scrolls a vertical list by a sideways swipe unless it has `restrict_scroll_to_axis`, and gpui-kit's lists and trees don't pass that on | gpui-kit's lists restrict the axis or let us set it. The direct `restrict_scroll_to_axis()` calls elsewhere are normal API use |

## Painting and layout

| Workaround | Why it exists | Remove when |
|---|---|---|
| `device_snap` in `atoms.rs` | gpui-kit draws an "OBJ" placeholder for an inline object whose baseline is below its measured height, which rounding to device pixels causes at fractional scales | gpui-kit tolerates that rounding. Check images and `<sup>` at 125% and 175% display scale |
| Formulas decoded to `RenderImage` up front (`math.rs`) | GPUI decodes an `Arc<Image>` in the background and paints nothing until it is done, so formulas flickered while typing | GPUI can decode an image within the frame. Low priority: decoding up front costs little |
| `request_animation_frame` after scrolling to the caret (`editor/element.rs`) and `on_next_frame` with `refresh` (`plugins/horizontal_blocks.rs`) | `Window::refresh` does nothing while a frame is being drawn | `refresh` during a draw schedules another frame. Tests: `caret.sh`, `hblocks.sh` |

## gpui-kit's look

| Workaround | Why it exists | Remove when |
|---|---|---|
| `with_move_transition(false)` in `main.rs` | Tooltips slid only between buttons in one row, and left a gap while shrinking to a shorter text | Both are fixed in gpui-kit. The option itself is supported API ([gpui-kit#4330](https://github.com/longbridge/gpui-kit/pull/4330)), so keeping it is fine |
| The doubled strength for dark mode in `button_hover` (`theme.rs`) | gpui-kit paints hovered ghost buttons at half the `accent` opacity in dark mode | gpui-kit uses the full colour. Then use 1.5 in both modes, or hovered buttons become too bright |

## Missing features

Gaps rather than bugs. Each could be simplified if GPUI gains the feature.

- Superscript and subscript are inline objects (`SupSubPlugin` in `atoms.rs`), because GPUI text
  had no baseline shift. gpui-kit 0.13's text highlights have a `baseline_shift_em` that may
  replace them; this hasn't been tried.
- `justify` alignment is left as written (`editor/mod.rs`): GPUI has no justified text.
- The Windows cross-build compiles GPUI's Direct3D shaders with vkd3d (`packaging/windows/build.sh`),
  because `gpui-pre-d3d11` only runs `fxc.exe` on a Windows host.
