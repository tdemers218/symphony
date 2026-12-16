# The workspace

The window is made of **views**: panels you can dock, stack as tabs, or
float. A **workspace** is a saved arrangement of views.

In a narrow shared dock, **Tool Properties** and **Node Properties** use
the short labels **Tool** and **Node**. Widen the dock to see both full
names. In Camera and Drawing, **Reset** beside the zoom percentage resets
zoom, rotation or pan separately. The Fit button resets the whole view.

## Menus

On Mac, the menus are in the system menu bar at the top of the screen,
so the window doesn't repeat them. To show them in the window as well,
turn on **Preferences → Interface → Menus in the window too**. **Symphony →
Settings…** opens Preferences. The Mac menus show shortcut hints. Symphony
still checks which view is active when you press a key. While editing text or
using a dialog, document commands in the Mac menu bar are unavailable.

In the Mac **Scene** menu, choosing **Insert in-betweens…**, **Remove frames…**
or **Scene length…** opens Search with an editable command. Check the frame
count before pressing Return. The in-window menus retain their number fields.

Each menu holds one kind of thing, so you can tell where a command is by
asking what it changes:

| Menu | Holds |
| --- | --- |
| File | The scene as a file: new, open, save, import, export, time-lapse |
| Edit | Undo, the clipboard, selecting, grouping and arranging nodes, hiding or deleting the selected layer, Preferences |
| View | How you look at the scene, never the scene itself: onion skin, what's shown, zoom, rotate, mirror |
| Play | Playback: play, step frames, the playback range, loop |
| Insert | New layers and nodes, in the same groups as the Node Library |
| Scene | The whole scene: inserting frames, the frame rate |
| Drawing | The drawings and their artwork: tools, new and copied drawings, art layers, flipping, colour protection |
| Animation | Change over time: auto-key, keyframes, exposures, Smart Charts |
| Windows | Views and workspaces |
| Help | Search, this manual, shortcuts, licences, updates |

Every command has one place in these menus. Right-click menus, view
toolbars and the phone show the same commands under the same names. The
menus follow Harmony's where Harmony's place is clear; where Symphony
moved something, Search still finds it by its Harmony name.

## Views

Open any view from the **Windows** menu.

