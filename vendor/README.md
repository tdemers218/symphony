# Vendored crates

Copies of third-party crates that Symphony changes. Each keeps its own
licence file. Cargo uses them through `[patch.crates-io]` in the root
`Cargo.toml`.

## egui_dock 0.22.0 (MIT, by Adam Gąsior and contributors)

From crates.io. Symphony's changes, marked `// Symphony:` in the code:

- `src/widgets/dock_area/` tracks a 160 ms edge hover in transient state.
  Split buttons wait 100 ms before reflow, with no extra delay on edges or release.
  The receiving leaf resizes its child UI for a reversible split preview.
  Hit testing keeps the original bounds until release. Outside the tab
  strip the dragged view renders once in a foreground UI with its original
  widget IDs. A lone floating source retains capture with no visible frame.
- `src/widgets/tab_viewer.rs` and `src/widgets/dock_area/show/mod.rs`:
  `on_tab_move` reports a committed drop or Eject before the source leaf
  is removed. Symphony animates the moved view, including single-tab
  windows docking into a split. Reordering a tab stays within its strip.
- `src/widgets/dock_area/drag_and_drop.rs`: drop-target buttons and the
  areas they highlight have rounded corners, and highlights fade in instead
  of appearing at once (glass-lite look, DESIGN §9). Edge targets preview
  the receiving half. Leaving the source window releases its hover lock,
  keeping quick returns to the main surface responsive.
- `src/widgets/dock_area/show/separator.rs`: dividers snap magnetically
  (10 points) to a divider they continue into, easing in and out of the
  snap. Lined up, they form one junction that drags on both axes. Dividers
  are named "Resize views" for screen readers.
- `src/widgets/dock_area/mod.rs` and `show/window_surface.rs`:
  `DockArea::window_frame` and `DockArea::window_backdrop` let the app give
  floating windows its glass frame and paint the wallpaper backdrop under
  their contents.

To update: copy the new version over this folder, then reapply the
changes marked `// Symphony:`.
- `src/widgets/dock_area/show/leaf.rs`: Close in a tab's right-click
  menu, and middle-click close, depend only on the tab being closeable,
  not on tabs showing a × (Symphony hides it).
- `src/widgets/dock_area/show/leaf.rs` (`tab_title`): the active tab's
  fill slides from the previously active tab to the new one, one
  highlight per tab bar, measured from the bar's left edge.
- `src/dock_state/tree/mod.rs` and `show/mod.rs`: `Tree::transpose_grid`
  re-stores a 2x2 grid of views the other way round (columns of rows <->
  rows of columns) with the same fractions. `DockArea` calls it when the
  pointer rests on one segment of a long divider where two dividers
  cross and line up, so that segment moves on its own.

## egui-wgpu 0.37.0 (MIT OR Apache-2.0, by the egui authors)

From crates.io. Symphony's change: a live backdrop blur.

- `src/backdrop.rs` and `src/backdrop.wgsl` (new): `BackdropBlur` is a
  paint-callback marker. `backdrop_texture_id()` is the blurred frame as
  an egui texture. The blur downsamples to a quarter, then runs a 13-tap
  Gaussian horizontally and vertically.
- `src/winit.rs`: the surface is configured with `COPY_SRC` where the
  platform allows it. A frame containing markers is drawn in segments: at
  each marker the pass ends, the frame so far is copied and blurred, and
  drawing resumes. Without markers it is one pass, as before.
- `src/renderer.rs`: `Renderer::render_range` draws part of the frame
  against the buffers uploaded for all of it; `update_buffers` skips the
  marker without warning.
- `src/lib.rs` and `src/winit.rs`: timing for performance runs, active
  only with `SYMPHONY_PERF=1`. They time the paint stages (upload, wait
  for drawable, record, submit, present) and the gaps around paint, and
  log slow paints with their biggest mesh.

The app side is `crates/symphony-app/src/backdrop.rs`.
