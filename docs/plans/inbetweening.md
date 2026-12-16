# Motion Assist

**Direction, 2026-12-16.** The animator chooses the acting, breakdowns,
arcs and spacing. Assist with repetition within those choices. For example,
an artist draws the shadow at takeoff, the apex and landing, then selects
only the shadow layer. Both gaps can be filled in one operation. The apex
stays drawn exactly as authored. Keep the old in-between and tween search
terms and project format. See the [artist workflow](../manual/timing.md#motion-assist).

## Next production tests

1. Move a hard-edged shadow with cutouts over a fixed background. Verify
   sharp corners, transparent holes and no jitter when winding changes.
   Automated tests cover translation, stretch, reversed winding, reordered
   holes, disappearing holes, dense patterns, concave outlines, rotation
   and uniform scaling. Next, flag ambiguous splits for review and use
   artist-defined pivots for turns around a fixed contact point.
2. Test a painted highlight that changes size and a trail that fades.
   Give artists a scrub preview and a choice of fade or draw-on for
   unmatched marks. Preserve palette links and leave unrelated layers alone.
3. Turn a corrected frame into a breakdown in one action. Split the range
   at that drawing and retain compatible pinned matches. Today remove the
   assist and reapply across the surviving drawings to get two intervals.
4. Reuse artist-approved zone matches for [lighting](lighting.md), step 5.
   Transfer lighting instructions and solve against each new pose. Never
   replace the animator’s drawings to make a shadow easier to track.

Deterministic maths only, no AI (docs/AI-POLICY.md). Nothing happens by
itself: in-betweens are made, updated and removed on request, and the
animator's own changes to one are never overwritten.

## Model (`crates/symphony-core/src/tween.rs`)

```
Tween { id, column, from: Id, to: Id,      // the two key drawings
        from_frame, to_frame,              // where they start in the column
        step,                              // on ones, twos, threes
        ease: [out, in],                   // slow out of A, slow into B
        pairs: Vec<Pair>,                  // which line becomes which
        made: Vec<Made { frame, drawing, print, style_print? }> }
Pair { a: Option<Id>, b: Option<Id>, kind: Stroke | Fill,
       reversed, pinned }
```

Saved on the scene (`Scene::tweens`). An in-between is an ordinary drawing
in the column: it plays, renders and exports like any other. `print` is a
fingerprint of what Symphony drew. If the drawing no longer matches it,
the animator has changed it, so Update leaves it alone. New assists also
store a style fingerprint for widths, tips, pen data, textures and art
layers. Older files retain the original geometry check. Remove keeps
hand-edited and replacement exposures, holding through untouched cells.

## Matching

**Fragmented lines.** Before ordinary assignment, search nearby endpoints
by horizontal position. Only accept mutually unique continuations with
compatible tangents, transverse offset, reach, brush, swatch and art layer.
Reject cycles and leave erased outlines alone. Compare the assembled paths
across keys by arc length. Reserve a chain only for different stroke counts
and a unique close whole-path match on both sides. Existing pins win.
Optional `Pair.parts` stores ordered IDs and direction per mark. Generated
drawings use a continuous path, while the two source keys are untouched.
The match editor exposes **Separate Strokes**. Test partial retracing and
equal-count curves with different seam locations in a future pass.
Optional drawing-time snapping is independent of tracking.

Each line is resampled into 16 points by length, in a frame that cancels
where each key sits and how big it is (each drawing's box, centred and
scaled to 1). The cost of matching a line in A with one in B:

- the mean distance between their points, the lower of the two directions
  (a line drawn the other way round still matches, marked `reversed`);
- plus a little for different lengths (log ratio);
- plus a penalty for a different colour or a different kind of line.

The pairs are the cheapest one-to-one assignment (Hungarian method, O(n³),
fine for hundreds of lines). A pair costing more than a threshold is left
unmatched instead: that line draws off (in A only) or draws on (in B only)
over the in-between. Pinned pairs, the ones the animator set, are kept as
they are and taken out before matching. Paint zones match the same way, by
their outlines.

## Drawing an in-between at `t` (0 at A, 1 at B)

- **Spacing:** `t` comes from the frame's place between the keys, eased by
  `ease` (or, later, the Smart Chart's spacing).
- **A matched line:** both lines resampled to the same number of points by
  length, then each point, pressure and width blended. Colour and brush
  come from A.
- **A line in A only:** shortens toward its middle as `t` grows. **In B
  only:** grows from its middle.
- **A matched paint zone.** Translation and independent positive X/Y scale
  preserve the original vertices when every point verifies the transform.
  Otherwise sample both rings at 64 points, align start and winding and blend.
- **Turning fills.** Use the farthest vertex from the outer vertex mean
  as a candidate landmark. Verify the similarity transform against all
  vertices in either winding, allowing different first vertices and hole
  order. Interpolate the shortest verified angle, uniform scale and vertex
  mean, applying the same transform to every ring. Tied directions, half
  turns, changed geometry, more than 64 holes or more than 12 candidate
  landmarks fall back to ordinary contour blending. When distance-based
  matching misses a turn, retry only an isolated same-swatch pair on the
  same art layer. Artist-pinned matches stay authoritative.
- **Shadow cutouts.** Compare centres and sizes relative to the outer
  bounds. A one-to-one assignment can leave holes unmatched. Above 96
  combined cutouts, use a bounded neighbourhood in sorted order to avoid
  a large assignment matrix. Unmatched holes contract or expand around
  their relative positions. This is a geometric estimate. It cannot tell
  identical features apart when they cross or guarantee containment on
  concave silhouettes.

## Milestones

1. **Make in-betweens.** *Done 2026-12-13.* Matching, blending, the Tween
   record and its undo, and Search commands to make in-betweens on ones,
   twos or threes between the key under the playhead and the next one, to
   update them after the keys change, and to remove them. Tests on
   drawings with known answers.
   *Since 2026-12-16* (bdca3d9, Tristan's ask): the first key needn't be
   held up to the second. A key is any frame whose drawing differs from
   the one before, and the frames between can be empty. The playhead can
   sit anywhere from a key up to the next one. Chosen Timeline cells get
   in-betweens in every gap between keys inside them, on any number of
   layers, in one undo step (`Session::make_inbetweens_in`, the cells menu
   and Search). Gaps that are locked, already in-betweened or too short are
   skipped, and the note says why. **Remove Frame From Scene** (`Shift+I`,
   b5dfb97) is the opposite of Insert: frames, keys, charts and tweens
   move earlier together.
2. **See and fix the matches.** *Done 2026-12-13* (`views/tween_edit.rs`,
   `tween::{pin_pair, unpair, flip, release}`, `Session::retween`). An overlay on the Camera and Drawing views:
   A and B as onion skins, each pair in its own colour with a thread
   between them, unmatched lines dashed. Click a line in A, then its
   partner in B, to pair them (pinned). Click a pair's thread to unpair it.
   Flip a pair's direction.
3. **Follow the Smart Chart.** With a chart on the layer, the in-betweens
   take its spacing, and lines travel along its arc and turn with its
   rotation instead of moving in straight lines. Detailed in
   [chart-guided in-betweening](chart-guided-inbetweening.md): motion
   pins, whole-drawing timing or path, and the Skeleton and Box guides.
4. **Finer control.** Split and merged lines (one line in A, two in B), a
   per-pair path, breakdown drawings as extra keys, and onion skins of the
   in-betweens while editing the keys.

**Order (Tristan, 2026-12-13):** milestone 2 first, because lighting
needs the same matches and the same way to fix them (carrying a cheek's
shading from drawing to drawing). Then lighting
([lighting.md](lighting.md), step 5), then milestones 3 and 4.
Lighting went to Codex on 2026-12-16, starting at its step 1 because
step 5 carries the settings that steps 1–4 make. Claude goes on with
milestone 3.

## Tests

- A line moved sideways in B: the in-between at the middle lies halfway.
- Lines drawn in a different order in B still match the right partners.
- A line drawn backwards in B is matched reversed, so it doesn't flip.
- A line only in B grows in; one only in A draws off.
- A pinned pair stays even when another match would be cheaper.
- Update leaves an in-between the animator changed as it is.
- Undo removes a whole set of in-betweens in one step.

## Deferred research — Assisted Tracking

Keep the default tracker deterministic and fully usable without any model.
If revisited, investigate distilling an appropriately licensed teacher
into a small, optional local correspondence model. Its only outputs would
be candidate pin locations, matched reference points, visibility and
confidence. Artists can reject or correct suggestions. Preserve manual
pins and abstain on occlusion or ambiguity. The existing engine alone
evaluates motion, spacing and artwork.

Start with synthetic vector deformations, authored rigs and stylised
renders with known point trajectories. Test on withheld styles, crossed
limbs and occlusions. Compare against the deterministic baseline by
correction time and false matches. Verify training and redistribution
rights first. Follow the [AI policy](../AI-POLICY.md) including explicit
opt-in, separate download, offline operation and no training on user art.
No implementation or model download is planned in this phase.
