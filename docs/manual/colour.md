# Colour and paint

Colours in Symphony come from the scene's **palette**. A line or fill
remembers which swatch it was painted with, not just the colour. Edit the
swatch and everything painted with it changes, in every drawing.

## The palette

The **Colour** view shows the scene's swatches, as a **List** (a chip and
a name per colour) or as **Swatches** (a grid of squares, the name when you
hover). The switch is at the top right of the view, and Symphony remembers
your choice.

- In the list, click a row to make that colour the current colour.
  Double-click its name to rename it. Click the chip to open the colour
  editor.
- In the grid, click a square to make it the current colour, and
  double-click it to open the picker. The current colour has a ring
  around it.
- A see-through colour shows a checkerboard behind it, so a 40% swatch
  looks 40%.
- The **+** and **−** buttons add a colour and remove the current one.
  Removing a colour that's in use asks which colour its strokes and fills
  should take instead.
- Right-click a colour to **Rename** it, **Move up** or **Move down**,
  or **Protect Colour**. A red bar marks a protected colour.

## The colour editor

Changes apply as you make them, to everything painted with the swatch.
The editor opens from a colour's chip. When the **Colour** view has room
(wide, or tall), the editor sits in the view itself, for the current
colour, and the chips just pick colours.

Four layouts, from the switch at the top:

- **Wheel** (the default): drag the ring to choose the hue, and the square
  inside it for saturation (left to right) and brightness (bottom to
  top).
- **Square**: a larger square with the hue bar beside it.
- **Value**: every colour your screen can show at one lightness, with a
  **lightness bar** underneath (black on the left). Grey is in the
  middle, hue goes round it and colour gets stronger outwards. The shape
  follows what those colours really make, so it changes as you move the
  bar: light lightness reaches far towards yellow and green, dark towards
  blue and violet. Its corners are rounded off, but nothing is lost: each
  hue's colours are spread out to the soft edge, which is still that
  hue's most vivid colour. Keep the bar where it is and move across the
  shape to find another colour just as light or dark.
- **Perceptual**: **Lightness** (up) and **Chroma** (across) for one hue,
  in the OKLCH colour model, with a hue bar underneath. Making a colour
  lighter or darker keeps its hue. The plane is fitted to its hue, so the
  hue's most vivid colour always reaches the right edge, and its edge is
  softened the same way as Value's. Clicking past the edge picks the edge.

Under the picker:

- The split chip shows the new colour on the left and the colour you
  started with on the right. Click the right half to go back.
- The hex field shows the colour as `#RRGGBB`. Type or paste one;
  `#rgb` works too.
- The dropper button picks a colour from anywhere in the window: click
  it, then click a pixel. `Escape` cancels.
- **Opacity** is the paint's own transparency.
- The row of small chips is your recent colours. Click one to use it.

Then the sections, which fold. In a narrow popup they start folded, so
the editor stays short; where there's room they start open, beside the
picker when the editor is wide. Symphony remembers which ones you open.

- **Numbers**: **HSB**, **RGB** or **LCH** (OKLCH) sliders, with exact
  values to type.
- **Goes with**: colours that work with this one, a set per row:
  **Shadow and highlight** (darker and a little cooler, lighter and a
  little warmer, the usual way to shade a character colour), **Values**
  of the same hue, **Complementary**, **Analogous**, **Split
  complementary**, **Triadic**, **Square**, and **Muted** versions for
  backgrounds. Turning the hue keeps the lightness, so each set's colours
  are as light as yours. Click a chip to use it, or **+** to add the
  whole set to the palette in one step. The sets stay those of the colour
  you came with while you try them. A grey has no hue, so it only gets
  its shading and values.
