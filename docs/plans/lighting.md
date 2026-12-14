# Lighting 2D artwork

**Goal (Tristan, 2026-12-12):** lighting closer to the film *Klaus*:
hand-drawn characters that feel round and lit by the scene's light, with
soft, painterly light and shadow, never the plastic look of 3D shading
laid over a drawing. Today's Height Map node is the start; it isn't shown
on the presentation page until it gets there.

## Production priority

Prioritise lighting hand-drawn animation. The animator draws the acting,
timing and in-betweens. Symphony should take on the repeated work of
lighting those drawings consistently, using the same light rig and
artist-defined volumes wherever they apply. A drawing alone leaves
choices such as cheek volume and overlap ambiguous. Let the artist
make those calls once and carry them forward where correspondence is
clear.

Start with a short hand-animated shot. Mark a few paint zones with
height and crease or overlap hints, light the first drawing, and apply
the setup to the next drawings. Reuse an exposure's cached volume on
held frames. When the drawing changes, transfer the **lighting
instructions** (zone height, boundary type, material and painted
overrides with a known correspondence), then solve shadows and light
for the new drawing and the current scene lights. Keep the ink and
colour art editable.

Use linked fills and neighbouring boundaries to suggest which zones
correspond. Stable identifiers can help when drawings share artwork.
A Smart Chart or motion pin is optional when a highlight, painted
shadow or texture needs explicit tracking. A zone that splits,
disappears or has an uncertain match stays available for manual
assignment. Keep the artist's frame-specific lighting corrections
when refreshing other frames.

## Where Height Map is today

One node: a height from a **Source** (Custom, Inflate, Bevel, or the
optional Estimate model), then an **Output** of Height, Normals or
Shaded under one light (angle, elevation, strength). Its limits:

- **Inflate rounds the whole silhouette as one shape.** A face becomes
  one dome and the eyes become dents, where the eye, nose and cheeks
  should each have a volume of their own.
- **Streaks** fan out toward the rim: the height comes from a distance
  to the edge, whose slope breaks along the shape's middle line.
- **One light**, white, from a fixed direction per node: no fill, no
  rim, no colour in the light or the shadow, nothing shared between
  layers.
- **Shading is smooth plastic** or plain bands, with nothing between.

## What the look needs

1. **Volume per paint zone.** Each zone in the colour art (the nose, a
   cheek, the white of an eye) gets its own smooth bump, and zones
   join where the line between them says they do: an eye sits in the
   face, the nose stands out of it. The height comes from solving a
   smooth surface over each zone (a Laplace or Poisson fill with the
   edge held low and the inside free), which has no middle-line
   breaks, so the streaks go. Lines between zones mark creases or
   overlaps; an option per line, defaulting from the line's side,
   says which.
2. **A light rig, not one light.** A **key**, a **fill** and a **rim**
   light, each with a colour, as on a set. Warm light and cool shadow
   by default, because that's what makes painted light read as light.
   **Ambient occlusion**: soft darkening where zones meet and in tight
   corners, from the same heights.
3. **Shading that looks painted.** A soft **terminator** (how wide the
   turn from light to shadow is), a **core shadow** band, and optional
   **tone bands** with soft edges, between plain cel and smooth.
   Highlights off by default and never glossy unless asked. A grain or
   brush **texture** in the light and shadow, held still on the
   artwork.
4. **The artist decides.** Painted **light and shadow shapes** override
   or add to the computed ones on any drawing: paint a shadow where it
   should fall, erase light where it shouldn't be. Shapes stay vector,
   so they recolour with the palette. The vector smudge's soft edges
   (see [Planned features](../manual/planned.md)) soften any tone edge
   by hand.
5. **Scene lights.** Lights are things in the scene, on pegs, that move
   and animate, and every lit layer reads them, so a character walking
   past a lamp is lit by it on every frame. Later: **cast shadows**
   from one layer onto another using multiplane depth, and light
   **falloff** for lamps and candles.
6. **Steady over time.** The same drawing lights the same way on every
   frame, and inflation depends only on the drawing, so in-betweens
   light consistently. Texture follows the artwork through Smart Charts
   (the tracking direction in [smart-charts.md](smart-charts.md)).

## Order

1. Volume per paint zone, with the streak-free smooth surface. Compare
   against today's Inflate on the same drawings.
2. Key, fill and rim lights with colours; warm and cool defaults;
   ambient occlusion.
3. Terminator, core shadow, soft tone bands, texture.
4. Painted light and shadow shapes.
5. Carry zone settings and overrides across a short hand-drawn shot.
   Verify held exposures, ambiguous matches, and edits on individual
   frames before expanding to longer sequences.
6. Scene lights on pegs, shared by layers; then cast shadows and
   falloff.

Each step keeps the result an ordinary node output, so it composites,
exports and previews like everything else, and Estimate stays an
optional extra source behind the Use no AI switch.

## Tests

- A drawn face lights with a separate volume for each zone, and no
  pixel's slope jumps along a shape's middle line (the streak test).
- The same drawing lights identically on every frame.
- Light colours and the warm and cool defaults land where expected on a
  sphere-like zone.
- A painted shadow shape overrides the computed light under it.
- A scene light moved on its peg changes every lit layer.
- The same lighting setup applies across independently drawn poses
  without visible flicker. A deliberate shadow correction survives a
  refresh, and a moving light changes shading without changing the art.
