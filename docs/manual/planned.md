# Planned features

What Symphony is working towards, grouped by area. Nothing here is in the
current preview. Order within a group is roughly the order it's likely to
arrive, but plans change; the live plan is in the repository's
[roadmap](../ROADMAP.md) and [feature direction](../plans/feature-direction.md).

The long-term goal is everything Harmony does, plus the additions below.

## Drawing and paint

- **Ink tool**, **gradient and texture swatches**, and **palette lists**
  you can share between scenes.
- **Smudge**: drag colour like a finger in wet paint. On pixel paint it
  works as in any paint app. On vector art it softens the edge between
  colours where you drag: the colour fades across the edge in a smooth
  gradient, while the outline, the lines and the paint zones stay exactly
  as drawn, so repainting and recolouring keep working.
- **Symmetry**: horizontal and vertical first, then radial and arbitrary.
- **Guides that snap**: lines follow the perspective guides, and more
  guide types arrive (three-point, isometric, curved, fisheye).
- **Sculpt modes** for the Line Editor: inflate, shrink, pinch, relax.
- **Pressure editing** with a curve, previewed before it applies.
- **Brush sandbox**: a scratch surface in Tool Properties to try a brush
  without touching the scene.
- **More for pixel brushes**: select and move painted pixels, fill them,
  and blend modes per stroke.
- **3D rotation of a selection**, separate from its peg.

## Colour

The full plan is in [the colour system plan](../plans/colour-system.md).
Static colours stay the default; everything below is optional.

- **More [dynamic colour](colour.md#dynamic-colour)**: speed, textured
  brushes coloured dab by dab in the canvas, pixel brushes, and on the
  phone.
- **Goes with on the phone**, and the Perceptual layout there.
- **More in the [Colour Lab](colour.md#colour-lab)**: your own artwork as
  the surface, saving a whole ramp to the
  palette, and different blend modes for the light and the shadow.
- **Linked palettes**: a skin colour whose shadow and highlight follow
  it when you change it, and day, sunset and night versions of a palette.

## Timing

- **Sound scrubbing**: hear the sound as you drag the playhead, then
  scratching forwards and backwards.
- **Temporal selection**: select across frames and layers and edit them
  together, with a preview of what changes.

## Animation and rigs

- **Expressions** on any peg function: a one-line formula instead of
  keys, like Harmony's expression columns. ([Motions, including your own
  in code, are in](animating.md#motions).)
- **Library**: templates and symbols, and drawing substitution by role
  (mouth shapes, hands).
- **Curve, Envelope and other deformers**.
- **Multi-bone weights**: artwork influenced by several bones, with weight
  painting.
- **Reusable rigs**: save a skeleton as a template, change its
  proportions, and reuse animation.
- **Retargeting**: move animation between characters with different
  proportions, keeping planted hands and feet.

## Smart Charts

Smart Charts are the base for all of Symphony's tracking. Next:

- One stroke across several points.
- More things that follow a chart than pegs.
- **Interactive in-betweening**: drawn in-betweens are in (see
  [Let Symphony draw the in-betweens](timing.md#let-symphony-draw-the-in-betweens)).
  and so is fixing which line matches which. Next: in-betweens that
  follow a Smart Chart's spacing and arc, and motion pins.
- Texture tracking and lighting that read the chart's motion.

## Nodes and compositing

- More effect nodes, towards Harmony's set.
- **Bundles**: groups you can reuse, with their own named controls,
  and groups in the Timeline's layer list.
- **Plugins**: tools with their own pointer logic, panels with buttons,
  nodes that make or change drawings, importers and exporters, from
  [Extra tools](workspace.md#extra-tools). WebAssembly in a sandbox, with
  permissions you grant (read the scene, change it, files, network).
- **Performance view**: how long each node takes, to find what slows a
  scene down.
- **Adaptive preview quality**: lighter previews while you work, full
  quality in exports.
- **Mattes inside effects**, edited with one tool.

## Lighting and materials

The aim is hand-drawn characters that look round and lit by the scene,
with soft, painted light rather than a 3D look. See the
[lighting plan](../plans/lighting.md).

- **Volume for each paint zone**: Height Map rounds every zone (a nose, a
  cheek, an eye) on its own, smoothly, instead of the whole shape as one.
- **Key, fill and rim lights** with colours, warm light and cool shadow by
  default, and soft darkening where shapes meet.
- **Painted-looking shading**: a soft turn from light to shadow, soft
  tone bands between cel and smooth, and texture in the light.
- **Light and shadow shapes** you paint over the computed ones.
- **Scene lights** on pegs that every layer reads, then shadows cast
  from one layer onto another.

## Remote workspace

Phones, tablets and other computers as extra panels over your local
network, through a web browser: no app, no account, no cloud.

(The tool size, brushes, colours, playback, search and drawing are in:
see [Phones and tablets](workspace.md#phones-and-tablets).)

- Choose which panels each device shows, and move a panel to a device.
- **More for drawing from a device**: onion skins and the light table on
  the device, its own brush and layer pickers, and strokes that appear
  in Symphony while they're drawn.

## Projects and production

- **Reference boards you reuse** across projects, and opening PureRef
  boards.
- **Shared libraries** of drawings, rigs, brushes and palettes across
  projects, with updates you can accept or reject.
- A **project and scene browser**, and **scene setup** after creation.
- **Diagnostics**: one report for missing files, broken connections and
  slow nodes.
- Full **Harmony scene conversion**: artwork, palettes, rigs and effects.
- **Scripting**, with an API close to Harmony's. (Your own effects can
  already be written as [code nodes](nodes.md#code-nodes).)
- **Scanned drawings**: import and register paper animation.
- A shared multi-user database like Harmony Server: last, and optional.

## Pens and platforms

- **Wintab** on Windows, for tablets whose drivers don't offer Windows
  Ink. Windows Ink, Linux (Wayland and X11) and macOS already work.
- A code-signed Windows download, so the first-launch warning goes away
  there too (the Mac build is signed and notarized).

## AI

Symphony will never include generative AI. Assisted tools, like Height
Map's Estimate, run on your computer, are off by default, are labelled,
keep their results editable, and respect the **Use no AI** switch. More
may come where they save a chore, such as live lighting from estimated
heights. See the [AI policy](../AI-POLICY.md).
