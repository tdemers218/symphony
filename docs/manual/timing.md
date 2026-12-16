# Timing

Timing is which drawing shows on which frame, and for how long. The
**Timeline** and **Xsheet** show the same timing two ways; an edit in one
shows in the other.

Words used on this page:

- An **exposure** is a drawing shown on a run of frames. Holding a
  drawing for two frames is "on twos".
- A **cell** is one frame of one layer.
- A **key** stores a value, such as a peg's position, on a frame.

## Timeline and Xsheet

- **Timeline**: layers are rows and frames run left to right. It shows
  exposures, node tracks with their keys, sound and bookmarks.
- **Xsheet**: layers are columns and frames run down, like a paper
  exposure sheet. Each cell shows the drawing's name.

Click a frame to move the playhead, or drag along the frame numbers to
scrub. `.` and `,` step one frame; `Shift+.` and `Shift+,` jump to the
last and first frames.

Selecting a node in the Node view shows its track in the Timeline. **Show →
All node tracks** shows the tracks of nodes that aren't animated too.

The Timeline follows how nodes are connected, as in Harmony: a peg's row
holds the pegs and layers connected under it, indented, and a layer holds
the effects after it. Layers that share a peg sit together under it.

- Click the triangle at the start of a row to fold it shut or open it.
  `Option`/`Alt`-click folds or opens every row inside it too. The same
  choices are in the row's right-click menu (**Collapse**, **Expand**,
  **Collapse all inside**, **Expand all inside**).
- **Show → Collapse all rows** and **Expand all rows** fold or open the
  whole Timeline.
- A folded row shows the keys of the rows inside it as small dots, so
  animation never disappears from view.
- Selecting something inside a folded row (in the Camera or Node view)
  opens the rows above it, so its track shows.

## Edit cells and keys by dragging

In the Timeline, the pointer shows what a drag will do:

- **Move a drawing's exposure**: drag its block (the pointer is a hand)
  to other frames. It lands over what's there, and its old frames are
  left empty. `Option`/`Alt`-drag copies it instead.
- **Make it longer or shorter**: drag the end of a block (the pointer is
  a double arrow). Later frames on that layer move along.
- **Move a key**: drag a key diamond on a peg or node row to another
  frame. `Option`/`Alt`-drag copies it.
- **Choose cells**: click a cell, or drag across empty cells, over one
  layer or several. Then:
  - `Delete` or `Backspace` empties them (the drawings stay in the
    layer).
  - `Shift+Delete` removes the frames: what's after them moves in.
  - `Esc` lets them go.
  - Right-click them for **Clear**, **Remove**, **Hold First Drawing**
    (the first drawing over all of them) and **Reverse** (plays them
    backwards).

Each of these undoes in one step.

## Change how long a drawing shows

With the pointer over the Timeline or Xsheet:

- `+` (**Increase exposure**) holds the current drawing one frame longer.
  Later frames on that layer move along.
- `-` (**Decrease exposure**) shortens it by a frame.
- **Extend Exposure** holds it one more frame too, from the **Frames**
  menu.

Right-click a cell for **Clear exposure** (empties the cell; the drawing
stays in the layer) and **Remove frame** (takes the cell out and pulls
the rest of the layer one frame earlier).

## Add drawings to a layer

From the Timeline's **Frames** menu, the **Drawing** menu, or search:

| Action | Symphony key (over Timeline/Xsheet) | Does |
| --- | --- | --- |
| Insert New Drawing Frame | `N` | A new, empty drawing after the playhead. Later exposures on the layer move along. |
| Duplicate Drawing | `D` | A copy of the current drawing after the playhead. The copy is independent. |
| Clone Drawing | `C` | A linked copy: drawing on one changes both. |
| Reuse Existing Drawing | – | Exposes a drawing the layer already has. Edits show in every exposure of it. |
| Copy Drawing, Paste Drawing | `Ctrl+C`, `Ctrl+V` | Paste puts an independent copy in the current cell. |
| Create Empty Drawing | `Alt+Shift+R` (both profiles) | Replaces the current cell with a new, empty drawing. |

