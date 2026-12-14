# Chart-guided, content-aware in-betweening

Design follow-up to [Interactive in-betweening](inbetweening.md) and
[Smart Charts](smart-charts.md). The current command already finds stroke
and fill pairs, draws ordinary editable in-betweens, and protects drawings
that were changed by hand. Extend that workflow with deterministic
landmarks and chart constraints. Keep the current result as a useful
starting point for every gap.

## Priority

The current in-betweener remains an optional aid. Further motion pins,
skeleton and box presets are exploratory. Prioritise
[lighting hand-drawn animation](lighting.md) and reuse correspondence
or Smart Charts there only where they help carry lighting information
across drawings. Lighting should work on frames drawn by hand without
waiting for new in-betweening features.

## Artist workflow

1. Use **Make in-betweens** in the usual way. The defaults still work for
   a simple translation or pose change. Shape changes stay editable.
2. In the existing match editor, choose **Add motion pin** when a part
   drifts or follows the wrong arc. Click a landmark in each key onion
   skin. For example, pin the same wrist in both poses. Snap to a
   matched stroke when there is one under the pointer, with a free point
   available for interior landmarks. Show the two endpoints and highlight
   the affected artwork while placing the pin. Escape cancels placement.
3. The pin starts with a straight path. **Use Smart Chart** lists charts
   relevant to this layer or key range, with a way to find other charts.
   **New Smart Chart** creates a chart from the pin endpoints and opens
   the existing chart editor. Adjust the arc, spacing, or a chart
   breakdown there. The pin stays attached to the same landmark.
4. Scrub the gap in the existing Camera or Drawing view. Show the preview
   at the current frame and leave the match overlay available for
   correction. **Update in-betweens** commits one undoable transaction.
   Indicate how many drawings will update and how many hand edits will
   be kept. Escape or closing the preview discards the preview.

A tween can also have one whole-drawing chart under **Motion** in the
match editor. Offer **Timing** and **Path and timing**. Use Timing when a
peg already supplies the movement and the artist wants the drawing
changes to follow the same rhythm. Use Path and timing to carry artwork
around an arc within the drawing. Keep rotation and scale under an
advanced setting until there are enough tests for interacting pins.
Pins are optional and visible only in the match editor. An artist should
be able to improve a wrist or cheek with one pin and leave the rest of the
gap alone.

## Timing, coordinates and endpoints

- Keep **output cadence** (ones, twos or threes), **shape progress**, and
  **spatial motion** as distinct inputs. Changing chart timing changes
  where a generated pose falls inside the gap. It leaves generated frame
  numbers and exposure lengths alone.
- Derive shape progress from the chart’s sampled spacing over this gap,
  normalised between its samples at the two key frames. Use accumulated
  along-path distance so doubling back does not reverse shape progress.
  A hold in the chart holds progress. If the chart has no usable spatial
  travel, retain the tween’s eased progress. Sample the existing
  `ChartCurve` and keep the chart’s own frame range visible. If it does
  not cover both keys, offer to edit the range or unbind it.
- Generate in drawing-local space. Map chart positions from their native
  parent or stage coordinates into the drawing's local space at the
  sample frame, using the evaluated placement transform. When a chart
  also drives that drawing through a peg, default the whole-drawing
  binding to Timing. Local pin targets still convert through the
  evaluated peg to avoid applying the peg’s motion twice. A singular
  inverse or missing chart leaves the tween on its ordinary interpolation
  and flags the binding in the overlay.
- Preserve authored endpoints exactly. For a reused path whose endpoints
  do not land on the two pins, subtract the chart’s endpoint interpolation
  at the same shape progress and use the residual as the bend away from
  the pin-to-pin line. That preserves the interior arc while the artist’s
  two landmarks determine the endpoints. Display the resulting pin
  trajectory so the artist sees the path the drawing will take.
- Combine whole-drawing motion and local pins in that order. A pin
  corrects the position already predicted by the whole-drawing pass.
  Its correction is zero at both keys. Multiple pins blend by
  region-limited influence, with each pin exact at its own landmark.
  Warn if two constraints tug the same landmark to incompatible places
  or invert a fill boundary. Fall back to the last valid preview for
  that region and let the artist adjust influence or remove a pin.

## Content-aware matching and deformation

Keep the existing deterministic matcher as the first pass. Use explicit
pairs and pins as constraints. Add structural cues only when they can be
measured reliably.

| Cue | Proposed use |
|---|---|
| Stroke endpoints and junctions | Prefer matches that preserve nearby joins. Reuse the same displacement for joined points so a mouth corner or sleeve seam stays together. |
| Linked fills and enclosed regions | Derive a paint zone’s movement from its matched boundary where available. Solve linked outlines together, preserving holes and preventing the fill from drifting away from the ink. |
| Art layer, swatch and local neighbours | Use as soft matching evidence. Allow intentional colour and shape changes between keys. A manual pair always wins. |
| Pins and their neighbourhoods | Use a pin to strengthen local matches and guide their motion. Start with a radius or an explicitly selected region, so a wrist pin does not pull the torso along with it. |

Score candidates using both match quality and the gap to the next best
candidate. If two strokes look equally plausible, mark them for review
in the match overlay and keep the existing unmatched-line behaviour
until an artist supplies a pair. Keep appearance and disappearance
editable. Split and merge correspondence and occlusion remain later
milestones. A breakdown drawing is the straightforward override for a
large change of silhouette or an object passing behind another.

