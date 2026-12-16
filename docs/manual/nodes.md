# Node view and effects

The **Node** view shows how the picture is built. Each drawing layer is a
**Drawing** node; its image flows down through pegs, effects and
composites to the **Camera** node, which is what the Camera view and
exports show.

## Layers and Nodes

Use **Layers** to see the same graph as a list. The order follows the
Timeline. Drawing branches open by default. Use the disclosure arrow beside
a drawing to inspect its effects. Filtering shows matches with their parents.
Clear the filter to return to your previous folds.

Follow the tree lines to trace a drawing through its effects. When a node
feeds several destinations, click its output count to jump to one. This
clears the filter and opens the destination’s parents. Narrow panels keep
the same destinations available under **Links**. A matte connection leaves
the effect with its image source.

Select a row to use **Inputs** and **Outputs** at the bottom of the panel.
In a narrow dock, open **Links**. The eye toggles drawing visibility.
The trash button acts on the selected visible row. A protected node, such as
the scene Camera, cannot be deleted. Double-click a drawing to rename it or
choose **Properties** to edit it.

Switch to **Nodes** to see the cables, shared inputs and branches together.
Small graphs fit the available space on first open when labels can stay
readable. Resizing the panel preserves your zoom and pan.

In **Node Properties**, the diamond with a plus sets a key on the displayed
frame. A minus removes the existing key. **Update key** replaces its values.
Each node remembers its scroll position while you work.

## Add nodes

Click **Add node** in the Node view, use the **Insert** menu, or press
`Tab` and search for the node by name, such as **Add Peg** or **Add
Blur**. **Add node**, **Insert** and the Node Library list nodes in the
same groups.