Use **Duplicate** when you want to start from a drawing and change it, and
**Clone** or **Reuse** when the same drawing should come back unchanged,
such as a blink or a cycle.

## Swap a drawing in a cell

- Drag sideways on the drawing name in a cell to swap it for another
  drawing in the layer, or double-click the name and type one.
- `[` and `]` (**Substitute Drawing Previous / Next**) step through the
  layer's drawings in the current cell.
- `F` and `G` (**Go to Previous / Next Drawing**) move the playhead to
  where the previous or next drawing starts.

In the Symphony profile these four keys work with the pointer over the
Timeline or Xsheet; in the Harmony profile they work anywhere.

## Layers

- **Add drawing layer**: `L` over the Timeline [`Ctrl+R`].
- Right-click a layer for **Rename layer**, **Hide layer** / **Show layer**
  and **Delete layer**. `V` over the Timeline hides or shows the selected
  layer (Symphony profile).

## Insert in-betweens across the scene

**Scene → Insert in-betweens** inserts frames after the playhead on
every layer at once. Choose how many and click **Insert after playhead**.

- Current drawings hold through the new frames.
- Later exposures, peg keys, bookmarks and Smart Charts move together.
- In search, type "insert 3 frames".
- **Insert In-between Frame** (`I` over the Timeline) inserts one frame.

To close up frames, **Remove Frame From Scene** (`Shift+I` over the
Timeline) takes the frame under the playhead out of every layer. Later
exposures, keys, bookmarks and Smart Charts move earlier with it; keys
on the removed frame go. **Scene → Remove frames** removes several from
the playhead, and search takes "remove 3 frames". To take frames out of
only some layers, choose their cells and press `Shift+Delete`.

Then put the new in-between drawings in: **Create Empty Drawing** on a
new frame starts a fresh one.

## Motion Assist

Draw the keys and breakdowns that define the action first. Motion Assist
fills the gaps you choose with editable in-betweens. For example, draw
a cast shadow on its own layer at takeoff, at the highest point and at
landing. Select just the shadow cells. The drawing at the top of the arc
splits the movement into two intervals and stays in your hands.

Search also accepts **in-between** and **tween**. **Insert in-betweens**
adds time to the scene, while Motion Assist uses the existing timing.

1. Put the second key later in the layer. The frames between can be
   empty, or hold the first key.
2. Put the playhead on the first key, or anywhere before the second, and
   search **Motion Assist on Ones**, **on Twos** or **on Threes**
   (`Tab`).

To do several at once, choose cells across the keys in the Timeline (one
layer or several) and right-click them for **Motion Assist**, or
search with them chosen. Every gap between two keys in the chosen frames
gets in-betweens, all in one undo step.

Symphony matches each line in the first key with its line in the second,
whatever order you drew them in and whichever way round, and blends
them. Paint zones blend their outlines too. A shadow that moves or
stretches keeps its sharp corners. Cutouts follow their positions within
the shadow, even if you drew them in a different order. A cutout that
appears or disappears grows or closes locally.

For a turning shadow, duplicate the fill and rotate the copy. When the
outline and all its cutouts turn together, Motion Assist moves them as
one shape. An off-centre cutout can show which way an otherwise square
shadow turned. The centre travels in a straight line between the drawings.
For a half turn, a long spin or a pivot at one end, draw a breakdown to
show the direction and arc. Check the middle frames if similar cutouts
cross or the silhouette changes.

A line only in the first key
draws off over the in-betweens, and a line only in the second draws on.
The in-betweens are ordinary drawings: redraw over them, swap them or
delete lines like any other. The whole set undoes in one step.

- **Update Motion Assist**: after you change a key, draws them again with
  the playhead anywhere between the keys. Any in-between you changed by
  hand stays as it is.
- **Remove Motion Assist** takes untouched generated drawings off the
  timeline. Hand-edited drawings and replacements stay exposed and hold
  through the next cleared frames. The artwork stays in the drawing library.
  To turn an edited frame into a breakdown, remove the assist and run it
  again across the range. The drawing now separates two gaps.