## Reusable guides for characters and objects

Keep **Motion Pin** as the smallest tool. In the match editor, offer two
optional ways to place several related pins at once. A preset stores
named landmarks and their relationships. Each key drawing stores its
own fitted pose. The names tell the matcher which parts are intended
to correspond, even if they cross on screen or change proportions.

### Skeleton guide for hand-drawn poses

Start with a simple **Head, torso and arms** preset. Fit its joints over
the first key, copy the guide to the second key as a starting point,
then reposition the joints over the new pose. The overlay uses the same
joint names and colours on both keys. Allow optional joints to be
hidden or left unassigned, and label left and right from the character’s
perspective so crossing arms do not swap identities.

Use the existing skeleton editor’s joint handles and conventions where
they fit. The artist still draws the keys. The guide supplies matching
hints and motion constraints to the tween, so fitting a guide does not
require creating or wiring a render rig. Start with local-space joint
positions and a segment between each joint and its parent. A segment
suggests which strokes and paint zones move together. Show that region
on the canvas and let the artist correct it or remove a joint’s
influence. An ambiguous assignment stays unchanged until reviewed.
Morph the ink between keys in each segment’s local frame, preserving
authored changes in proportion. A wrist or head can still follow its
own Smart Chart. A joint with no chart follows the tween’s timing and
the movement of its parent.

### Box guide for props and turnarounds

Start with an editable **Box** that can be stretched into a rectangular
form. Fit its position, dimensions and 3D orientation over each key.
The guide projects named corners, edges and face centres into the
drawing. The artist can attach a drawn landmark to a face or edge,
such as the corner of a label on a turning package, and preview it
following the projected form through the turn. Use the scene camera
and existing projection conventions so the overlay lines up with the
artwork. A Smart Chart can guide the box’s position and timing. Use
continuous 3D orientation for interpolation, with a turn direction or
extra orientation key when the intended turn is ambiguous.

The box guides where details go. The artist still supplies artwork
for newly visible sides, for example with an extra turnaround key.
Use face orientation to flag details becoming hidden or visible and
preview their transition. Keep the first version limited to explicit
landmarks on planar faces. Corners lining up is enough to make the
first version useful for props. More forms and curved surfaces can
follow once the box works. Keep guides out of exports, and preserve
the hand-drawn silhouettes at the keys.

Save preset definitions separately from per-key fits: stable landmark
IDs, editable preset name and topology, then fitted transforms and
attachment choices in the tween. Saving a modified preset creates a
reusable template. Existing fits retain their landmark IDs. Test
crossed wrists, a head turning while the body holds, a box turning
through an edge-on view, and a labelled side that disappears behind the
prop. Verify undo and save/reopen, and check that a new preset cannot
silently reinterpret old fits.

## Saved data and updates

Store the whole-drawing chart reference and pin bindings with the tween.
A pin refers to stable stroke IDs and a position along the stroke in
each key, or stores two explicit drawing-local points. Store a
chart node ID and the chosen influence; the chart continues to own its
path and timing. Keep these fields optional so existing tweens reopen
with their current behaviour.

Resolve stroke references again on Update. A replaced stroke or deleted
chart leaves the pin visible as needing repair and leaves the last
committed drawings in place until the artist chooses a replacement or
removes the binding. Moving a chart point updates previews on request.
Committed drawings change only through Update. Reuse the existing
generated-drawing fingerprints so hand edits remain untouched. Group
pin editing and drawing regeneration into predictable, separately
undoable actions. Undoing regeneration returns the prior exposures and
drawings as a single step.

Cache matching by the two key drawings and pinned correspondences.
Cache chart sampling by the chart content, target frame range and
placement transforms. During a pin drag, reuse the match and limit
preview work to the current frame. Batch regeneration off the UI thread
where practical, and verify the referenced inputs before committing a
finished result. Any plugin proposal is separate from this design and
subject to the [AI policy](../AI-POLICY.md).

## Build order and acceptance cases

1. **Whole-drawing timing and path.** Use a bouncing-ball gap to test an
   arc, unequal spacing, a hold, and unchanged ones/twos/threes cadence.
   Run a second case with an animated parent and a peg already following
   the same chart. Verify exact key poses and no doubled motion.
2. **One pin.** Guide a wrist around a torso. Scrub it, edit the chart,
   update, undo, and reopen the scene. Check that the wrist hits its
   trajectory and the torso holds its original interpolation.
3. **Several pins and linked fills.** Guide elbow and wrist independently
   and keep the sleeve fill attached. Test crossing or conflicting pins,
   repaired references after replacing a stroke, and an ambiguous pair.
4. **Review and performance.** Compare against the current automatic
   result on sparse keys and a dense, textured drawing. Verify that a
   hand-edited in-between survives a chart edit and regeneration, and
   that the camera preview and export show the same ordinary drawings.

Build the Skeleton guide after single pins, grouped influence and
linked fills are reliable. Build the Box guide independently once
camera-aligned projection and orientation interpolation are verified.
Each guide must improve a small hand-drawn test before expanding the
preset library.

This work starts after the match editor’s core interaction is established.
It reuses the existing Timeline for scrubbing and requires no changes to
the Timeline’s layout, timing commands, or exposure model.