| Node | Does |
| --- | --- |
| Drawing | Shows the drawing its layer exposes on the current frame. Added with a layer. |
| Peg | Moves, rotates, scales and sets the depth of what's under it. See [Keys, pegs and the camera](animating.md). |
| Shake | A peg that shakes: camera shake, impacts and jitter. Harmony's Shake and Quake in one. See [Shake](animating.md#shake). |
| Skeleton, Bone | A rig. See [Rigs and deformers](rigging.md). |
| Mesh Warp | Bends the artwork under it with points. |
| Smart Chart | Motion that pegs can follow. Draws nothing. See [Smart Charts](smart-charts.md). |
| Combine | Stacks its inputs into one image. Search also finds it as Composite. |
| Group | Holds other nodes, shown as one card. See [Groups](#groups). |
| Mask | Keeps the part of its **Image** covered by its **Matte**. |
| Blur | Box, Gaussian, Directional, Radial Spin, Radial Zoom, Motion, Bokeh or Variable blur. See [Blur](#blur). |
| Time | Holds its input on twos or threes, or shifts it in time. See [Time](#time). |
| Texture | Blend Paper, Linen, Dots or a repeating greyscale image into the input. Choose Load image, Scale, Mode and Opacity. Transparent areas stay clear. The scene keeps the image. |
| Grain | Film grain, with an amount and a seed. |
| Opacity | Fades its input. |
| Blend Modes | Blends its input onto what's behind it: Multiply, Screen, Overlay and 17 more, at an opacity. |
| Gradient | Makes a gradient image on its own, for backgrounds. |
| Filters | Colour and image filters, named as in Harmony, and **Distort**. See [Filters](#filters). |
| Camera | What the Camera view and File → Export show. Double-click it for the lens, depth of field, light and look (film, VHS). See [The camera](animating.md#the-camera). |
| Write | Exports the image connected to its input. |

**Windows → Node Library** lists every node type, and a searchable
reference of Harmony 27's nodes, so you can see what a Harmony node does
and whether Symphony has it yet.

The **Insert** menu adds the same nodes, in the same groups as the
library.

## Connect nodes

Outputs are at the bottom of a node, inputs at the top.

- Drag from an output to a compatible input to connect them.
- Drag from a connected input to another input to move the cable, or drop
  it on empty space to disconnect it. You can also right-click an input
  and choose **Disconnect input**.
- `Alt`-click a cable or a connected input to cut it. `Alt`-drag a single
  connected node away to disconnect all its cables.
- Hold `Alt` while dragging a node with free ports: drop it near an open
  socket to connect it, or onto a cable to insert it between two nodes.
  The cables it would make are highlighted while you drag.
- `Escape` cancels a drag. Undo covers placement, adding nodes and cable
  edits; one Alt-drag undoes as one step.

A peg's diamond **Motion** port takes a Smart Chart. It shows when the
scene has a chart.

## Arrange the graph

- Drag a node to move it. `Shift`-click adds nodes to the selection; drag
  one of them to move them all. Nearby nodes slide out of the way.
- Hold `Shift` while moving a connected node to line its ports up with
  the nodes above and below.
- **Arrange nodes** (`A` in the Symphony profile, or **Edit → Arrange
  nodes**) follows the Camera back through the graph. Branches follow
  Combine input order from left to right. Disconnected work sits to the
  right. Groups move as units and retain their internal layout. Undo
  restores the previous positions. Arrange never rewires the graph.
- Scroll to zoom around the pointer; drag empty space to pan. A minimap
  appears when the graph is bigger than the view. **Reset Node view**
  (`R`, or the button at the bottom right, where the zoom level shows)
  brings everything back into view.
- Selecting a node highlights its cables and ports. Where two cables cross,
  both cables share the turn toward a right angle when space allows. A narrow
  outline helps separate close cables. This works in manual layouts too.
  Click the visible bend to pick the cable.

## Node settings

Double-click a node, or press `P` over the Node view, to open **Node
Properties**. Every node has a **Node name** and an **Enabled** switch
that can be keyed. Effect settings that are numbers can be keyed too.

## Combine order

A Combine node stacks its inputs with the leftmost port in front. Depth on
pegs moves layers for parallax but doesn't change which one is in front;
the port order does.

## Write output

Connect the branch you want to render to **Write**. Open its Node
Properties, then choose **Export…** and PNG sequence, GIF, or MP4. The
usual output location, frame range and resolution controls apply.
Several Write nodes can point to different branches. Each export uses
the Write node you opened it from. **File → Export** uses Camera.

## Masks and mattes

1. Add a **Mask**. Connect the artwork to its **Image** port and a drawing
   or other image to its **Matte** port.
2. Connect the Mask's output to your composite. The matte's alpha keeps
   the part of the image it covers. **Invert matte** cuts that part away
   instead.

To draw a matte, right-click a Drawing node and choose **Convert to Mask
Drawing**. It stays editable in the Drawing view and keeps its exposures
and cables, but only renders where it feeds a matte. **Convert to
Drawing** turns it back.

## Groups

Group nodes to keep a big graph readable, as in Harmony. A group shows
as one card, and its nodes are inside it. Grouping changes only the Node
view: the picture, keys and Timeline stay exactly as they were.

- **Group**: select nodes (and other groups) and press `Ctrl+G` (`⌘G`),
  or right-click one of them and choose **Group**. A skeleton takes its
  bones along.
- **Look inside**: double-click the card, click the arrow at its right
  end, or select it and press `Ctrl+Return` (`⌘Return`). The bar at the
  top shows where you are; click **Top** or a group's name to go back
  out, or press `Ctrl+Shift+Return` (`⌘⇧Return`).
- **Rename** or **Ungroup**: right-click the card. Ungrouping puts its
  nodes back where they were.
- Groups nest: group cards together, and the new group holds them.

A group card's ports are its open ends. On top are the inputs inside
it that come from outside or are still empty. On the bottom are the
nodes inside whose output goes outside or nowhere yet. Connect to them
like any other port, and the cable reaches the node inside. Harmony uses
Multi-Port-In and Multi-Port-Out nodes for this; Symphony doesn't need
them.

Inside a group, nodes outside it that cables lead to show as small
stubs: **From …** above and **To …** below. Drag from a stub above to
bring that node's output in, or onto a stub below to send something out.

Selecting a layer in the Timeline whose node is in a group opens that
group, so the selection is never hidden. Not yet: groups in the
Timeline's layer list, and Harmony's Group with Composite.


### Share a group

Right-click a group and choose **Save as extra…** to save it, with its
nodes, settings, keys and connections, as an extra others can install.
Groups with drawings, rigs or the camera can't be shared yet. See
[Extra tools](workspace.md#extra-tools).

## Code nodes

Write your own effect. A code node runs a short piece of code for every
pixel and returns that pixel's colour. The language looks like GLSL, the
shader language of Shadertoy and game engines.

- **Make one**: **Insert → Code → Code**, or **Add node → Code**, gives
  a node with starter code. To start from an existing effect, right-click
  a Greyscale, Negate, Vignette, Posterize, Pixelate, Chromatic
  Aberration or Glow node and choose **Open as code**: it becomes a code
  node doing the same thing, ready to change.
- **Edit it**: **Edit code…** in Node Properties opens the editor. Code
  that runs applies itself a moment after you stop typing, and each
  change undoes in one step. If there's a mistake, the editor names the
  line, and the node keeps its last working code. **Start from** loads
  an example: Greyscale, Invert, Vignette, Posterize, Pixelate,
  Chromatic aberration, Soft glow, Spotlight.
- **Settings**: each `uniform` in the code is a setting in Node
  Properties, as a slider, switch or colour.
- **Share it**: **Save as extra…** in Node Properties saves it as a new
  node. Put the folder on GitHub with the topic `symphony-extra`, and
  others can download it from **Preferences → Extra tools**. Downloaded
  nodes are in **Insert → Extra tools**.

Code can't reach files, the network or anything outside the picture,
and every loop has a ceiling, so a node someone shares can only change
pixels.

### Settings, keys and handles

A code node is a full node: its settings animate, its panel is laid out
the way the code asks, and settings can be handles on the picture.

- **Keys**: settings key like any node's. The diamond with a plus in Node
  Properties keys every setting on the current frame; in Animate mode,
  changing one keys it. Keys show on the node's Timeline row, and with
  the node selected, the **Function view** shows each setting (each part
  of a colour or point too) as a curve to shape. An animated setting's
  name ends in ◆.
- **The panel**: what follows `//` on a uniform's line shapes its row:

  | Write | Does |
  | --- | --- |
  | `0..1` | The slider's range. |
  | `@label Soft edge` | The name shown (else one made from the code's name). |
  | `@help How gradual the rim is.` | Shown when the pointer rests on it. |
  | `@choice Round, Wide, Tall` | A menu (a switch for two or three); the value is the item's number from 0. |
  | `@point` (vec2) | A point on the picture: drag it on the Camera view with the Select or Transform tool. Moves key in Animate mode. |
  | `@angle` (float) | Degrees. |
  | `@step 0.5` | What one nudge adds. Declaring it `int` keeps it whole. |

  A line `// @section Light` puts the settings after it in a folding
  section called Light.
- **The node**: lines anywhere in the code describe it. `// @name
  Spotlight` names new nodes of it, `// @about …` is the line under its
  name in Node Properties, and `// @group Light and Detail` is where it's
  listed. `// @inputs Image, Matte, Light` names its ports, up to four;
  `sample(uv)` reads the first and `sample2` to `sample4` the others.

**Start from → Spotlight** in the editor shows all of these.

### The editor

- **Colours** tell words apart: keywords, types, functions, built-in
  values, your settings (uniforms), numbers and comments. Lines are
  numbered.
- **Mistakes** are underlined in red and their line number turns red.
  Click the message above the code to put the cursor on it. A misspelt
  name suggests the one you meant ("Did you mean sample?").
- **Completion**: typing a name lists what fits, your own names first.
  **Tab** or **Enter** takes the highlighted one, the arrows move, `Esc`
  closes. **Ctrl+Space** lists names before you type.
- **Help**: rest the pointer on a name to see what it is. While typing a
  call, the line under the code shows what it takes, with the value
  you're on in white.
- **Typing**: **Enter** keeps the indent (one step more after `{`), and
  `}` steps back out. **Tab** and **Shift+Tab** move the selected lines
  in and out. **Cmd+/** (Ctrl+/ on Windows and Linux) comments lines out
  or back in.
- **Insert** lists every built-in by kind (Picture, Colour, Numbers,
  Vectors, Noise…) with what it does; picking one types it at the
  cursor. **Tidy** re-indents the whole code by its braces.

### The language

```glsl
// Warm it up.
uniform float warmth = 0.3; // 0..1

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    c.r += warmth * 0.2;
    c.b -= warmth * 0.1;
    return c;
}
```

- **pixel**: `vec4 pixel(vec2 uv)` is required. It returns red, green,
  blue and alpha, each from 0 to 1.
- **Types**: `float` (`int` works too), `vec2`, `vec3`, `vec4`, `bool`.
  Read parts with `.x .y .z .w` or `.r .g .b .a`, including several at
  once (`c.rgb`), and assign to them (`c.a *= 0.5;`).
- **Uniforms**: `uniform float name = 0.5; // 0..1`. The comment sets
  the slider's range. `vec3` and `vec4` uniforms show as colours, and
  `bool` ones as switches.
- **Inputs**: `sample(uv)` reads port 0, and `sample2(uv)` to
  `sample4(uv)` read ports 1 to 3 (transparent when nothing is
  connected). All return straight colour.
- **Built-in values**: `uv` (0 to 1 across the picture, top left first),
  `pos` (in pixels), `size` (in pixels), `texel` (one pixel in uv),
  `scale` (pixels per scene pixel, which is smaller in previews), `frame`,
  `time` (seconds), `PI`.
- **Functions**: `sin cos tan asin acos atan abs floor ceil round fract
  sqrt exp log sign pow min max mod step clamp mix smoothstep length
  distance dot cross normalize radians degrees saturate`, plus `luma(c)`
  (lightness), `hsv(c)` and `rgb(c)` (convert colour to and from hue,
  saturation and value), `noise(p)` (smooth noise) and `rand(p)`.
- **Code**: `if`/`else`, `for (int i = 0; i < n; i++)`, `a ? b : c`,
  and your own functions written above the place they're used.

### Work on it elsewhere

The editor's **Other tools** menu moves a node's code in and out of
Symphony:

- **Copy with the guide** copies the code, any mistake in it, and a guide
  to the whole language.
- **Paste code** takes code out of copied text, even when it's wrapped in
  ` ``` ` marks. Pasting such text straight into the editor does the same.
- **Work on it in a folder** puts the code (`node.glsl`), the guide
  (`AGENTS.md`) and the picture the node gets (`input.png`) in a folder
  and opens it. Symphony takes each version of `node.glsl` saved there.
  From a terminal, `symphony code check node.glsl` checks the code and
  `symphony code render node.glsl input.png out.png` saves what it makes.
- **Open the guide online** opens the same guide on the web.

## Filters

Filter nodes change the colours or pixels of what's connected to them.
Settings for Harmony's filters use the names from Harmony 27's Layer
Properties, so Harmony tutorials apply. The Node Library sorts them under
four headings: **Colour**, **Light and Detail**, **Matte** and **Stylize**. The
Timeline's **Add node** menu has the same four submenus. You can also
search (`Tab`) for a name or for what you want, such as *sepia*,
*green screen*, *sticker* or *heat haze*.

### Colour

| Filter | Does |
| --- | --- |
| Brightness Contrast | Brightens, darkens or adds contrast. |
| Hue-Saturation | Shifts hue, saturation and lightness. **Colourize** turns the image grey and tints it with one colour (sepia, for example). |
| Colour-Scale | Multiplies the red, green, blue and alpha values. Good for day-to-night changes. |
| Colour-Levels | Input black and white, gamma, and output black and white. |
| Contrast | Separate contrast for pixels darker and brighter than a midpoint. |
| Gamma | Gamma for red, green and blue together, then each channel and alpha alone. |
| Greyscale | Turns the image grey, fully or partly. **Matte Output** keeps the colours and makes dark parts see-through instead. |
| Negate | Inverts colours, transparency, or both. |
| Channel Swap | Builds each channel from another: red, green, blue, alpha, luminance, hue, saturation, lightness, full on or full off. |
| Channel Selector | Lets only the ticked channels through. With **Alpha** off, the image lands as if its alpha were red + green + blue, like light. |
| Colour Banding | Up to four flat colours by brightness, for a cel-shaded look. Each colour covers the parts at least as bright as its **Threshold** (0 to 100; 100 leaves it out), with an optional **Blur** on its edge. Parts darker than every threshold keep their colour. |
| Dither | Fine noise that hides banding in smooth gradients. **Correlate** moves red, green and blue together. |
| Posterize *(Symphony)* | Cuts each channel down to a few flat **Levels**. |
| Gradient Map *(Symphony)* | Recolours by brightness: dark parts take the **Shadows** colour, bright parts **Highlights**. A quick duotone or mood grade. |

### Light and detail

| Filter | Does |
| --- | --- |
| Glow | Turns the image into a soft light around its shape, in a colour or its own colours. |
| Shadow | Turns the image into a soft, see-through silhouette. |
| Bloom | Makes bright parts bloom into a soft light, blended onto the image. |
| Median | Smooths noise and keeps edges. |
| Unsharp Mask | Sharpens: amount, radius, and a threshold below which nothing changes. |

| Height Map | Gives the artwork height, then shows the height, its normals, or the artwork lit by a light. See [Height Map](#height-map). |

**Glow and Shadow replace the image** with the glow or the shadow, as in
Harmony. Connect the drawing to the composite a second time, in front,
to see it over its glow or shadow. **Multiplicative** multiplies the
result onto what's behind it.

### Height Map

**Height Map** gives every pixel of the artwork a height, then shows one
of three **Outputs**:

- **Height**: grey, white highest. Feed it to Distort's Refract, Blur's
  Variable, or anything that takes a matte.
- **Normals**: a normal map, as 3D apps read them.
- **Shaded**: the artwork lit by a light across that surface. Set the
  **Light Angle** (0 is from the right, 90 from the top), **Elevation**,
  **Intensity**, **Ambient** light and **Light Colour**. **Bands** of 2 or
  more give flat cel shading instead of smooth. **Strength** sets how steep
  the surface looks.

The height comes from a **Source**:

| Source | Height from |
| --- | --- |
| Custom | Your own map, connected to the second port: an imported picture, a drawing or a Gradient. Brighter is higher; **Invert Map** flips it. |
| Inflate | The artwork's outline, rounded up like a balloon over **Width** pixels. |
| Bevel | The outline too, sloping up over **Width** and flat on top. |
| Estimate (assisted) | A small model's guess from the picture. See below. |

**Smooth** softens the height, and **Invert** turns bumps into dents.

**Estimate** is an assisted tool ([AI policy](../AI-POLICY.md)). It does
nothing until you turn off **Use no AI** and download a depth model on
Preferences → Extra tools: Small (99 MB, any use), or Base or Large (finer,
slower, **non-commercial work only**). It runs on your computer and takes
a second or more the first time it sees each picture; until it's done,
and whenever AI is off, the node shows Inflate. Exports wait for it.
Using it marks the scene **Assisted tools used**, and **non-commercial
model** too when Base or Large did the work.

### Matte

| Filter | Does |
| --- | --- |
| Luminance Threshold | Keeps only the parts brighter than a threshold, optionally as a grey matte. |
| Chroma-Keying | Removes one colour, such as a green screen behind live footage. Set **Colour** to the background's (use the dropper). **Black Point** keys out more and **White Point** keeps more of the edge. **Blur Passes** and **Adjacent Pixels per Pass** soften the edge. **Threshold Matte** keys out everything within the **Threshold**, with a hard edge. |
| Increase-Opacity | Multiplies every pixel's opacity by **Factor** (1.8 to start, as in Harmony). |
| Remove Transparency | Each pixel turns solid or clear: alpha above **Threshold** (0 to 255) turns solid. |
| Matte-Resize | Grows (positive **Radius**) or shrinks (negative) the shape. It stays round at any size; grown edges take the colour of the nearest edge. |

### Stylize

| Filter | Does |
| --- | --- |
| Pixelate | Square tiles. **Factor** is the tile size as a share of the picture's width. |
| Outline *(Symphony)* | A line of one colour around the artwork, **Width** pixels wide, behind it, for a sticker or a pop-out look. **Outline Only** leaves just the line. |
| Vignette *(Symphony)* | Shades the picture's edges toward a colour. **Size** is where the shading starts and **Softness** how far it fades. Put it after the last Combine node to shade the whole frame. |
| Chromatic Aberration *(Symphony)* | Splits red and blue apart by **Amount** pixels along **Angle**, like a lens fringe or a glitch. |
| Halftone *(Symphony)* | Turns shading into print dots on a turned grid, for a comic or screentone look. The dots are bigger where the image is darker, in one colour or the artwork's own. |
| Find Edges *(Symphony)* | Keeps only the edges, as lines of one colour. |
| Distort | Moves pixels around: eight kinds in one node. See [Distort](#distort). |

Filters marked *(Symphony)* aren't in Harmony. They're in both profiles,
and a scene that uses them still opens in Harmony's profile.

**Limit a filter with a matte.** Every filter has a second port, like
Harmony's. Connect a matte there, such as a mask drawing, and only the
part it covers changes; **Invert Matte** changes the rest instead.
Without a matte the whole image changes. Harmony's Pixelate needs a
matte; Symphony's doesn't.

Not yet: Hue-Saturation's per-colour tabs, Colour-Scale's Hue,
Saturation and Value offsets, directional blur and Truck Factor for Glow
and Shadow, Median's Colour Depth, and the Quality setting of Unsharp
Mask and Bloom. Channel Swap has no Depth choice, Chroma-Keying always
cuts the colour out (no **Cut Colour** switch), Remove Transparency has
no separate colour and alpha switches, and Dither always uses random
noise. Blur has no Focus (depth of field by distance), no Quality or
Truck Factor settings, and Motion has no **Use Camera Motion** or
**Preroll Motion**. Harmony's Turbulence also bends deformation rigs;
Symphony's Distort works on the picture.

### Distort

One **Distort** node covers every way of moving pixels: pick its
**Type**. It brings together Harmony's Turbulence, Turbulent Noise and
Refract with distortions from other apps, so the Node Library stays
short. Search finds it by any type's name.

| Type | Does |
| --- | --- |
| Wave *(Symphony)* | Ripples the image sideways in waves, for water, heat haze or a dream wobble. **Direction** is where the waves travel. |
| Ripple *(Symphony)* | Rings spreading from a **Centre**, like a drop in water. |
| Twirl *(Symphony)* | Turns the middle of a circle further than its edge, like a whirlpool. |
| Bulge *(Symphony)* | Swells the middle of a circle out (positive **Amount**) or pinches it in (negative), like a fisheye. |
| Turbulence | Pushes pixels around with noise, up to **Amount** pixels across and down. **Pinning** keeps the frame's edges still. |
| Turbulent Noise | Fills the input's shape with grey noise, for clouds, smoke, water or texture. Follow it with Gradient Map to colour it. |
| Refract | Bends the image as if seen through glass or water shaped like the matte on the second port. **Height** sets how far the bend reaches and **Intensity** how strong it is. |
| Kaleidoscope *(Symphony)* | Mirrors one wedge around a **Centre** into **Segments** pairs. |

Turbulence and Turbulent Noise share Harmony's noise settings: **Noise
Type** (Perlin, Simplex, Sinusoidal, Sub Scaling, Rocky, Small Bumps),
**Fractal Type** (Turbulent Twist, Fractional Brownian, Threshold,
Invert Threshold, Terrain), **Frequency**, **Offset**, **Seed**,
**Evolution**, **Evolution Frequency**, **Complexity**, **Gain** and **Sub
Scaling**. **Frequency** counts features per 100 pixels.

**Moving by itself.** Wave and Ripple have a **Speed** (degrees of
**Phase** per frame), and the noise has one too (**Evolution** per
frame), so water, heat haze and smoke move without keys. Every setting
can also be keyed. Centres are in pixels from the middle of the stage.

## Blur

The **Blur** node has one **Blur type** menu for all of Harmony's blur
nodes that Symphony has:

| Blur type | Does |
| --- | --- |
| Box, Gaussian | An even blur by **Radius**. Gaussian is softer. |
| Directional | Smears along an **Angle** (Harmony's Blur-Directional). Saved scenes from before call this Motion. |
| Radial Spin, Radial Zoom | Turns or zooms around the middle (Harmony's Blur-Radial and Blur-Radial-Zoom). |
| Motion | Real motion blur (Harmony's Motion-Blur): the input drawn where it was over the last **Duration** frames, with **Samples per Frame** in-betweens. **Fall-off Rate** fades older samples (0: all alike, 1: a fast fade). Put it under moving artwork; still artwork stays sharp. |
| Bokeh | A lens blur whose bright spots take the lens's shape (Harmony's Bokeh-Blur): **Disk**, **Blades** (a polygon of **Sides**) or **Star** (with **Indentation**), with **Roundness**, **Angle** and **Sharpness** (a brighter rim). **Threshold** brightens highlights above the **Luminance Threshold** by the **Brightness Multiplier** first, so they open into clear spots. **Repeat Edges** keeps the frame's edges from darkening. |
| Variable | More blur where the matte on the second port is solid (**White Radius**) and less where it's clear (**Black Radius**), as Harmony's Blur-Variable. **Keep inside source image** stops the blur spreading out of the shape. |

Like Harmony's blur nodes, a Blur takes a matte on its second port: only
what the matte covers blurs (Variable uses it to set the radius instead).

Motion blur samples between frames by blending each drawing's position,
so it's smooth even on ones. It draws its input once per sample, so many
samples on a heavy branch render slower.

## Time

The **Time** node re-times everything connected above it: drawings, pegs
and effects.

- **Hold**: frames each pose holds. 2 puts smooth peg motion on twos, 3 on
  threes, like After Effects' Posterize Time. 1 changes nothing.
- **Offset**: shifts it later (positive) or earlier (negative) by frames,
  for a delayed copy or a loop that starts part way.

Harmony does this in the Xsheet; Symphony has it as a node so a rig's
smooth keys can be stepped without rekeying.

## Preview a node

**Render node preview** (`V` over the Node view in the Symphony profile)
renders the selected node's output on the current frame, to check one
branch of the graph.

The Camera view renders the full graph, effects included. Turn **Render
effects** off in the Camera toolbar (`Shift+R`) to position artwork
without effects; exports always include them.