Older projects recorded only geometry, pressure and swatch changes. Before
updating an older assist with brush-only edits, duplicate the edited drawing
to preserve it as a separate exposure.

### Drawing one line in several passes

You can draw a curve in several short strokes in one key and a single
sweep in the next. Motion Assist checks nearby ends for a smooth
continuation, including small gaps, overlaps and strokes drawn backwards.
It can treat the pieces as one line when the other key has a different
number of strokes and the full paths have a clear match. No snapping is
required. The key drawings keep their separate strokes.

In **Motion Assist Matches**, right-click a grouped line and choose
**Separate Strokes** to break the match and pair the marks individually.
This changes the matching only. You can undo it in one step.

### Fix which line matches which

When an in-between looks wrong, a line has usually found the wrong
partner. With the playhead between the keys, search **Motion Assist Matches**. Both keys show over the canvas:

- Each pair has its own colour: bright in the first key, faint in the
  second, with a thread between them.
- A dashed line has no partner: it draws off (first key) or on (second
  key).
- A dot marks where each line starts. If the dots sit at opposite ends
  of a pair, the line turns over as it moves.

To fix them:

- **Pair two lines**: click a line in one key, then its partner in the
  other. Paint zones pair the same way.
- **Part a pair**: click the dot in the middle of its thread.
- **Right-click** a pair for **Flip Direction** and **Let Symphony
  Match** (forgets your choice for it).
- `Esc` lets go of a clicked line; `Esc` again, `Enter` or **Done**
  closes.

Symphony keeps your choices when it matches again, and matches every
other line around them. In-betweens are drawn again as you fix each pair,
one undo step each. With **Changes apply** set to **On Apply**
(Preferences → Workflow and shortcuts), they wait until you click
**Update Motion Assist**. In-betweens you changed by hand are never redrawn.

In-betweens that follow your Smart Charts come next: see
[Planned](planned.md#smart-charts).

## Keys

- **Set Keyframe**: `K` over the Timeline, or the diamond button. On a
  frame that already has a key on that track, the button removes it.
- **Delete Keyframe**: `Shift+K` (Symphony profile).
- **Auto-key** (`A` over the Timeline, or **Animation → Toggle auto-key**)
  records changes as keys at the current frame. With it off, a setting
  that isn't animated stays the same on every frame until you set a key.

Shape what happens between keys in the [Function view](animating.md#the-function-view).

## Bookmarks

Bookmarks name a frame or a range, such as "contact" or "anticipation".

- **Bookmarks → Add bookmark here** adds one at the playhead. Give it a
  **Name**, a **Start** and **End**, a **Custom colour** and **Notes**,
  then **Save bookmark**.
- Bookmarks sit in the Timeline's frame numbers, taking no room of their
  own: a tint over their frames, a bar where they start and their name in
  a tag. Click the tag to go there, double-click it to edit. Search finds
  them by name and jumps there.
- Playback and exports ignore bookmarks.

## Sound

Import a sound file (**File → Import…**, or drop it on the window) to add
it as a track with its waveform. Supported: WAV, MP3, OGG, FLAC, M4A, AAC
and AIFF. Right-click the track to **Mute sound** or **Delete sound**.
Scrubbing sound is **Planned**.

## Playback

| Action | Key | Menu |
| --- | --- | --- |
| Play / pause | `Shift+Enter` | Play |
| Loop playback | – | Play → Loop playback |
| Play a range | – | Play → Playback starts here, Playback ends here |
| Play the whole scene | – | Play → Play the whole scene |

## Scene length and frame rate

Set how many frames the scene has in **Scene → Scene length**.


The scene's frame rate is set when you create it (12, 24, 30 or 48 fps are
the presets). Change it in **Scene → Frame rate**. Changing it
changes how fast frames play, not how many there are.

To deliver at another rate, choose a **Movie frame rate** when you
export. Symphony samples the scene at that rate and keeps the shot's
duration. See [Import and export](import-export.md#movie-frame-rate).