| View | What it's for |
| --- | --- |
| Camera | The scene as it renders, through the camera. Draw, pose and position artwork here. |
| Drawing | One drawing on its own, in its own coordinates, without pegs or the camera. Good for cleanup. |
| Timeline | Layers as rows and frames as columns: exposures, keys, sound and bookmarks. |
| Xsheet | The same timing as the Timeline, as columns of cells, like a paper exposure sheet. |
| Node | The node graph that builds the picture: drawings, pegs, effects, composites, the camera. |
| Tool Properties | Settings for the current tool: size, smoothing, presets, modes. |
| Colour | The scene's palette: swatches, colour pickers, protected colours. |
| Node Properties | Settings of the selected node or layer, with keys. |
| Function | Animation curves of the selected layer: keys and the interpolation between them. |
| 3D View | The scene from the side, to set depth for multiplane shots. |
| Node Library | Every node type, plus a reference list of Harmony 27's nodes. |
| Undo History | Every edit in this session. Click one to go back to it. |
| Reference Board | Pictures and notes to work from, saved with the scene. See [Reference board](#reference-board). |
| Library | **Planned**: templates and symbols. |

Tool Properties, Node Properties, Preferences and the Colour Lab are laid
out the same way: the name of what you're editing at the top, with a
**?** that opens this manual at that tool or node; one line on how to use
it; the settings you change most; then sections you can fold. Rest the
pointer on a setting's name to see what it does. Changes apply as you
make them, and each one undoes in one step.

In Node Properties you choose when changes reach the scene, in
**Preferences → Workflow and shortcuts → Changes apply**:

- **Live** (the default): the scene and the Camera view follow as you
  drag. A whole drag is one undo step. While things change, the Camera
  view shows a quick, softer picture, then the full one a moment after you
  stop.
- **On release**: when you let go of a slider or finish typing.
- **On Apply**: only when you press **Apply**. **Revert** drops what you
  haven't applied. Use it for slow scenes, or to try several settings
  before the scene changes.

## Reference board

**Windows → Reference Board** opens a board for the pictures you work
from: model sheets, photos, earlier drawings. It's saved with the scene,
and its pictures are copied into the project like any import, so the
board goes wherever the project goes. Nothing on it renders.

- **Add pictures**: drop picture files on the board, paste one (`⌘V`
  or `Ctrl+V` over the board), or click **Add pictures…**. Text you paste
  becomes a note.
- **Notes**: **Add note**, then type. Double-click a note to change it.
- **Arrange**: drag a picture to move it (Shift-click to pick several),
  and drag its corner to size it; pictures keep their shape. Right-click
  to bring one to the front, flip it horizontally (good for checking a
  pose), or delete it. `Delete` removes the selection.
- **Look around**: scroll or pinch to zoom, drag the empty board (or
  hold `Space`) to pan, and **Fit all** to see everything.

Every change can be undone. Big pictures load in the background, so the
board shows **Loading…** for a moment rather than holding up the app.

## Workspaces

Choose a workspace from the menu at the right of the top bar:

- **Default**: Camera, Drawing and Node in the middle; Timeline, Xsheet
  and Function below; Tool Properties, Node Properties and Colour on the
  right.
- **Hand-Drawn Animation**: Camera and Drawing large, Xsheet on the
  right, tools and colour on the left.
- **Compositing**: Node and 3D View, Camera, Node Properties and the
  Timeline.

Changes you make to a layout are saved into the active workspace, as in
Harmony. **Reset this workspace** puts it back to its preset.

## Arrange views

- Drag along a tab strip to reorder views. Nearby tabs slide aside to show
  the insertion point. Release to keep the new order.
- Drag a tab over another view, including when returning a floating panel.
  Once you leave the tab strip, the panel follows the pointer with its
  contents visible. Pause near an edge and the other view makes room.
  Drag away to restore it, or release to tile the views. Directional docking
  buttons highlight immediately. Hold briefly to preview the split or
  release right away to dock. Use the centre button or tab strip to stack
  views instead.
  You can interact with the panel as soon as you release it. Turn off
  **Interface animations** in Preferences to skip the settling motion.
- Views rearrange for the room they have: in a narrow view a setting's
  label sits above its control, two columns become one, and the Camera
  bar folds its controls into **View…** and **More…**. Resize a view and
  its layout glides into the new arrangement instead of jumping. Near the
  point where it changes, it holds steady, so it never flickers while you
  drag. **Interface animations** off makes the changes immediate.
- Right-click a tab for **Eject** (float it in its own window),
  **Remove**, or **Add Tab**. Right-click empty space in a tab strip to add
  a view there.
- A view in a floating window has a **×** on its tab: click it to close
  that view (the window closes with its last view). Docked views have no
  ×, so they aren't closed by accident: use **Remove** instead.
- **Maximise view** (`Ctrl+F`, or **Windows → Maximise view**) fills the
  window with the focused view. Press it again to go back.

## Views fit their space

Views arrange themselves for the room they have, all changing at the same
widths:

- **Narrow** (a thin side panel): one column. Extra options fold away
  under headers, long hints shorten to one line (rest the pointer on one
  to read it all), and choices that wouldn't fit side by side stack.
- **Regular**: one comfortable column.
- **Wide**: two columns where it helps. Tool Properties puts the Brush
  and Pencil presets beside their settings; the Colour view puts the
  current colour's editor beside the palette (it also shows it above the
  palette when the view is tall); the colour editor puts its sections
  beside the picker; the Colour Lab puts its picture beside its settings.

## The Tools toolbar

- Drag the toolbar's grip to any edge of the window. At the top or bottom
  it turns horizontal.
- Tools come in the order they're most used: Brush, Eraser, Select,
  Transform, Paint, Line, Dropper, Line Editor, Close Gap, Text, Guides,
  then Hand and Zoom.
- **Rearrange them**: `Cmd`-drag a tool (`Ctrl` on Windows and Linux) to
  another place; a bar shows where it lands. Or right-click a tool for
  **Move Up** and **Move Down** (**Left** and **Right** when the toolbar
  is horizontal). **Reset Tool Order**, in a tool's or the grip's
  right-click menu, puts them back. Your order is kept.
