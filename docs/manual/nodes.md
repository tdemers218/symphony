# Node view and effects

The **Node** view shows how the picture is built. Each drawing layer is a
**Drawing** node; its image flows down through pegs, effects and
composites to the **Camera** node, which is what the Camera view and
exports show.

## Add nodes

Click **Add node** in the Node view, or press `Tab` and search for the
node by name, such as **Add Peg** or **Add Blur**.

| Node | Does |
| --- | --- |
| Drawing | Shows the drawing its layer exposes on the current frame. Added with a layer. |
| Peg | Moves, rotates, scales and sets the depth of what's under it. See [Keys, pegs and the camera](animating.md). |
| Skeleton, Bone | A rig. See [Rigs and deformers](rigging.md). |
| Mesh Warp | Bends the artwork under it with points. |
| Smart Chart | Motion that pegs can follow. Draws nothing. See [Smart Charts](smart-charts.md). |
| Composite | Stacks its inputs into one image. |
| Group | Holds other nodes, shown as one card. See [Groups](#groups). |
| Mask | Keeps the part of its **Image** covered by its **Matte**. |
| Blur | Box, Gaussian, Motion, Radial Spin or Radial Zoom blur. |
| Grain | Film grain, with an amount and a seed. |
| Opacity | Fades its input. |
| Blend Modes | Blends its input onto what's behind it: Multiply, Screen, Overlay and 17 more, at an opacity. |
| Gradient | Makes a gradient image on its own, for backgrounds. |
| Filters | Colour and image filters, named as in Harmony. See [Filters](#filters). |
| Camera | What the Camera view and exports show. Double-click it for the field of view. |

**Windows → Node Library** lists every node type, and a searchable
reference of Harmony 27's nodes, so you can see what a Harmony node does
and whether Symphony has it yet.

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
- **Arrange nodes** (`A` in the Symphony profile, or **View → Arrange
  Nodes**) lays the graph out by signal flow. Undo restores the old
  positions.
- Scroll to zoom around the pointer; drag empty space to pan. A minimap
  appears when the graph is bigger than the view. **Reset Node view**
  (`R`) brings everything back into view.
- Selecting a node highlights its cables and ports.

## Node settings

Double-click a node, or press `P` over the Node view, to open **Node
Properties**. Every node has a **Node name** and an **Enabled** switch
that can be keyed. Effect settings that are numbers can be keyed too.

## Composite order

A Composite stacks its inputs with the leftmost port in front. Depth on
pegs moves layers for parallax but doesn't change which one is in front;
the port order does.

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

**Glow and Shadow replace the image** with the glow or the shadow, as in
Harmony. Connect the drawing to the composite a second time, in front,
to see it over its glow or shadow. **Multiplicative** multiplies the
result onto what's behind it.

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
| Vignette *(Symphony)* | Shades the picture's edges toward a colour. **Size** is where the shading starts and **Softness** how far it fades. Put it after the last Composite to shade the whole frame. |
| Chromatic Aberration *(Symphony)* | Splits red and blue apart by **Amount** pixels along **Angle**, like a lens fringe or a glitch. |
| Halftone *(Symphony)* | Turns shading into print dots on a turned grid, for a comic or screentone look. The dots are bigger where the image is darker, in one colour or the artwork's own. |
| Find Edges *(Symphony)* | Keeps only the edges, as lines of one colour. |
| Wave *(Symphony)* | Ripples the image in waves for water, heat haze or a dream wobble. **Speed** moves the waves on by itself every frame; **Phase** sets where they start (and can be keyed). |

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
noise.

## Preview a node

**Render node preview** (`V` over the Node view in the Symphony profile)
renders the selected node's output on the current frame, to check one
branch of the graph.

The Camera view renders the full graph, effects included. Turn **Render
effects** off in the Camera toolbar (`Shift+R`) to position artwork
without effects; exports always include them.
