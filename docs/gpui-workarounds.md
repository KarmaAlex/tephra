# GPUI and gpui-kit workarounds

Code in Tephra that exists because of a bug or a gap in GPUI or gpui-kit. Go through this list
when upgrading either one: check the "Remove when" condition, delete the code, and run the test
named with it. Add an entry with every new workaround, and drop the entry with the code.

Checked against gpui-kit 1.1.0 and GPUI 0.3.0, in December 2026.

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
  had no baseline shift. gpui-kit's text highlights have a `baseline_shift_em` that may
  replace them; this hasn't been tried.
- `justify` alignment is left as written (`editor/mod.rs`): GPUI has no justified text.
- The Windows cross-build compiles GPUI's Direct3D shaders with vkd3d (`packaging/windows/build.sh`),
  because `gpui_renderer_d3d11` only runs `fxc.exe` on a Windows host.