- **Colour Lab**: the colour lit on a shape, as in the
  [Colour Lab](#colour-lab). Click or drag on the shape to take that
  shade: its shadow, its lit side, a highlight. The shape stays lit with
  the colour you started from, so you can try shade after shade. Pick the
  shape from the menu under it; **Open Colour Lab…** opens the full Lab
  on this colour.
- **Preview with a blend mode** shows the paint over white, mid grey or
  near black, with a layer **Blend** mode, at the colour's opacity. It
  uses the same maths as the render.
- **Dynamic colour** (palette colours only): see
  [Dynamic colour](#dynamic-colour).

Symphony remembers the layout and the slider type you used last.

### Quick colour picker

Press `Q` (Symphony profile) to pick a **new colour** without going to the
Colour view. The picker opens at the pointer, starting from the current
colour, with the pointer already on the colour's marker, so a small drag
gives a nearby shade.

As soon as you change the colour, Symphony adds it to the palette as a
new swatch and makes it current; further changes adjust that new swatch.
The colour you started from, and everything painted with it, stays as it
was. Close without changing anything and nothing is added. The new
swatch is named after its hex value; rename it in the Colour view.

`Q` works like holding `Space` for the Hand:

- **Tap** `Q`: the picker stays open. Press `Q` again, press `Escape` or
  click outside to close it. The click that closes it doesn't draw.
- **Hold** `Q`, drag to pick, and let go: it closes when you release the
  key.

In the Harmony profile it has no shortcut: search (`Tab`) for "Colour
picker", or give it one.

### Three kinds of opacity

- **Colour opacity** (in the colour editor) belongs to the swatch. Every
  brush, and fills, paint it at that strength.
- **The brush's own strength** belongs to the brush: a Textured Vector
  brush's **Flow** and **Pressure fades opacity** in Tool Properties, and
  the opacity an imported brush brings with it.
- **Opacity** and **Blend Modes** nodes (see [Nodes](nodes.md)) apply to
  the whole layer, after everything in it is drawn.

They multiply: a brush at 50% with a colour at 50% paints at 25%.

To recolour a character, edit the swatch rather than repainting: every
line and fill linked to it updates together.

## Dynamic colour

A colour can change as you paint with it. Open a colour's editor (click
its chip in the Colour view) and, under **Dynamic colour**, choose
**Add…**. Each change you add has a switch, an **Amount** slider and a
remove button, and the four strokes at the top show what painting with it
will look like. Add several and they combine.

**Each stroke**

- **Hue per stroke**: every stroke a different hue, all exactly as light
  as each other.
- **Value per stroke**: every stroke lighter or darker, all the same hue.
- **Mix of colours**: every stroke one of a few colours (the colour
  itself is one of them). Add or change them with the chips; right-click
  a chip to remove it.
- **Natural variation**: a slight wobble in every stroke, like real
  paint.

**Along the stroke**

- **Hue along the stroke** and **Value along the stroke**: the colour
  drifts smoothly as the line goes on, keeping its value or its hue.
- **Gradient**: from this colour at the start of each line to another at
  its end.
- **Pressure**: pressing harder paints darker and richer.

**Where and how you paint**

- **Across the drawing**: lighter on the side the light comes from and
  darker on the other, as if lit. **Light from** sets the side (90° is
  straight up).
- **Patches**: soft patches by place. Lines painted over the same spot
  share its colour, like light through leaves.
- **Direction**: lines going one way take one tone and lines crossing
  them another, so cross-hatching shades itself. **Along** sets which way
  is which.
- **Tilt**: laying the pen on its side lightens the line.

**In motion**

- **Shine**: as the drawing's pegs turn it towards the light it gets
  lighter and paler, and darker turned away, like a shiny object
  catching the light. **Light from** sets where the light is.
- **Shimmer**: a new variation every few frames, so the paint seems
  alive, like boiling lines.

A dynamic colour's chip shows it: its lower right half holds a few of the
colours it makes. **Reroll** picks a different set of random colours. The same line always
gets the same colours, so reopening a scene, undoing or rendering never
changes them; a colour change in the palette still changes every line
that uses it. Paint fills take one colour per zone.

Not yet: textured brushes show one colour per line in the canvas (the
render colours them fully), and pixel brushes paint the plain colour.

## Colour Lab

The Colour Lab finds shading colours for a base colour by lighting it. Open
it with **Open Colour Lab…** in a colour editor's Colour Lab section, from **Windows**, or by
searching (`Tab`) for "Colour Lab". It opens as a floating window; dock it
like any view.

It shows your colour on a floor as a **Sphere**, **Cube**, **Cylinder**,
**Cone**, **Torus** or hanging **Cloth** in soft folds (pick it from the
shape menu), lit by:

- a **Main light** and an optional **Second light**, each with a colour
  and a strength. Drag the dot on the round dial to set where a light
  comes from, seen from above: you stand at the bottom of the dial, the
  middle is straight overhead, and the top edge is behind the object (a
  rim light). **Height** sets how high it is;
- **Sky light**, light from all around that fills the shadows;
- **Bounce**, light the floor throws back up onto the object, in the
  floor's colour;
- **Cast shadows** on the floor, and **Highlight** and **Gloss** for the
  shine.

**Reflection** sets the object's finish, from **Matte** (paint that only
catches the light) to **Chrome** (a polished metal). The more reflective
it is, the more it mirrors what's around it: the sky above the horizon,
the floor below, and the lights as small sharp highlights. It mirrors in
its own colour, so a grey object gives chrome, a yellow one gold and a red
one red metal, and every finish reflects more at its edges. Curved shapes
show it best; a cube's flat faces each mirror one plain part of the
scene. **Reset lights** leaves the object's finish as it is.

Once an object reflects at all, **Reflects** chooses what it mirrors:

- **Scene**: the Lab's own sky and floor.
- **Picture**: a 360° photo all around the object, the way real chrome
  mirrors the room it's in. Two come with Symphony, **Studio** (a photo
  studio with softboxes) and **Outdoors** (a field under an open sky).
  **Choose a picture…** uses your own: a 360° picture (twice as wide as it
  is tall) wraps all the way round, and any other photo wraps round
  stretched. `.hdr` and `.exr` files keep bright lights bright; `.png`,
  `.jpg`, `.webp` and `.tif` work too. Pictures are evened out to a
  common brightness, so a dark photo reflects as clearly as a bright one.
  **Turn** spins the picture around the object, to move its lights and
  horizon. If a picture can't be opened, the Lab says why and mirrors the
  scene instead.

The built-in pictures are CC0 photos from Poly Haven (see
**Help → Licences**).

**Smooth** shades gradually; **Cel** gives flat tones the way cel
animation paints them (**Tones** sets how many).

Click the picture to pick a colour. Over the picture the pointer is a
crosshair, and a small dot beside it shows the colour under the
crosshair. The picture is rendered at your screen's full sharpness: a
quick version shows first while you change settings, and the sharp one
follows a moment later. Then:

- **Add to palette** adds it as a flat colour, or
- paint it as a layer over the base colour: the list shows, for each
  blend mode that can make the colour, the colour to paint with at the
  **Opacity** you set. **Add** puts that colour in the palette. Modes
  that can't make it are listed underneath: Multiply only darkens and
  Screen only lightens, for example, and some need a higher opacity.

The recipes use the same blending as the render, so a Multiply layer
painted with the listed colour at that opacity gives the picked colour.

**Goes with** lists colours that work with the object's colour, as in
the colour editor. Click a chip to light that colour instead, or **+** to
add the set to the palette.

The Lab lays itself out for its space: the picture beside everything else
when wide (with the lights in a column of their own when very wide), one
column when not, and in a narrow panel the **Object**, **Lights** and
**Surroundings** settings start folded so picking stays in sight.

## Paint

The **Paint** tool fills closed areas with the current colour. Click a
line to recolour the line.

| Mode | Symphony | Harmony | Does |
| --- | --- | --- | --- |
| Paint | `P` | `Alt+I` | Fills an area, or recolours it if it's already painted. |
| Paint Unpainted | `Y` | `Alt+Y` | Fills only empty areas and leaves painted ones alone. |
| Repaint | `Shift+P` | `Alt+R` | Recolours only areas that are already painted. |
| Unpaint | `U` | `Alt+U` | Removes the colour from an area. |

Options in **Tool Properties**:

- **Keep new fills linked to lines**: new fills follow their lines when
  you move or reshape them with the Line Editor. If an edit opens the
  area, the fill keeps its last closed shape.
- **Respect protected colours** (`Shift+S`): painting leaves protected
  colours alone.

To paint on top of paint, draw a closed shape inside a painted area (a
shadow on a face) and paint inside it: it gets its own paint, over the
paint around it. Painting it again recolours only that shape.

On **Colour Art**, the bucket automatically uses **Line Art** in the same
drawing as a boundary, along with lines on Colour Art itself. It leaves
the ink alone. Linked fills follow edits to the original ink. There is no
need to copy lines first. See [Art layers](drawing.md#art-layers).

## Colour inside lines

Switch to **Colour Art**, choose **Brush** or **Pencil**, then enable
**Colour inside lines** in Tool Properties or search for it with `Tab`.
Start on the side you want to paint. The brush paints only the part of
its path connected to that starting point without crossing Line Art.
Sweep around the end of an open line to colour the other side, or lift
the pen and start again there. A wide tip can reach around a short line.

This affects new freehand strokes only. Clipped vector marks keep an
outline like erased strokes. Moving the ink later does not reshape them.
Use linked bucket fills for areas you want to follow changes to the ink.

## Close gaps

An area with a gap in its outline can't be filled. With **Close Gap**
(`G` [`Alt+C`]), draw a rough line near the gap. Symphony joins the two
nearest line ends with an invisible stroke, and the area can be painted.

**Show strokes** (`K`) shows those invisible strokes. It's also in
**Preferences → Canvas**.

## Pick a colour

- **Dropper** (`D` [`Alt+D`]): click a line or painted area to make its
  swatch the current colour. It reads the selected drawing, even on a
  locked layer. Where art overlaps it checks the frontmost visible art
  layer first. To sample the rendered picture including effects, use the
  screen picker.
- **Pick colour from screen** (macOS, in the Dropper's Tool Properties)
  opens the system colour sampler. Symphony selects the matching swatch,
  or adds one.

## Protect colours

Protect a swatch (right-click it → **Protect Colour**) to keep paint off
it, for example the line colour while you fill. Protection applies while
**Respect protected colours** is on (`Shift+S`, or **Drawing → Colour
Protection**).

## Still to come

- Palette lists and palette files you can share between scenes.
  **Planned**.
- Gradient and texture swatches, and the Ink tool. **Planned**.