- A small triangle in a tool's corner means it has variants. Rest the
  pointer on the button, or press and hold it, to see them: Brush has
  **Vector**, **Textured Vector**, **Pixel** and **Pencil**; Select has **Lasso**,
  **Marquee** and **Cutter**; Paint has its four modes.
- Double-click a tool to open its properties, docked or in a floating
  panel.
- The toolbar only shows tools that work on what's selected. With a peg
  selected, that's Transform and the view tools.

## Search

Press `Tab` anywhere (both profiles). Type a few words and press `Enter`.

- Search finds **actions** ("onion skin", "flip horizontal"), **nodes to
  add** ("blur", "peg"), **layers**, **colours**, **brush presets**,
  **bookmarks**, and pages of this manual.
- When only a few results turn up, or none of them matches all your
  words, Search also looks through the text of this manual and lists the
  sections that mention your words ("recover a crash" finds **Autosave and
  recovery**). Choose one to open the manual at that section.
- Results that fit the view under the pointer come first, then the ones
  you pick most often. **Edit → Preferences → Interface → Forget search
  history** resets that.
- Some actions take a number: "insert 3 frames".
- Search understands everyday words, so "shadow" finds the Multiply blend
  mode. That comes from a hand-written word list.
- Each result shows where it lives in the menus (for example **Edit →
  Group**), so after finding something once you know where it is.
- Right-click an action in the results to change its shortcut. If the
  keys are taken, Symphony tells you which action loses them.

## Navigate the canvas

These work in the Camera and Drawing views:

| Do this | To |
| --- | --- |
| Hold `Space` and drag | Pan, with any tool |
| Hold `Shift+Space` and drag | Rotate the view |
| Pinch, or `Ctrl` + scroll | Zoom |
| `1` / `2` (Symphony) or `2` / `1` (Harmony) | Zoom in / out |
| **View** menu | Reset zoom, rotation, pan or all of them, and Mirror view |

**Mirror view** (`M` in the Symphony profile) flips the view, not the
drawing, so you can check proportions with fresh eyes. "Mirrored" shows in
the toolbar while it's on.

## Phones and tablets

A phone or tablet on the same Wi-Fi can be an extra panel, in its web
browser: no app to install and no account.

1. Open **Preferences → Devices** and click **Start**, or search
   **Connect device** (`Tab`).
