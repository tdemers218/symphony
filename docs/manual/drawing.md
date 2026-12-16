# Drawing

Everything you draw in Symphony is vector: lines stay editable after you
draw them, and textured brushes are redrawn rather than stretched when you
move or scale a line.

You draw on the **current drawing** of the **selected layer** at the
playhead, in the Camera or Drawing view. If the frame is empty, drawing
creates a new drawing there.

## Drawing tools

Keys are Symphony profile [Harmony profile]. A dash means search for it
with `Tab`.

| Tool | Key | What it does |
| --- | --- | --- |
| Brush | `B` [`Alt+B`] | Pressure-sensitive lines, drawn as filled shapes. Vector or Textured Vector, or a pixel brush that paints pixels. |
| Pencil | – [`Alt+/`] | A centre line with a thickness, with round or flat tips. In the Brush button's variants. |
| Line | `L` [–] | A straight line in the Brush's style. Its flyout also draws an ellipse, a rectangle or a triangle. |
| Text | `T` [–] | Type text. It becomes vector letter shapes you can edit later. |
| Eraser | `E` [`Alt+E`] | Erases lines and paint. |
| Select | `S` [`Alt+S`] | Select, move, scale, rotate and cut artwork. |
| Line Editor | `N` [–] | Push, smooth, thicken or thin lines with a soft brush. |
| Guides | `Shift+G` [–] | Perspective guides and grids: drag their points; lines follow them. See [Guides](#guides). |
| Paint, Close Gap, Dropper | see [Colour and paint](colour.md) | |
| Transform | `X` [`Shift+T`] | Move layers and pegs; see [Keys, pegs and the camera](animating.md). |
| Hand, Zoom | `H`, `Z` [–, `Alt+Z`] | Pan and zoom. Hold `Space` to pan with any tool. |

The pen's eraser end erases with any tool.

**Use a tool for a moment** (Symphony profile): a tool key picks its tool
as soon as you press it. Tap it and the tool stays. Hold it for a moment,
or draw while it's down, and letting go puts back the tool you had: hold
`E`, erase, let go, and you're drawing again. A stroke you're still drawing
when you let go finishes first, and if you pick another tool while holding,
that one stays.

While you hold a tool's key over the Drawing or Camera view, the scroll
wheel sizes that tool: hold `B` and scroll for the brush size, hold `E`
and scroll for the eraser's. Dragging still draws or erases. Hold `Z` and
the wheel zooms; hold `H` and it turns the view. The Zoom tool also zooms
when you drag with it (right or up zooms in).

## Brush

**Tool Properties** for the Brush:

- **Vector / Textured Vector / Pixel.** Vector is a solid line. Textured
  Vector adds a tip, paper grain, spacing, flow and opacity, and stays a
  vector line you can reshape. **Pixel** paints with the same textured
  brushes, but into the drawing's pixels; see [Pixel brushes](#pixel-brushes).
- **Maximum size** and **Minimum size.** Pen pressure moves between the
  two. Set them equal for a line that ignores pressure.
- **Smoothing** filters small wobbles in the path.
- **Stabilization** (**Off**, **Light**, **Strong**) lets the pen lead and
  the line follow, for long steady curves.
- **Preserve sharp turns** uses less smoothing where the pen changes
  direction sharply.
- **Presets.** Save the current settings as a preset, and import or
  export preset files (`.symphonypresets`). Brush packs from other apps
  import too; see [Import and export](import-export.md#brushes).

Textured Vector adds: **Spacing**, **Flow** (below 1, each stamp lays down
a little and overlaps build up), **Hardness**, **Pressure fades
opacity**, **Tip angle**, **Turn tip with the stroke** and **Paper grain
scale**.

`+` and `-` change the brush size while the pointer is over the canvas
(Symphony profile). You can also hold `B` and turn the scroll wheel, or
hold `R` (radius) and scroll or, with a pen, drag right or up; `M` does
the same for smoothing. Other letters change the colour and the frame the
same way: see [Hold a letter and scroll](shortcuts.md#hold-a-letter-and-scroll).

### Make a brush

Start with a brush you like. Press `Tab` and choose **New brush from
current settings**, or click **+** beside Presets. Your original stays
in the list. In **More**, choose **Rename preset**, **Update preset** to
keep changes or **Revert to saved** to discard your adjustments.

Click the preview at the top of Tool Properties and drag to test a mark.
Adjust the tip or size to see that path redrawn. A new drag replaces the
test. **Clear** returns to the sample and **Done** collapses the pad.
The pad shows the brush footprint. Try Smear on painted pixels in the
drawing to see pickup. The pad leaves the drawing and Undo untouched.

For a Textured Vector or Pixel brush, expand **Texture**. Choose a **Tip
image** with a transparent background, or draw a dark mark on white.
**Grain image** tiles a second image inside the tip. Light areas lay down
more paint. PNG and JPEG images up to 4096 pixels per side work. Try
**Stamp variation** to scatter dabs, vary their size or rotate each one.
Custom images live in your local brush library. The preset exchange file
stores references, so keep the source images when moving computers.

### Lasso Fill

Open the Brush variants or search for **Lasso Fill**. Trace a silhouette.
The area fills in the current colour as you draw, including guide copies.
Loop inside a filled area to leave a hole. Crossing the edge again
returns to solid colour. Lift to keep the shapes together in one undo step. Choose **Return to Brush** to resume painting.

### Airbrush, watercolour and Smear

Choose **Pixel** on the Brush button, then pick **Airbrush**, **Watercolour
Wash**, **Watercolour Bloom** or **Smear** in Tool Properties under **Presets**.
Search by name with `Tab` to go straight to any brush.
These brushes paint pixels. They use the current colour and its opacity,
except Smear, which moves existing pixel paint.

- **Airbrush** builds up a soft spray, even when the pen stays still.
  Lower Flow for a gentler build-up.
- **Watercolour Wash** spreads pigment within the wet stroke. **Watercolour
  Bloom** concentrates more pigment near its rim. Increase **Water** for
  more diffusion and a lighter centre. The wash settles when you lift.
- **Smear** pulls paint along the path. Adjust **Pickup** to control how
  strongly the brush carries pixels. A guide shows the path while dragging.
  Lift to see the result. Vector lines and imported pictures stay intact.

## Pencil

The Pencil draws a centre line with a thickness, like Harmony's Pencil.
Choose it from the Brush button's variants. **Start tip** and **End tip**
are **Round** or **Flat**.

A **thickness stencil** fixes the thickness along a line regardless of
pressure. Select a pencil line you like and choose **New thickness
stencil** to save its thickness as a Pencil preset. **Remove thickness
stencil** goes back to pressure.

## Line

Drag to draw a straight line in the current Brush style.

- Hold `Shift` while dragging to snap the angle to 22.5° steps.
- Hold `Alt` while dragging to bend the line into a curve between its
  ends.

### Shapes

Press and hold the Line button (or click the small corner arrow) to pick
**Ellipse**, **Rectangle** or **Triangle** instead. Tool Properties has the
same choice. Search finds them too: type "circle", "square" or "triangle".

- Drag from one corner to the opposite one. The shape is one closed line
  in the current Brush style, so the Paint tool can fill it.
- Hold `Shift` for an even shape: a circle, a square, or a triangle with
  equal sides.
- Hold `Alt` to draw from the centre out.
- A triangle's point is at the top.

## Text

Click to place text and type. `Ctrl+Enter` finishes, `Escape` cancels.
Click existing text on the drawing to change its wording or typography.
Filter fonts by name in **Tool Properties**. Bundled fonts: Bebas Neue,
Fraunces, Josefin Sans, Patrick Hand, Space Grotesk and Space Mono.

### Pixel brushes

Pick **Pixel** at the top of the Brush's Tool Properties (or from the
Brush button's variants). It uses the textured presets, including brushes
imported from other apps, with their tip, grain, spacing, flow and
pressure. Each stroke is painted into the drawing's pixels once you lift
the pen, so strokes blend into each other like paint instead of staying
separate lines.

- Pixel paint sits above an imported picture and below the drawing's
  lines and colour zones, so you can paint under clean vector lines.
- The **Eraser** erases pixel paint as well as lines.
- Paint is kept at twice the stage's resolution and saved with the
  project. Every stroke can be undone.
- Pixels take their colour when you paint them. Changing a swatch later
  doesn't recolour them, as with Harmony's bitmap art.
- Not yet: selecting and moving painted pixels, filling with the Paint
  tool on pixels, and blend modes per stroke.

### Pixel art

With **Pixel** picked, turn on **Pixel art** under the Brush's Kind. The
Pixel brush then lays whole pixels with hard edges on a grid, for
sprites and pixel animation. It's a setting of the scene, so every
drawing in it shares the grid.

- **Pixel size**: how many stage pixels one art pixel covers. **Art
  size** shows what that makes: a 1920 × 1080 scene at size 6 is 320 ×
  180 pixels. Exports stay full size, with sharp pixels.
- The Brush's size is the line's width in pixels.
- **Pixel perfect**: one-pixel lines lose the doubled pixel at each
  corner, as pixel artists draw them.
- The **Eraser** clears whole pixels.
- Zoomed in far enough, a grid shows the pixels. Pixel art is shown and
  exported without smoothing.
- Undo takes back a whole stroke, as with any pixel brush.

## Eraser

The Eraser removes the lines and paint it passes over, on the current art
layer, and any pixel paint under it. Pen pressure sets the size between **Minimum** and **Maximum
size**.

- **Tip style** (**Round** or **Flat**) shapes the cut end of a pencil
  line. Brush lines and paint lose exactly the eraser's shape.
- **Apply to all art layers** erases Line Art, Colour Art, Overlay and
  Underlay together.
- **Erase all layers** erases through every visible, unlocked layer under the
  eraser.
- **Erase all frames** erases the same place in every drawing of the
  layer.

## Select

You can select and copy locked artwork. Unlock its layer before moving,
cutting, recolouring, deleting or pasting artwork there.

With **Select**:

- Click a line to select it. `Shift` adds to the selection; `Control`
  subtracts (the Control key on a Mac too).
- **Lasso**: drag on empty space to draw a freehand boundary. Or click to
  place straight anchors, drag an anchor to curve it, and click the first
  anchor or press `Enter` to close it.
- **Marquee**: drag a rectangle. Hold `Alt` to use the other mode for one
  selection.
- Drag the selection to move it. Corner handles scale it; just outside a
  corner rotates it. **Easy drag** lets you drag from anywhere inside the
  box.
- `Backspace` or `Delete` deletes the selected lines. **Flip horizontal** and **Flip
  vertical** are in Tool Properties and the **Edit** menu.
- `F` paints the selected lines, and the areas they close, with the
  current colour.
- **Reduce stroke points** (Tool Properties or search) simplifies the
  selected lines. Raise **Tolerance** for fewer points.

**Cutter** (`C` in the Symphony profile): draw a boundary to split the
artwork along it and select the pieces inside. The traced outline stays
visible while you move them.

## Line Editor

Drag over lines to reshape them with a soft brush. Set **Radius** and
**Strength**.

| Mode | Does |
| --- | --- |
| Push | Moves the line under the brush. |
| Smooth | Evens out the **Path**, or the **Pressure** along it. |
| Thicken / Thin | Changes the local width without moving the line. |

`Shift`-drag paints over points to select them; then dragging moves only
those points. **Show selected points** (`I` in the Symphony profile)
shows them. **Clear point selection** deselects them.

## Art layers

Each drawing has separate art layers, so lines and colour stay apart:

| Art layer | Use |
| --- | --- |
| Line Art | Ink lines. |
| Colour Art | Colour fills under the lines. |
| Overlay, Underlay | Extra layers above and below, turned on in **Preferences → Drawing → Support Overlay and Underlay Arts**. |
| Sketch | Rough drawing under everything. It shows faintly while you ink and colour, and stays out of exports unless you tick **Include Sketch**. |

Choose the art layer with the buttons in the canvas toolbar.
`Shift+L` [`L`] switches between Line Art and Colour Art. **Drawing →
Create Colour Art from Line Art** (`*` in the Harmony profile) copies
the lines as invisible strokes if you need independent boundaries. The
bucket reads Line Art directly. For freehand paint see
[Colour inside lines](colour.md#colour-inside-lines). **Preview All Art Layers** (`V`
[`P`]) shows the other art layers as reference.

## Onion skin

`O` [`Alt+O`] turns the onion skin on. The onion-skin button in the
canvas toolbar sets how many **Previous drawings** and **Next drawings**
to show. Set either count to zero to hide that side. Their colours are in **Preferences → Canvas**.

- **Light table** (Drawing view) shows the other layers' drawings
  faintly.
- **Align onion skins** lets you move or rotate the previous or next
  ghosts, to compare poses that moved across the screen. If only the next
  drawing is available, alignment starts there. Drag to move,
  `Shift`-drag to rotate, `Enter` or **Done** to finish, `Escape` to
  cancel. **Reset alignment** puts them back. Alignment changes only the
  ghosts, never the drawings.

## Guides

Guides help you draw straight and in perspective: a ruler, lines that
run to vanishing points, grids, and curved guides for pans and fisheye
shots. Pick the
**Guides** tool in the Tools toolbar (`Shift+G` in the Symphony profile,
or search "guide"). Its settings are in Tool Properties.

**Add a guide**: with none yet, Tool Properties shows every type to pick
from. After that, `+` beside **Scene guides** adds another, **Type**
changes the one you're editing, and search finds them ("Add two-point
guide"):

| Guide | For |
| --- | --- |
| Ruler | A straight edge at any angle: lines run along it or parallel to it. Marks along it, every fifth longer. |
| One point | Depth runs to one point: a corridor, a road, a room seen square on. |
| Two points | A corner toward you: buildings and furniture turned at an angle. |
| Three points | Looking up or down: verticals run to a third point. |
| Square grid | Lines along and square to the horizon. |
| Isometric | Three directions with no vanishing point: game art and long pans. 30° or 2:1 game angle. |
| Horizontal pan | Horizontal lines curve: a background to pan across. |
| Vertical pan | Vertical lines curve: a background to pan up or down. |
| Fisheye | Every line curves around the middle, as through a fisheye lens. |
| 360° loop | A full turn of a background: horizontal lines are waves, with vanishing points a quarter turn apart. Lines across the seam carry on at the other end. |
| Symmetry | Lines are mirrored across, down, both ways (quarters), or turned around a centre (a kaleidoscope). |
| Pattern | Lines repeat on a tile, so it joins with itself on every side: grid, half drop or brick. |

A scene can have several guides, listed under **Scene guides**: `+` adds
one, `−` removes the one you're editing, the eye shows or hides each, and
clicking a name edits it. Guides are saved with the
scene, and every change undoes.

### Line a guide up

With the Guides tool, drag on the canvas:

- **A square point**: a vanishing point. It slides along the horizon, so
  the horizon never tilts by accident.
- **The middle square**: moves the whole guide.
- **The horizon**: moves it up or down.
- **The round handle** on the horizon: turns it. It settles on level as
  it passes, `Shift` turns in 15° steps, and `Esc` during any drag puts
  the guide back. **Level the horizon** in
  Tool Properties straightens it.
- **Round points** on a pan or fisheye: how much the lines bend. On a
  grid: the cell size. On a ruler: the spacing of its marks. On a
  pattern: the tile's corner. On a 360° loop: a quarter turn.
- **An arrow at the canvas's edge** stands for a point beyond it. Drag the
  arrow to move that point, without zooming out to find it.

**Find a point from lines** (one, two and three points) lines a guide
up with a sketch or a photo: click it in Tool Properties, then drag
along two edges in your drawing that run toward the same vanishing
point, such as the top and bottom of a window. The nearest point moves
to where they meet, the horizon follows it, and one undo puts it back.
`Esc` stops.

**Lock points** keeps a stray click from moving a guide.

### Perspective that matches the Camera

Two- and three-point guides can keep **Square corners**:
moving one point swings the others, so a box stays square for the
Camera's lens, and changing the lens moves the points. With it off,
Tool Properties shows which lens the points you placed describe (such as
"35 mm (54°)"), and **Use this lens on the Camera** sets the Camera to
it.

The **Camera lens** section in the Guides tool's properties has the
Camera's lens, focal length and field of view, the same settings as the
Camera node. The lens bends the picture after you draw, so draw straight
lines on straight guides.

### Guides that copy your lines

**Symmetry**, **Pattern** and **360° loop** copy each line you draw with
the Brush, Pencil or Line tool while they're shown. The copies show as
you draw, and the line and its copies undo in one step. The **Eraser**
erases the copies too, and the **Paint** tool fills them, one undo step
with its fill. **Copy lines**
in the guide's settings turns copying off and keeps the guide.

- **Symmetry**: **Mirror** picks **Across** (left to right), **Down**,
  **Quarters** or **Around**. Around turns the line **Copies** times
  around the centre; **Mirror each copy** makes a kaleidoscope. Drag the
  middle square to move the centre and the round handle to turn it.
- **Pattern**: draw in the strong tile, and the line repeats on every
  tile. Lines that cross the tile's edge come back in on the other side,
  so the tile joins. Set the **Tile width** and **Tile height**, or drag
  the round handle at its corner. **Repeat** lines tiles up in a
  **Grid**, a **Half drop** or like **Brick**. **Fill the stage** copies
  across the whole stage; off, only the tiles around, enough to make it
  join.
- **360° loop**: **Full turn** is how wide 360° is (or drag the round
  handle a quarter turn along). The strong upright lines are the seams.
  Draw past one and the line carries on a full turn away, so panning the
  Camera one full turn lands on the same picture and the background
  loops.

Symmetry and a pattern work together: each mirrored copy repeats on
every tile.

### Draw along a guide

With **Snap lines to guides** on (in the Guides tool's properties, or
search "Snap lines to guides"), lines from the **Brush**, **Pencil** and
**Line** tools follow the guide direction closest to the way they start:
toward a vanishing point, along the horizon, upright, or around a
curve. Faint dashed lines through the pointer show the directions on
offer. To pick one yourself, as in Harmony, press `←` or `→`: the
picked direction turns bold and every line follows it. Pressing past the
last goes back to the closest. Turn it off, or search "Draw freely over guides", to draw freely
over them. **Show guides** shows or hides them all (search "Hide
guides").

**Centre lines** (Across and Down) mark the stage's middle.

## Drawing preferences

In **Edit → Preferences → Drawing**:

- **Stroke detail**: how many of the pen's points a line keeps. Lines are
  always smooth curves; lower detail makes them lighter and steadier.
- **Pen pressure response**: lower makes light strokes heavier; 1.0 is
  linear.
- **Brush size cursor**: shows the brush size as a circle.
- **Brush size follows zoom**: on, a brush is the same size on screen at
  any zoom. Off (the default), sizes belong to the drawing, as in
  Harmony.
