# Production modes

Planned. Symphony adapts its existing canvas, controls, Search and dock
layout to the current step of a production. A mode changes the work in
front of the artist. A workspace remembers where its panels go. Show the
active mode in the window chrome, make switching available from a menu
and Search, and remember each mode’s layout. Follow the contextual tool
and command placement rules in [Design](../DESIGN.md).

## Working in a shot

| Mode | What the artist sees and edits |
|---|---|
| Storyboard | A canvas with storyboard tools and a panel strip for ordering panels, setting durations and playing an animatic. Reuse Symphony’s timeline controls and visual language for board timing. Board panels and durations are separate from animation frames, keys and exposures. |
| Rough | The shot’s existing Timeline and drawing tools, with new drawings starting on the Sketch art layer. Existing artwork stays on the layer where it was made. |
| Clean | The same shot, with Line Art and cleanup tools ready. Show the rough as a faint reference that can be toggled. |
| Colour | The same shot, with Colour Art, palette and fill controls ready and the cleaned line visible. |
| Drawing | A single-frame workspace for standalone artwork. Keep the canvas, drawing layers, palette and tool properties. Hide the Timeline, Xsheet, frame navigation, playback, exposures and keyframe controls. |

Rough, Clean and Colour share the shot’s drawings and timing. Artists
can go back to an earlier step without converting or copying their
artwork. Switching modes should keep the current frame and drawing
where those concepts apply. For Storyboard, start with panel drawing,
ordering, duration and playback. An explicit handoff from a board panel
to a shot can be designed after that workflow works. Switching modes
alone leaves animation timing intact.

## Production mode

Production opens a series or sequence of clips that point to Symphony
projects. The assembly uses Symphony’s playback, timing and selection
controls, with the active clip, its source and its duration easy to
inspect. Drawing and rigging panels belong in the shot editor. Start
with arranging clips and playing the sequence. Trimming a clip changes
its range in the assembly and preserves the source project’s timeline.

Click a clip to open its project directly for editing. Keep the sequence
open and preserve its playhead and selection so returning from the shot
takes the artist back to the same place. Edits belong to the source
project. The assembly saves clip order and ranges separately. A source
can appear in several clips, each with its own range.

### Preview and rendering

Play linked projects without requiring a movie export from each shot.
Reuse a higher-quality render when it matches the source project’s
revision, frame range and relevant render settings. Otherwise, generate
a lower-resolution preview in the background, prioritising the current
and upcoming clips. Keep playback usable while previews arrive. If a
source changes, refresh the affected previews and keep the rest cached.
Preview resolution is independent of final output quality.

Use the existing render pipeline and follow the responsiveness and cache
rules in [Engineering](../ENGINEERING.md). Define project identity,
missing-source recovery and cache invalidation before relying on linked
clips across sessions.

## Milestones and checks

1. **Shot modes and Drawing.** Prove that Rough starts on Sketch, Clean
   and Colour switch defaults without moving artwork, mode layouts
   reopen correctly and Drawing has no timeline actions.
2. **Storyboard.** Draw and reorder panels, edit durations, play the board
   and reopen it. Verify that board operations leave animation keys and
   exposures intact and undo affects the intended editor.
3. **Production assembly.** Open two projects as clips, edit a source by
   clicking its clip and return to the same sequence position. Verify
   clip ranges and source drawings survive save and reopen, and missing
   sources can be relinked.
4. **Production playback.** Test a mixed sequence with matching renders
   and fresh low-resolution previews. Edit one linked project and verify
   only its dependent previews refresh. Compare preview timing against
   full-quality renders and check that drawing remains responsive while
   previews render.
