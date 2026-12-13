# Coming from Harmony

Symphony follows Harmony's way of working, so most of what you know
carries over: the Camera, Drawing, Timeline, Xsheet and Node views; Line
Art and Colour Art; palettes where colours are linked by ID; the four
Paint modes and Close Gap; pegs, drawing substitution, and workspaces
that save their layout.

Symphony is built from Harmony 27's public documentation and isn't
affiliated with Toon Boom. It doesn't read or write Harmony's database.

## Pick the Harmony profile

**Edit → Preferences → Workflow and shortcuts → Harmony** gives you
Harmony 27's default shortcuts: `Alt+B` Brush, `Alt+E` Eraser, `Alt+O`
onion skin, `+` and `-` for exposure, `[` and `]` to substitute drawings,
`F` and `G` for the previous and next drawing, `K` to set a key, and so
on. Actions Harmony has no shortcut for are left free; use Search (`Tab`)
for them. The full list is in [Keyboard shortcuts](shortcuts.md).

## What the Symphony profile changes

If you'd like to try the Symphony profile, these are all the differences:

| Area | Harmony profile | Symphony profile |
| --- | --- | --- |
| Redo on a Mac | `Ctrl+Shift+Z`, as Harmony documents it | `Cmd+Shift+Z`, like other Mac apps (both profiles accept it) |
| Tool keys | Harmony's | `S` Select, `B` Brush, `E` Eraser, `L` Line, `T` Text, `P` Paint, `C` Cutter, `G` Close Gap, `D` Dropper, `N` Line Editor, `X` Transform, `H` Hand, `Z` Zoom, over Drawing and Camera |
| Zoom | Harmony's | `1` zooms in and `2` zooms out in Drawing, Camera and Node |
| `+` and `-` | Exposure | Brush size over Drawing and Camera; exposure over Timeline and Xsheet |
| Drawing and Camera | Harmony's | `Shift+P` Repaint, `U` Unpaint, `Y` Paint Unpainted, `O` onion skin, `M` mirror, `I` show selected points, `V` preview art layers, `Shift+R` render effects (Camera) |
| Timeline and Xsheet | Harmony's | `A` auto-key, `C` clone, `D` duplicate, `I` insert in-between, `K` set key, `Shift+K` delete key, `L` add layer, `N` new drawing frame, `V` layer visibility |
| Node view | Menus and Search | `A` arrange, `P` properties, `R` reset view, `V` render preview |
| Smart Charts | Search and the point bar | `Shift+B`, `Shift+H`, `[`, `]`, arrows, `Escape` while a chart is edited |

In the Symphony profile the same letter does different things depending
on the view under the pointer.

## Different names

| Harmony | Symphony |
| --- | --- |
| Layer Properties | **Node Properties** (one view for layers and nodes) |
| Animate mode | **Auto-key** |
| Display node | **Camera** node in the Node view |
| Toggle Full Screen | **Maximise view** (same `Ctrl+F`) |
| Shift and Trace | **Align onion skins**: move or rotate the onion-skin ghosts to trace over them |
| Contour Editor, Pencil Editor, Smooth Editor | **Line Editor** (`N`): select points and move them, or push, smooth, thicken and thin lines with a soft brush |

## Different places

The menu bar has Harmony's menus in Harmony's order. A few commands sit
in another menu, so that each menu holds one kind of thing (see
[Menus](workspace.md#menus)). Search finds them by their Harmony names
and shows where they are.

| Harmony | Symphony |
| --- | --- |
| Edit → Clone: Drawings Only | **Drawing → Clone Drawing**, with the other ways to make a drawing |
| Insert → Keyframe | **Animation → Set Keyframe**, beside Delete Keyframe |
| Animation → Cell → Increase or Decrease Exposure | **Animation → Increase exposure** and **Decrease exposure** |
| Scene → Frame → Add Frames After Selection | **Scene → Insert in-betweens** |
| Separate import commands for each kind of file | One **File → Import…** for every kind, Harmony `.xstage` scenes included |

## Only in Symphony

- **Search** (`Tab`) for every action, node, layer, colour and preset,
  with remappable shortcuts.
- **Smart Charts**: timing charts on the canvas that artwork follows. See
  [Smart Charts](smart-charts.md).
- A **Sketch** art layer under the others, left out of exports.
- **Line Editor** modes to push, smooth, thicken and thin lines.
- **Cutter**: split artwork along a lasso.
- **Onion-skin alignment**, to compare poses that moved.
- **Insert in-betweens** across the whole scene, moving keys and
  exposures together.
- **Bookmarks** on the Timeline.
- A separate **movie frame rate** on export, and exports that resume.
- **Brush import** from Photoshop, Krita, MyPaint, Procreate, Clip Studio
  and GIMP.
- **Points** mode for Mesh Warp, which bends artwork as rigidly as it can.
- **Pixel brushes** in any drawing, under its vector lines. Harmony keeps
  bitmap art on separate bitmap layers.
- **Smart rigs**: Locked anchors that keep feet planted, Aim targets,
  two-bone smart joints and stretchy bones. See [Rigs](rigging.md).
- **Motions on pegs**: Shake, Orbit, Bounce with squash, Pendulum, Spin, Spring
  follow-through, Follow, Look at and your own written in code, keyable
  and combined, and **Bake to keys**. See
  [Motions](animating.md#motions).
- **Code nodes**: write your own effect in a GLSL-like language, with
  keyable settings, a panel laid out by its comments and handles on the
  picture. See
  [Code nodes](nodes.md#code-nodes).
- **Extra tools**: find, install and share node groups and code nodes
  published on GitHub. See [Extra tools](workspace.md#extra-tools).
- The **Colour Lab** (light a colour to find its shades and blend
  recipes) and **dynamic colours** that change as you paint. See
  [Colour](colour.md#colour-lab).
- **Draw from a tablet or phone** over your own network, with the pen's
  pressure, into the open scene, and **phones and tablets as extra
  panels**: brushes,
  colours, playback and search. See
  [Phones and tablets](workspace.md#phones-and-tablets).
- **Time-lapse**: replay and export how a scene was made. See
  [Time-lapse](projects.md#time-lapse).
- A **Reference board** saved with the scene. See
  [Reference board](workspace.md#reference-board).
- Stylize and distort filters Harmony doesn't have, such as Halftone,
  Outline, Gradient Map, Kaleidoscope and Wave, marked *(Symphony)* in
  [Node view and effects](nodes.md).
- A **No AI used** record in every scene, for clients and festivals that
  ask. See [AI in Symphony](../AI-POLICY.md).

## Not in Symphony yet

These Harmony features are **Planned**:

- The Ink tool, gradient and texture swatches, palette lists.
- Curve, Envelope and other deformers; multi-bone weights.
- Drawing templates and the Library.
- Most effect nodes, and the Write node's full output options.
- Full `.xstage` conversion (artwork, palettes, rigs, effects). Today
  only the scene structure comes in; see
  [Harmony scenes](import-export.md#harmony-scenes).
- Scripting. (Custom effects can be written as
  [code nodes](nodes.md#code-nodes) already.)
- Harmony Server-style shared databases (last, and optional).

See [Planned features](planned.md) for the full list.
