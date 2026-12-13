# Keys, pegs and the camera

Drawings don't have to be redrawn to move. Put a **peg** above a drawing
and animate the peg: position, rotation, scale and depth, with **keys**
on the frames you choose and curves in between.

## Pegs

A peg is a node that moves everything connected under it. One peg can
carry several drawings, and pegs can sit under other pegs, so a head peg
can ride on a body peg.

1. Search **Add Peg** (`Tab`), or use **Add node → Peg** in the Node view.
2. In the Node view, connect the peg's output to the drawing's input. See
   [Node view and effects](nodes.md#connect-nodes).
3. Select the peg. Its track appears in the Timeline and its settings in
   **Node Properties**.

Peg settings in **Node Properties**: **Position X** and **Y**,
**Rotation**, and under **Scale, pivot and depth**: **Scale X**, **Scale
Y**, the **Pivot** and **Depth Z**. Each can be keyed.

### Shake

Any peg can shake, for camera shake, impacts and jitter. Shake is one of
the peg's [motions](#motions): **Add motion → Shake** in the peg's Node
Properties, or search **Add Shake** (`Tab`) for a new peg that already
shakes. Everything connected under it shakes: one drawing,
or a peg that carries the whole scene.

Pick how it moves. **Shake** and **Quake** are Harmony's two shaking
nodes, in one place, with their settings:

- **Shake**: smooth vibrations. **Position X**, **Y** and **Z** and
  **Rotation Z** are how far it can move and turn. **Frequency** (0 to 1)
  is how often a new vibration starts: 1 every frame, 0.5 every two.
  **Octaves** add smaller vibrations on top, **Multiplier** sets how
  strong they are, and **Steps** holds each position for that many frames
  (2 to match animation on twos).
- **Quake**: a new random position every **Hold Time** frames, jumping,
  or gliding there with **Interpolate**. **Move Amplitude** on the axes
  ticked under **Apply on**, and **Rotation Amplitude**.

**Random Seed** picks a different pattern; give each shake its own.
**Pivot offset** moves the point it turns around, from the peg's pivot.

**Key the amplitudes** to start and stop the shake: 0 is still. The shake
rides on top of the peg's own motion and never changes its keys, so you
can still move and key the peg with the Transform tool.

Not yet: Harmony's Shake rotation around X and Y.

### Motions

A peg can move by itself, on top of its keys: **Add motion** in the
peg's Node Properties, or search **Add Shake**, **Add Orbit**, **Add
Bounce**, **Add Pendulum** or **Add Spin** (`Tab`) for a new peg that
already does. Add several to one peg and they combine. **Shake** is
described [above](#shake); the others:

- **Orbit**: goes round an ellipse around where the peg is. **Width** and
  **Height** size it, **Period** is the frames for one turn (negative
  goes the other way), and **Face along the path** turns it to follow
  the curve.
- **Bounce**: hops **Height** pixels and lands every **Period** frames,
  in a thrown ball's arc. **Squash** (0 to 0.9) flattens it as it lands
  and keeps its volume. Put the peg's pivot at the feet.
- **Pendulum**: swings **Angle** degrees each way around the pivot, there
  and back every **Period** frames. Put the pivot where it hangs from.
- **Spin**: turns **Speed** degrees per frame around the pivot. Key the
  speed to ease in and out; the turn follows smoothly.

These react to the rest of the scene (only in **Add motion**):

- **Spring**: lags behind when it's moved, by its own keys or by the peg
  above it, then catches up and overshoots: follow-through for hair,
  tails, ears and antennae. **Stiffness** is how hard it pulls back (low
  is loose and slow), **Damping** how fast the wobble dies away. Chain a
  few pegs, each with a looser spring, for a tail that ripples.
- **Follow**: moves along with another peg (**Target**), keeping its
  distance from frame 1, as if that peg carried it too. **Amount** 0.5
  moves half as far; **Delay** trails it by some frames, for things that
  tag along behind.
- **Look at**: turns around its pivot to face the **Target** peg's pivot.
  **Facing** is which way the artwork points unturned (0 right, 90 down,
  -90 up), and **Amount** below 1 turns only part of the way.

A target can't be a peg this one carries, which would chase its own tail.

#### Code motions

**Add motion → Code…** writes your own motion in the same small language
as [code nodes](nodes.md#code-nodes), and opens its code. Instead of
`pixel`, a motion has any of these, each run once a frame:

- `vec2 position()`: a move in pixels (y down), added to the peg's.
- `float angle()`: degrees, around the pivot.
- `vec2 scale()`: times the peg's scale, around the pivot (1 is
  unchanged).
- `float depth()`: added to its depth.

`frame` counts frames from 1. Each `uniform` is a setting in the motion's
section, which you can key like any other; the code's `@name` names the
section. **Start from** has a few to begin with: Figure eight, Float,
Heartbeat and Sway. Everything in the code editor works here too,
including **Other tools** and the folder; `symphony code check` on a
motion prints where it moves on a few frames. While the code has a
mistake, the motion holds still.

**Offset** shifts a cycle by some frames, so copies of one motion don't
move together. **On** holds a motion still and keeps its settings. Key
a motion's size (Width, Height, Angle, Speed, Amount) to start and stop
it.

Motions ride on top of the peg's own keys, which you can still move with
the Transform tool.

**Bake to keys** (in Node Properties, or right-click the peg in the Node
view) turns the motions into plain keys on every frame of the
scene, moving just as before, to tweak by hand or to export. Undo brings
the motions back.

## Move artwork with the Transform tool

Choose **Transform** (`X` [`Shift+T`]).

- Click artwork in Camera to pick its layer.
- Drag to move. Drag a corner handle to scale. Drag just outside a corner
  to rotate.
- With a peg selected, the change goes on the peg, and the drawing's
  lines stay as they were drawn.
- **3D rotation**: drag an axis ring on the canvas to turn the peg around
  X, Y or Z. **Face Camera** tilts the line's path but keeps its width
  facing the camera. Move in depth from the [3D View](#multiplane-and-depth).

The Transform tool also edits Mesh Warps, bones and Smart Charts when one
of those is selected; see [Rigs and deformers](rigging.md) and
[Smart Charts](smart-charts.md).

## Keys

A key stores a value on a frame. Between keys, Symphony interpolates.

- **Set a key**: select the node and click **Set Keyframe** in Node Properties,
  or press `K` over the Timeline, or click the diamond button in the
  Timeline. On a frame that already has a key on that track, the button
  removes it.
- **Auto-key** (`A` over the Timeline in the Symphony profile, or
  **Animation → Toggle auto-key**): every change you make is keyed on the
  current frame. With it off, a setting that isn't animated stays the same
  on every frame until you set a key.
- **Delete a key**: `Shift+K` over the Timeline (Symphony profile), or
  **Delete key** in the Function view.
- Every node can key its **Enabled** state, to switch it on or off at a
  frame. Peg transforms and numeric effect settings can be keyed too.

Keys appear on the node's track in the Timeline.

## The Function view

The **Function** view shows the selected layer's animation curves. With
a [code node](nodes.md#code-nodes) selected, it shows that node's
settings instead, each part of a colour or point as its own curve.

1. Tick a function on the left, such as **Position X**, to show its curve.
2. Click a key to select it. Drag it to change its frame or value.
3. Double-click a curve to add a key there, or click **Set Keyframe** to key
   the current frame.
4. Choose how the segment after a key moves:

| Interpolation | Does |
| --- | --- |
| Bezier | A curve shaped by handles. **Smooth** keeps the handles in line; **Corner** lets them break. |
| Linear | A straight line to the next key. |
| Stop-motion | Holds the value until the next key, then jumps (Harmony's stop-motion keyframe). |

For slow-ins and slow-outs, use Bezier keys and flatten the handles near
the key.

## The camera

The **Camera** node is what the Camera view and exports show.

- **Field of view**: double-click **Camera** in the Node view and set the
  **Focal length** (see [Lenses](#lenses)), or open **Field of view** for
  **Tight** (35°), **Standard** (60°) and **Wide** (90°) and a slider in
  degrees, from 6° to 150°. Click or drag a slider, then press `Left` or
  `Right` for small steps.
- **Camera moves**: open **Camera properties** (in the 3D View) and key
  **Camera X** and **Camera Y** to pan, and **Dolly Z** to push in.
  Positive dolly moves the camera forward.

The Camera also works like a real camera: it has a lens, focuses, takes
the light and records on film or tape. Open its settings by
double-clicking **Camera** in the Node view, or search **Camera Settings**
(`Tab`). Everything here shows in the Camera view (while **Render
effects** is on) and in every export. Nothing is on until you turn it on,
and **Light** and **Look** each have **Use these**, to switch them off
without losing their settings.

### Lenses

- **Lens**: pick one from the camera bag, from a **16 mm fisheye** to a
  **200 mm telephoto**, an **anamorphic**, a **tilt-shift**, a **sweet
  spot**, a **Petzval** and a **pinhole**. It sets the focal length and
  the lens type together.
- **Focal length**, in mm as on a full-frame camera: short is wide, long
  is close and flat. **Field of view** shows the same in degrees.
- **Lens type**, each with its own settings:
  - **Standard**: **Distortion** bows straight lines out (barrel, below
    0) or in (pincushion).
  - **Fisheye**: the picture bends around its middle. **Circular** shows
    the round picture of a full fisheye, black around it.
  - **Anamorphic**: cinema's widescreen lens. With depth of field, blur
    and bokeh are taller than wide (**Squeeze**), and bright lights throw
    long blue **Streaks**. Pair it with **Cinematic 2.39** in the Camera
    toolbar's **Bars**.
  - **Tilt-shift**: only a band across the picture is sharp, which makes
    a scene look like a miniature. Set its **Angle**, **Position**, how
    wide the **Sharp band** is and how soft the rest gets (**Blur**).
  - **Sweet spot**: a sharp spot you place, blur around it, as with a
    Lensbaby.
  - **Swirl (Petzval)**: the picture swirls around the middle, more
    toward the edges, as with a Petzval portrait lens.
  - **Pinhole**: no glass at all, so nothing is quite sharp
    (**Softness**) and the light falls off toward the edges
    (**Falloff**).

### Depth of field

Turn on **Blur by depth** and artwork blurs by how far it is from the
focus, using each layer's depth (its peg's **Z**, see
[Multiplane and depth](#multiplane-and-depth)). Nothing to set up per
layer.

- **Focus on**: **The stage** (depth 0, where artwork sits until a peg
  moves it), a **layer** (focus stays on it as it moves in depth), or
  **A distance**, set by **Focus distance**. Key the distance to pull
  focus from one layer to another.
  You can also drag the focus in the 3D View (see
  [Multiplane and depth](#multiplane-and-depth)).
- **Aperture**: the f-number, as on a lens. Lower (f/1.4) blurs more and
  keeps less in focus; higher (f/16) keeps more sharp. It can have keys.
  A longer lens blurs more, as on a real camera.
- **Blur**: **Soft**, or in the lens's shape, **Round** or **Blades**,
  where bright spots become disks or polygons (bokeh).

### Light

- **Exposure**, in stops: +1 doubles the light, -1 halves it. It can have
  keys, for a fade up or a flash.
- **Temperature** (cooler to warmer), **Tint** (greener to more magenta)
  and **Saturation**.
- **Glow**: bright parts glow into what's around them. **Glow from**
  sets how bright, **Glow size** how far it spreads.
- **Halation**: film's red-orange halo around bright edges.
- **Vignette**: darker corners.
- **Lens flare**: coloured ghosts of bright lights across the middle of
  the picture, and a soft glow around each light. Only small lights that
  stand out flare (a lamp, the sun, a glint), up to four of them; a white
  page, a bright sky or a big pale shape doesn't.

### Look

**Start from** sets the light and look together: **Clean**, **Film**,
**8 mm**, **VHS** or **Camcorder**. Exposure and focus stay as they are.
Then adjust:

- **Records on**: **Digital**, **Film** or **VHS**.
- **Softness** (a softer lens or fewer lines), **Colour fringes** (red
  and blue part toward the corners) and **Grain**, new on every frame.
- On **Film**: **Gate weave** (the picture shifts a little each frame),
  **Flicker** and **Dust** (specks and the odd hair).
- On **VHS**: **Colour bleed** (colour smears sideways), **Scanlines**
  and **Tracking** (rows jitter, a band of noise rolls through and the
  bottom of the picture tears).

Grain, flicker, dust and tracking change from frame to frame but are the
same each time a frame renders, so exports repeat exactly.

## Multiplane and depth

Give drawings depth and move the camera, and near artwork moves faster
than far artwork: parallax.

1. Open **3D View** (**Windows** menu, or search "parallax").
2. Choose a drawing layer that has a peg. Drag its plane in the side
   diagram, or type a **Peg Z**. Positive Z moves it away from the camera.
3. **Maintain Size** keeps the drawing's size and position on screen at
   the current frame while you change its depth, so you can stage depth
   without re-laying out the shot.
4. Key **Camera X**, **Camera Y** or **Dolly Z** over time.

In the 3D View, drag with the left or right button to orbit, middle-drag
to pan, and scroll to zoom. **Reset view** goes back.

While the Camera's depth of field is on (see [Depth of field](#depth-of-field)),
the 3D View shows the **focus** as an orange dashed line, with the
aperture, and shades what still looks sharp around it, as a lens's depth
of field scale does. Drag the focus line in the side diagram to pull focus:
the Camera then focuses on **A distance**, keyed in Animate mode. In the
orbit view the focus is a dashed frame across the camera's view.

Stacking order still comes from the Composite node's port order, not from
depth. See [Node view and effects](nodes.md#combine-order).

## Camera view controls

These are in the Camera view's toolbar:

- **Render effects** (`Shift+R` in the Symphony profile): turn off to
  position the plain artwork without blurs and other effects. Exports
  always render effects.
- **Bars**: black bars over the camera frame, as **Frame (rounded edges
  only)**, **Cinematic 1.85** or **Cinematic 2.39**, with a **Corner
  radius**. Bars are part of the picture, so exports draw them too.
- The dark area outside the stage hides artwork that's off-frame.
