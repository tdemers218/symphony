# Guides, grids and perspective

**Asked (Tristan, 2026-12-16):** move guides to the Tools toolbar with
their settings in Tool Properties; make every vanishing point movable so
the grid lines up easily; put the Camera settings that change
perspective in the same place; take the best of what other programs do,
and avoid what people dislike about them.

## What others do (researched 2026-12-16)

| Program | Kinds | How you set it up | Liked | Disliked |
| --- | --- | --- | --- | --- |
| Harmony 27 (Guides view) | Ruler, square grid, isometric, 1/2/3-point (bird's eye, worm's eye, horizontal and vertical pan), 4-point continuous, 4-point vertical pan, 5-point fisheye; symmetry | A list of guides saved with the scene; drag points, drag the horizon to turn it; Lock Guides; Align with Guide; ←/→ pick an axis; Alt freezes the lines; undoable | The widest set of curvilinear guides; dashed lines through the cursor; a list you keep with the scene | Needs a separate view; shows only with drawing tools |
| Clip Studio Paint | 1/2/3-point, fisheye; grids on three planes | Ruler tool or Layer menu; guide-line handles to match a sketch; Fix eye level; Horizontalize eye level; snap toggle per vanishing point; 3D model sets the ruler | The best-known snapping ruler; aligning to lines in a sketch | Can't be set from a lens; grid sometimes doesn't show |
| Krita | Vanishing point, perspective grid, 2-point, fisheye point, curvilinear (combine into 4/5/6 point), rulers, ellipses, curves | Assistant tool, any number on the canvas; modifier keys move a point along the horizon, turn the grid with it, or spread both points (field of view) | Free; combinations; centre-of-vision notch on 2-point | The snap toggle is hard to find; setting up takes longer; no ruler along the horizon in 2-point |
| Procreate | 2D grid, isometric, 1/2/3-point, symmetry | Tap to place up to three points; Assisted Drawing | Quick | Assisted Drawing is per layer; three points at most; no fisheye; no lens |
| Sketchbook Pro | 1/2/3-point, fisheye (desktop) | Lock/unlock points; snapping on by default | Simple | Moving a point can tilt the horizon with no way to level it |
| Infinite Painter | 1/2/3-point, curvilinear (5-point) | Drag points | Curvilinear grid | No numbers; placed only by eye |
| Concepts | 1/2/3-point; 5 grids | Hold a point to edit; Snap (on the grid) vs Align (in its directions) | The Snap/Align distinction | — |
| Fresco | Perspective grid | — | — | Off-screen points can't be reached past minimum zoom; panning while editing moves the grid |
| Illustrator | 1/2/3-plane vector grid | Widget | Objects reshape onto the planes | Appears uninvited; "how do I turn it off" is its top question |
| fSpy, Perspective Plotter | — | Draw two lines along each set of parallels in a photo; it solves the camera | Matches a photo's camera exactly | 3D only |

A comparison of eleven drawing apps (perspectivegrids.com, Sept 2026)
notes that **no drawing app sets its perspective from a lens**, and that
a ruler only helps if strokes snap to it.

## The best of them, for Symphony

1. **A tool, not a view.** The Guides tool (a ruler icon) in the Tools
   toolbar (`Shift+G`, Symphony profile); every setting in Tool
   Properties (D3.25), nothing in the Camera toolbar (Tristan,
   2026-12-16). Guides show with any tool. Show and snap are in the
   tool's properties and in search, so snapping stays easy to turn off
   (Krita's most-missed setting). *Done.*
2. **Every point movable, safely.** Side points slide along the horizon
   (a horizon never tilts by accident); the horizon drags up and down;
   a round handle turns it, settling on level, `Shift` for 15° steps;
   **Level the horizon**. Points off the canvas show as arrows at its
   edge that drag the point (Fresco's complaint). **Lock points**.
   *Done.*
3. **Perspective from the lens** (only Symphony). Two- and three-point
   guides keep square corners for the Camera's lens: one point swings the
   other, and a lens change moves them. Or place the points freely and
   see the lens they describe, with **Use this lens on the Camera**. The
   Camera's lens, focal length and field of view sit in the tool's
   properties. Guides live in the Camera frame's units, so they stay on
   the picture at any field of view. *Done.*
4. **Many guides, saved with the scene**, each shown or hidden, all
   undoable (Harmony). Snapping uses every shown guide, so guides combine
   as in Krita. *Done.*
5. **Snap by direction** (Harmony, Clip Studio): Brush, Pencil and Line
   follow the closest direction once a line has moved 10 px: to a
   vanishing point, along or square to the horizon, or around a curve.
   Dashed lines through the pointer show the directions. *Done.*
6. **Nine kinds**, all in view when a scene has none, and a **Type**
   switch for the current one: ruler, one, two and three points (looking
   down or up), square grid, isometric (30° or 2:1 game), horizontal pan,
   vertical pan, fisheye. *Done.*
7. **Guides that copy lines** (Tristan, 2026-12-16): Symmetry (across,
   down, quarters, around with a kaleidoscope option; Harmony's
   symmetry guides, Procreate's and Krita's radial), Pattern (a tile in
   a grid, half drop or brick, filling the stage or just its neighbours
   so it joins; Krita's wrap-around mode as a guide), and a 360° loop
   (Harmony's 4-point continuous: horizontal lines are cosine waves a
   turn long) whose seam carries lines a full turn on, so a looping
   background joins. Copies show while drawing and undo with the line;
   symmetry and pattern combine. *Done.*

## Next

- Done 2026-12-16: Harmony's ←/→ pick the axis; the Eraser and Paint
  follow copying guides; **Find a point from lines** (Clip Studio's
  guide lines): two sketched edges place the nearest vanishing point.
- Solve the lens from a photo's edges (fSpy), three pairs at once.
- A key to freeze the lines through the pointer (Harmony's Alt; Alt
  bends the Line tool here, so it needs another key).
- A curve guide. Eraser and Paint following symmetry. Showing a
  pattern's tile repeated as a live preview of other layers too.
- Floor and wall grids in perspective, with square cells for the lens.
- Guides that follow the Camera when it pans and tilts over a long
  background.

## Pixel art

*Started 2026-12-16:* **Pixel art** under the Pixel brush (a scene
setting, `Settings::pixel_art`): hard-edged whole pixels of a chosen
size on a grid, brush size in pixels, **Pixel perfect** lines, an
eraser that clears whole pixels, a grid at high zoom, and sharp sampling
on the canvas and in exports, so a scene at full size is the scaled-up
pixel art. Still to do from the list below: whole-pixel transforms, the
Paint tool on pixels, small-canvas presets, and an export at the art's
own size.

The first notes:

Pixel brushes today paint high-resolution textured pixels; pixel art
needs its own options. Where each belongs, by D3 and D6.10:

- **Brush Tool Properties, Pixel:** a **Pixel art** switch that paints
  whole pixels with hard edges (no anti-aliasing), sizes in whole
  pixels, and **Pixel perfect** lines that drop the doubled corner pixels
  of a freehand line (Aseprite, Pixaki).
- **Scene settings / new scene presets:** small canvas sizes (320×180,
  480×270, 640×360).
- **View:** a pixel grid that appears at high zoom; the canvas shown with
  sharp pixels.
- **Export:** scale up by whole numbers with sharp pixels (nearest
  neighbour), so a 320×180 scene exports at 1920×1080 without blur.
- **Transform:** move and rotate pixel art by whole pixels.
- **Guides:** the 2:1 isometric angle is already in the Isometric guide.
