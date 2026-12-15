# Projects, saving and recovery

## What a project is

A Symphony project is a folder named `Name.symphony`:

```text
Name.symphony/
  project.json          the project's format version and its scenes
  scenes/main/scene.json
  .backups/             the last 5 saves of each scene
  timelapse/            only if you chose to keep the time-lapse here
```

Keep the folder together: copy, move or back up the whole `.symphony`
folder. Open it with **File → Open…** or from **Recent projects** on
the welcome screen.

Projects record their format version. When the format changes, newer
Symphony versions upgrade older projects as they open them.

## Save

- **Save** (`Ctrl+S`) writes the project.
- **Save as...** writes a copy under a new name and keeps working in the
  copy.
- "(edited)" next to the scene name in the top bar means there are
  unsaved changes.

When the Save dialog opens, the scene name is selected. Type a name
and press Return to save. If a different project already has that name,
choose **Replace** explicitly, or **Cancel** to edit the name again.
Escape cancels. On Mac, Command+Period also cancels.

You can keep drawing during a save. Save again to include newer edits.
If a save is already running, Symphony keeps the latest requested copy
in line. Open, New and Quit wait for the write to finish. If you edited
again after pressing Save, Symphony asks about those changes first.

Symphony writes each file to a temporary location, flushes it to disk,
then replaces the previous file in one step.

## Go back to an earlier save

Choose **File → Open previous version…** in a saved project, or press
`Tab` and search for **backup**. Each save keeps the version it replaces,
up to five. The newest backup appears first. The time shown is when
Symphony archived that version.

Select a version and choose **Open copy**. Save any current changes you
want to keep when prompted. The copy starts unsaved, reads media from the
original project and has its own time-lapse. Save under a new name to
keep both projects. Cancelling before opening leaves the current scene
in place.

## Autosave and recovery

Every two minutes, if you have unsaved changes, Symphony autosaves them
to a recovery folder. It doesn't overwrite your project; only **Save**
does that.

If Symphony closes without you saving (a crash, a power cut), the next
time it opens it asks **Recover unsaved work?** Select the scene you want
if there are several, then choose **Recover**. Check its folder and autosave age if names repeat.
Save the recovered scene to keep your changes. Other autosaves stay
available next launch. **Decide next launch** keeps all remaining copies.
**Discard…** asks before permanently deleting just that autosave.

## Undo

Undo (`Ctrl+Z`) and redo (`Ctrl+Shift+Z`) cover drawing, timing, node and
property edits. The **Edit** menu names what will be undone. **Windows → Undo
History** opens a list of this session's edits: click one to go back to
that point, and click a later one to go forward again. The history
starts fresh each time you open a scene.

## Time-lapse

Symphony records each scene as you work: after every change (a stroke, a
fill, a moved key), it keeps a picture of the frame you're on. Pictures
are only taken once your pen is up, at most about three a second, and
only the part that changed is stored, so a recording stays small. It
happens in the background and never slows drawing.

**File → Time-lapse…** opens the recording:

- **Play** replays it at 30 changes a second; drag the bar to go to any
  point. Under it: how many changes were recorded, how long the full
  replay is, and how much space it takes.
- **Record this scene** pauses or resumes recording for this scene only.
- **Full length** or **30 seconds**, then **Export movie…** (an H.264
  MP4, which needs the [OpenH264 codec](import-export.md#the-h264-codec))
  or **Export images…** (numbered PNGs). **30 seconds** spreads the
  recording evenly over half a minute. Movies hold the finished picture
  for two seconds at the end.
- **Delete recording…** removes it (it can't be undone). Recording starts
  again with your next change.

Recordings are drawn at the camera's shape, up to 1920 pixels wide, with
the Sketch art layer as you saw it.

### Where recordings are kept

A recording isn't stored in the project. It's kept in Symphony's own
folder (`timelapses/`, see below), and the project only keeps a short link
to it. Sharing or backing up a project folder carries none of that
weight.

To keep a recording with its project instead, save the project, then tick
**Keep in the project folder** in the Time-lapse window. The recording
moves into the project's `timelapse/` folder and goes wherever the
project goes; untick it to move it back. Either way, the same project
finds its recording when you open it on this computer.

**Save as...** gives the new project its own recording, starting as a
copy of the current one, so the two don't record into the same one.

To stop recording everything, turn off **Record time-lapses** in
**Preferences → Video**. Recordings already made are kept.

## Where Symphony keeps its files

Outside your projects, Symphony uses its app data folder:

| System | Folder |
| --- | --- |
| macOS | `~/Library/Application Support/Symphony` |
| Windows | `%APPDATA%\Symphony` |
| Linux | `~/.local/share/Symphony` |

Inside it: `recovery/` (autosaves), `media/` (imported files waiting for
a project to be saved), `timelapses/` (each scene's
[time-lapse](#time-lapse), unless you moved it into its project), and
`codecs/` (OpenH264, if you downloaded it).
Your preferences, workspaces and shortcut changes are saved with the app's
settings.