2. On the phone or tablet, open the address Symphony shows (such as
   `studio-mac.local:7313`) in the web browser and type the 6-digit code
   Symphony shows. It pairs as you type the last digit. A Home Screen icon
   that isn't paired yet asks for a code the same way.

   You can scan a QR code instead: open **Or scan a QR code** and scan it
   with the phone's camera, or tap **Scan the QR code instead…** on the
   page, which takes a photo and reads the code from it, on the phone.
   (Browsers only allow a live camera on secure pages, which a page on
   your home network can't be.)
3. The phone shows the **tool size** of the Brush, Pencil, Line or Eraser
   at the top, and a tab bar along the bottom of the screen with five
   panels:
   - **Draw**: draw on the current frame, from any device that opens the
     page: a tablet with its pen, a phone with a finger, another computer
     with a mouse. See [Draw from another device](#draw-from-another-device).
   - **Brushes**: the presets of the Brush, or of the Pencil while it's
     the tool, each with its sample stroke. Tap one to use it.
   - **Colours**: the scene palette. Tap a colour to make it current, and
     tap the current colour's chip to edit it, with the same **Wheel**,
     **Square** and **Value** layouts as in Symphony (see
     [The colour editor](colour.md#the-colour-editor)); **Opacity** sets
     its opacity. Every line and fill using that colour changes, and the
     whole edit undoes in one step in Symphony.
   - **Playback**: play and pause, step a frame, jump to the first or last
     frame, drag along the Timeline's ruler to scrub, set where playback
     starts and ends (**Start here**, **End here**, **Whole scene**) and
     turn **Loop** on or off.
   - **Search**: the same search as `Tab` in Symphony. Tap a result to run
     it. Results that are hard to take back (Delete, Cut, resetting the
     workspace, switching profiles) ask for a second tap. Things that need
     the computer itself, like opening files, aren't offered.

The phone looks like Symphony: the same fonts, colours, icons, sliders,
lists and Timeline ruler, a little bigger for fingers. Everything stays
in step both ways: change something in Symphony and the phone follows.
When Symphony is updated, an open page reloads itself to get the new
panels. Choosing which panels each device shows comes next: see
[Planned](planned.md#remote-workspace).

**Pair once.** A device stays paired, and reconnects by itself whenever
Symphony is open: Symphony listens for paired devices from the moment it
starts, so just open the page (or its Home Screen icon) and wait a
second. After pairing, the page moves to this computer's name on the
network (such as `studio-mac.local`) instead of its address, so it keeps
working when the network gives the computer a new address; bookmark it
or add it to the Home Screen from there. (If a phone can't find the
name, as some Android phones can't, the page stays on the address.)
**Stop** in Preferences → Devices stops listening until you **Start**
again, also after Symphony restarts. If Symphony is open twice, only the
first one listens. Symphony only answers devices on your home or office
network.

On an iPhone or iPad, an icon added to the Home Screen opens with
storage of its own, separate from Safari's. If the icon opens as
**Not paired**, type a new code there once; from then on it reconnects
by itself.

### Draw from another device

The **Draw** panel shows the current frame as Symphony renders it, and
you draw on it. Strokes go to the **selected layer** at the **current
frame** in Symphony, made by Symphony's own Brush or Pencil with its
pressure curve, smoothing and stroke detail, so they're the same as
strokes drawn on the computer. Each stroke is one undo step.

- **Pen** (Apple Pencil, S Pen and other styluses): draws with pressure
  and tilt. The pen's eraser end erases. Once a pen has drawn, fingers
  only navigate, so a resting palm draws nothing.
- **Finger**, on a phone or a tablet without a pen: one finger draws.
- **Two fingers** pan and pinch to zoom. A quick **two-finger tap**
  undoes and a **three-finger tap** redoes, as in drawing apps.
- **Mouse**, on another computer: drag to draw, scroll to zoom, drag with
  the middle button to pan.

The bar under the frame picks the **Brush**, **Pencil**, **Eraser** or
**Paint** (tap to fill), shows the current colour (tap it for Colours),
and has **Undo**, **Redo** and **Fit**. The arrows at the top step
frames; it names the layer you're drawing on, and says when it's locked
or when a stroke will start a new drawing.

Your stroke shows under the pen at once, drawn by the device, so Wi-Fi
never lags under the tip; Symphony's real stroke replaces it when the
next picture arrives, a moment later. Textured brushes show as plain
lines until then. Onion skins and the light table aren't shown on the
device yet.

**Add to Home Screen.** Tap **Add to Home Screen…** under the panels and
follow the steps it shows: Safari's **Share → Add to Home Screen** on an
iPhone or iPad (keep **Open as Web App** on), or the browser menu's **Add
to Home screen** on Android. The Symphony icon then opens the panels
without the browser. On iPhone and iPad an icon has its own storage,
separate from Safari's, so while the steps show, the page's address holds
this device's pairing (never the one-time code) and the icon keeps it.
Tap **Done** to clear it from the address. The icon only connects while
Devices is started in Symphony; until then the phone shows that it can't
open the page.

It behaves like an app: the top and tab bars stay put while the panels
scroll under them, each panel keeps where you scrolled (tap its tab
again to go back to the top), and when you come back to it from another
app it reconnects at once.

**Paired devices** stay paired: the next time Devices is started, the
phone's page reconnects by itself. **Forget** disconnects a device and
stops trusting it. If the device can't reach this computer any more
(another router or network), pair it again with a new code.

**Privacy and safety.** Nothing leaves your network, and Devices only
runs after you start it. Each code works once, for 5 minutes, and after
10 wrong tries in a minute the code stops working. Every message is
encrypted. With a typed code, the device and Symphony agree on the key
in a way nobody listening on the network can work out, and the digits
travel inside it. With a QR code, the key travels inside the code. Either
way, only show the code to your own devices. The page itself loads over plain HTTP
(home networks have no practical alternative), so someone already
attacking your network at the moment you open it could tamper with it:
pair on networks you trust.

## Preferences

Desktop Preferences opens in a separate, resizable window. Move it beside
the canvas to try a brush or inspect canvas colours as you adjust settings.
Click the canvas to resume drawing and use editor shortcuts. Opening Preferences
again brings the same window forward and keeps the page you were using.

On Mac, press `Command+,` in the editor to open Preferences. A custom
binding for this combination takes precedence. With Preferences in front,
use its close button or `Command+W` to return to the project. `Escape` also
closes Preferences when no text field or popup is active. Platforms without
separate windows show the same pages inside the editor.

**Edit → Preferences** has these pages:

| Page | Settings |
| --- | --- |
| Interface | Wallpaper, **Interface effects** (blur, glass and shadows; turn off on slow computers), interface animations, search history |
| Drawing | Stroke detail, pen pressure response, brush size cursor, whether brush size follows zoom, protected colours, Overlay and Underlay art layers, **Use no AI** |
| Canvas | Stage, surround and onion-skin colours |
| Workflow and shortcuts | The shortcut profile, and every shortcut, with a filter; when Node Properties changes apply (**Live**, **On release** or **On Apply**) |
| Video | Whether movie export uses the OpenH264 codec, and downloading or removing it; **Record time-lapses** (see [Time-lapse](projects.md#time-lapse)) |
| Devices | Phones and tablets as extra panels: start, pair, forget (see [Phones and tablets](#phones-and-tablets)) |
| Extra tools | Browse, download and remove plugins and tools made for Symphony (see [Extra tools](#extra-tools)) |

**Follow Mac display settings** is on by default under Interface. Reduce Motion
stops interface transitions, Reduce Transparency makes workspace panels and
floating backdrops opaque, and Increase Contrast strengthens standard control
edges. Turn off following to use Symphony’s own settings. Your saved choices
survive either change. The artwork and exported frames stay the same.

When the Camera or Drawing toolbar runs short of space, open **More…** for
display options. In the narrowest docks, open **View…** for the whole toolbar.

## Extra tools

**Preferences → Extra tools** is a browser for plugins and tools made for
Symphony, by Symphony and by other people. It shows what's available as
soon as you open it: find one by name, switch to **Installed** to see
yours, click **Download** to add one and **Remove** to take it away.
Each one says where it comes from and whether Symphony has **Approved**
it (checked at that exact version) or it's **Not reviewed**.

Today you can share and download **node groups**: built-in nodes with
their settings, keys and connections, so they can't run code. Downloaded
ones are in **Insert → Extra tools** and in Search ("Add" and the name).
A scene that used one keeps its nodes after you remove it. Your own
nodes and plugins are planned.

**Make your own**: in the Node view, right-click a group and choose
**Save as extra…**. Put the folder it makes on GitHub as its own
repository with the topic `symphony-extra`, and it shows up in everyone's
Extra tools. To have it marked Approved, open a pull request adding it to
`extras/approved.json` in Symphony's repository. **Add from a folder…**
installs one from your computer, to try yours before you publish it.

Symphony has no generative AI: it never makes art, colours or poses for
you. It has one optional **assisted tool**, Height Map's **Estimate**,
which uses a model to guess height from a picture. The model isn't
included: download one from **Extra tools** if you want it, and remove
it any time. It runs on your computer and never sends your work
anywhere.

There are three sizes. **Small** (99 MB) is free for any use. **Base**
(390 MB) and **Large** (1.3 GB) are finer but slower, and their licence
allows **non-commercial work only**: personal, school and other unpaid
projects. Pick which one Estimate uses with **Use for Estimate**.

**Use no AI** is on until you turn it off, and while it's on, assisted
tools do nothing. The status bar shows the scene's record: **No AI used**,
**Assisted tools used** once an assisted tool has worked on it, or
**Assisted tools used · non-commercial model** if a non-commercial model
did. That record is saved with the scene and never cleared. Read the
[AI policy](../AI-POLICY.md).
