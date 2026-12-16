# Symphony design rules

These rules govern how Symphony looks, reads and behaves, for its whole
life. Every UI change is checked against them (see §15). Each rule has an
ID, such as **D3.2**, so reviews and commits can cite it.

The rules can change, but only on purpose: through a pull request to this
file that says what changed and why. Code doesn't get to drift away from
them quietly.

Software rules (data, undo, threading, files, releases) live in
[ENGINEERING.md](ENGINEERING.md). The two documents work together.

---

## 1. Who we design for

Professional and student 2D animators, most of them coming from Toon Boom
Harmony. They spend 8+ hours a day in the app, with a pen in one hand and
the other hand on the keyboard. They judge colour on the canvas all day.
They already have years of Harmony muscle memory.

## 2. Principles (in priority order)

When two rules conflict, the higher principle wins.

- **P1. Never lose work, never block the pen.** Crashes, freezes and lag
  while drawing are the worst failures. Nothing gets in front of a stroke.
- **P2. The artwork comes first.** The UI is a calm, neutral frame around
  the canvas. It never competes with the drawing for attention or tints
  how its colours look.
- **P3. Harmony muscle memory is respected.** In the Harmony profile,
  names, shortcuts and workflows match the latest Harmony, and every
  Harmony name finds its command in Search. Someone switching over should
  be productive on day one. Harmony is where Symphony starts, not where
  it stops: Symphony adds and reorganises wherever that makes things
  easier to find or do (§3.4).
- **P4. Improvements are a choice.** Better ways of working go into the
  Symphony profile (§11). They never silently replace Harmony behaviour.
- **P5. Calm, dense, legible.** This is a professional tool: compact,
  quiet and readable for hours. Colour and motion only appear when they
  mean something.
- **P5a. Only the tools the task needs.** The toolbar and tool options
  follow what you're working on: drawing tools on a drawing, Transform on
  a peg, and later specialised tools only on the nodes they act on. A
  tool that can't act on the current target isn't shown. This keeps the
  toolbar small while letting Symphony grow many advanced tools
  (`Tool::fits`, `ToolContext`).
- **P6. Symphony looks like Symphony.** Harmony's structure, our own
  identity: our own icons, colours and type. We never copy Toon Boom
  artwork (see [CLEAN-ROOM.md](CLEAN-ROOM.md)).

- **P7. The art is the artist's.** This one is absolute: it never trades off
  against the others. No generative AI and no LLMs, ever.
  Assisted tools are rare, local, labelled and opt-in, and one switch turns
  them all off (§16, [AI-POLICY.md](AI-POLICY.md)).
---

## 3. Window and view anatomy

**D3.1** The main window keeps Harmony's *structure* with less chrome:
- **One top bar** (40 px). Menus on the left, the scene name in the
  centre, and the workspace switcher on the right. On macOS it *is* the
  title bar: content extends under it, the window buttons sit at its left,
  and dragging its empty space moves the window. Harmony stacks several
  toolbars here; Symphony folds them into this one bar and into view
  headers (D3.2).
- **The Tools toolbar**, docked to the left as its own card.
- **The dock area**, which holds the views.
- **A status bar** (24 px) along the bottom: frame, layer, tool and modes
  on the left; pen and profile on the right.

**D3.2** Every view has the same anatomy:
1. **Tab.** It shows the view's name. The active tab in each card sits on
   `bg.raised` with primary text, and inactive tabs show secondary text on
   the card. The tab of the *focused* view gets a 1 px cel-blue outline, so
   you always know where keystrokes go.
2. **View toolbar** (optional). One row of view-specific controls, always
   at the top of the view.
3. **Content.**

Nothing floats over content except transient feedback, such as the canvas
frame label or the eraser cursor.

**D3.3** View names and menu names match Harmony's (Camera, Drawing,
Timeline, Xsheet, Node, Tool Properties, Colour, Layer Properties,
Function, Library…), so tutorials and docs transfer over.

**D3.4** Views can be docked, tabbed, split, floated and maximised.
Tabs have **no close or collapse buttons**. Those actions live in the
tab's right-click menu and the Windows menu, so the chrome stays quiet.
Maximising the view under the focus is one keystroke and its own undo:
press it again to restore.

**D3.5** Workspaces are saved layouts. Layout changes auto-save into the
active workspace, and *Reset* returns it to its preset. The shipped
workspaces follow Harmony's.

**D3.5a** Camera view toolbars follow Harmony: a top toolbar for display
options (onion skin: show it, and add or remove earlier and later drawings),
and a bottom toolbar for navigation (zoom level, Reset Zoom, Reset Rotation,
Reset Pan, Reset View). Rotate View turns 30° like an animation table.

**D3.6** One canvas truth: the Camera and Drawing views use the same
renderer. They differ only in what they show (the composited scene, or the
selected drawing untransformed).

---

### 3.1 Surfaces (elevation by tone)
Symphony separates areas by **tone, not lines**:

| Level | Token | What sits there |
|---|---|---|
| 0 | `bg.base` | The window, the top bar, the status bar, and the gutters between cards |
| 1 | `bg.panel` | Cards: every docked view, and the Tools toolbar |
| 2 | `bg.raised` | Controls inside cards, rows, view headers |
| 3 | `bg.hover` | Hover, and popups or menus (plus a shadow) |

- **D3.7** Each docked view is a **card**: `bg.panel`, 8 px corner radius,
  separated from its neighbours by a 6 px `bg.base` gutter. Tabs and content share one continuous surface.
  Use the same gap beside the tool strip and between stacked inspectors.
  Reserve lines for timing grids, control edges, and interaction feedback.
- **D3.8** A line is used only where tone can't separate, such as grid
  lines in the Xsheet or the divider under a tab row. Never a box around a
  box.

### 3.2 Signature details
Spend boldness in one place (P5). Symphony's signature is **time**:
- **D3.9** The playhead is an amber line with an amber **frame tag** on the
  ruler, showing the current frame number. It's the same in every time
  view (Timeline, Xsheet, Function).
- **D3.10** The stage is **paper on a light table**: white, with a soft
  neutral shadow, on the grey surround. This is the one docked thing that
  casts a shadow (an exception to D6.4).

### 3.3 Tool Properties and Node Properties

- **D3.11 Shared layout.** Use the same form components, typography, and
  spacing in both views and in floating properties windows. Show the active
  tool or selected node name at the top, followed by its settings. Use 12 px
  panel padding, a 4 px gap between related rows, and 8 px between sections.
  Use short section headings and whitespace to group fields on the panel's
  continuous glass surface.
- **D3.12 Predictable rows.** Align labels and controls to shared columns.
  Give X/Y pairs and related values matching widths. Use the shared control
  styles from D6.7. Use checkboxes for independent settings, segmented
  controls for a short set of mutually exclusive modes, and menus for longer
  lists. Keep units next to values, and make numeric values scrubbable and
  editable as in D8.8. Align keyframe controls at the trailing edge and keep
  their space reserved when their state changes.
- **D3.13 Order by what the artist is doing.** In Tool Properties, put
  frequent adjustments for the current tool and mode first, such as brush
  size and opacity. In Node Properties, start with the settings and assignments
  that define the selected node. A Bone starts with its drawing preview and
  attachment controls, then shows posing settings. Keep related actions next
  to the data they affect. Collapse infrequent tuning under a named section
  such as Pressure or Stretch limits. When a mode reveals extra fields, place
  them directly below that mode and keep unrelated rows in order.
- **D3.14 Keep the dock usable at narrow widths.** Stack labels above
  controls when the columns no longer fit. Keep control targets at least
  24 px and allow vertical scrolling. Wrap essential instructions and
  preserve access to full names when labels truncate. Use a short empty
  state when the selection is empty or a relevant assignment is missing,
  with the action beside it when one is available.
- **D3.15 Make state and feedback consistent.** A properties edit applies
  to the tool or node identified in the header. Reuse the same actions in
  docked and floating forms. Keep hover, focus, disabled, and keyed states
  distinct. Group a continuous drag into one undo step where the setting
  supports undo. Use a clear unavailable state with a brief reason when
  an otherwise relevant setting depends on another option.

### 3.4 Where things live

An artist should find any command or setting where they'd look first,
without searching, and find it in the same place every time. Symphony
goes beyond Harmony, so this map is our own: it starts from Harmony's
layout where Harmony's is clear (P3), and it's built so new features
always have an obvious place to go.

- **D3.16 The menu bar.** The top menus are, in this order: **File, Edit,
  View, Play, Insert, Scene, Drawing, Animation, Windows, Help**. These
  are Harmony 27's menus ([Main Menus](https://docs.toonboom.com/help/harmony-27/premium/reference/menu/main/main-menu.html)),
  kept because each one is a clear subject and our artists know them. A
  new top menu is added only for a subject that none of these holds, and
  with a note here saying why. Both profiles show the same menus: a
  profile changes shortcuts and behaviour, never where a command lives.
- **D3.17 One home per command.** Every command has exactly one home in
  the top menu, in the menu whose subject it changes (D3.18). Use
  Harmony's place when it fits that subject, and move it when it doesn't
  (Harmony puts Flip in Drawing → Transform but Clone in Edit; we keep
  every way of making a drawing together in Drawing). Right-click menus,
  view toolbars, the phone panels and Search are shortcuts to that same
  command, with the same name (D10.2), never a second version of it. The
  menus are drawn from one table (`menu::BAR`), and a test fails if a
  command has no home or two.
- **D3.18 Each menu has one subject.** Ask what the command changes:
  | Menu | Holds | Not here |
  | --- | --- | --- |
  | File | The scene as a file: new, open, save, import, export, time-lapse, quit | Settings of the scene (Scene) |
  | Edit | Whatever is selected: undo, the clipboard, selecting, grouping and arranging nodes, hiding or deleting the selected layer; Preferences | Changes to the artwork's shape (Drawing) |
  | View | How you look at the scene: onion skin, what's shown, zoom, rotate, pan, mirror. It never changes the scene. | Anything that saves into the scene |
  | Play | Playback: play, stepping frames, range, loop | Editing exposures (Animation) |
  | Insert | New layers and nodes, in the Node Library's groups and order | Drawings inside a layer (Drawing) |
  | Scene | The whole scene: frames added or removed, frame rate and resolution, camera, render | Per-layer settings (Node Properties) |
  | Drawing | The drawings and their artwork: tools, making and copying drawings, stepping between them, art layers, transform and flip, colour protection | Timing (Animation) |
  | Animation | Change over time: auto-key, keyframes, exposures, Smart Charts, IK, deformation | How playback runs (Play) |
  | Windows | Views and workspaces, Maximise view | Commands that act on a view's content |
  | Help | Search, the manual, shortcuts, updates, licences | |
- **D3.19 Settings have one home each.** Tool Properties holds the
  current tool's settings. Node Properties holds the selected layer or
  node's. A view's toolbar holds how that view displays, never scene data.
  Scene Settings holds what's saved with the scene (frame rate,
  resolution, length). Preferences holds this computer's habits, for
  every scene. A Preferences page is named for its subject, and a new
  preference goes on the page for its subject. There is no "Other" or
  "Advanced" catch-all. Other places may link to a setting; they never
  copy it.
- **D3.20 Right-click is "what can I do with this".** A right-click menu
  lists the commands for what's under the pointer, with the top menu's
  names, grouped and ordered as the top menu groups and orders them.
  Nothing lives only in a right-click menu (D8.7).
- **D3.21 Menus have the same shape.**
  - Groups are split by dividers, in this order: create, then change,
    then arrange, then remove. Removing comes last in its group and
    reads as removal (D6.7).
  - A command and its opposite sit side by side: Group and Ungroup, Set
    and Delete Keyframe, Increase and Decrease exposure.
  - At most two levels: a menu, then one submenu. A menu longer than
    about 12 items splits into submenus by subject (Drawing → Tools,
    View → Onion Skin).
  - Items keep their place. A command that can't act now is disabled,
    not hidden, so the menu never reshuffles. Only commands for a feature
    switched off in Preferences may be hidden.
  - An item that opens a window or asks for more ends with "…" (one
    ellipsis character, never three dots). A setting shows its tick. Every
    item shows its shortcut (D8.7).
- **D3.22 The same list looks the same everywhere.** A list shown in two
  places uses the same groups and order in both: Insert and the Node
  Library, Drawing → Tools and the Tools toolbar. Views keep their parts
  in the same places: the tab on top, then the view toolbar with display
  options, then the content (D3.2). Navigation (zoom, reset) is at the
  bottom where Harmony has it (D3.5a). Add and remove buttons for a list
  sit at the list's top right, in that order. The same control is in the
  same spot in every view that has it.
- **D3.23 Search teaches the menus.** Search (Tab) finds every command by
  its menu name, by Harmony's name, and by everyday words, and each
  result shows where it lives (for example "Edit → Group"), so finding
  something once teaches where it is.
- **D3.24 New things have a place waiting.** A command Harmony doesn't
  have goes in the menu, view and Preferences page whose subject it
  changes, next to its closest neighbour. One that merges several Harmony
  commands (such as one **Import…** for every kind of file, Harmony
  scenes included) sits where the first of them would, and Search still
  finds each Harmony name. When something new doesn't fit any subject,
  change this map on purpose (a pull request to this section) rather
  than tucking it somewhere.

### 3.5 Inside a view

Every panel with settings (Tool Properties, Node Properties, Preferences,
the Colour Lab, dialogs) is built from the same pieces, in the same order,
so learning one panel teaches them all. The pieces are
`symphony_ui::form`: `header`, `how`, `row`, `slider`, `choice`,
`toggle`, `section`, `actions`. A panel doesn't draw its own label or
hint styles.

- **D3.25 One order, top to bottom.**
  1. **Header**: the name of what's being edited (the tool, the node, the
     page) in the heading size, with its on/off (Enabled) on the same row
     and a **?** that opens its section of the manual. The header stays
     pinned while the rest scrolls, with the Brush's stroke preview.
  2. **How**: at most one short line on how to use it, or what the
     current mode does. It wraps; it's never cut off.
  3. **Essentials**: the two to four settings changed most (a brush's
     size and smoothing; a node's defining choice). They're visible
     without scrolling in the shortest default dock.
  4. **Library**: presets or other things to pick from, if any.
  5. **Sections** by subject, each with a heading. The essentials'
     sections stay open; the rest fold, start folded when they're used
     less often, and stay folded once folded.
  6. **Actions** on the thing edited (Set Keyframe, Delete Keyframe,
     Flip), on one row, with removal last (D3.21).
- **D3.26 One row shape.** A setting is a row: its label in a left column
  of fixed width (left-aligned), its control on the right, its value or
  unit at the row's end. In a compact panel the label sits above the
  control. A label never comes after its control, and labels never look
  like hints.
- **D3.27 The control follows the kind of choice.** On/off: a checkbox,
  in the controls column. Two to four exclusive choices: a segmented
  switch, which stacks only when it doesn't fit (it slides for three or
  fewer, D9.4). Five or more: a menu. A number: a slider with its value
  box, or a value box alone when the range is open. A colour: a swatch
  that opens the colour editor. No radio-button lists.
- **D3.28 Explanations don't crowd the controls.** What a setting does
  goes in its label's tooltip and in the manual, which the header's **?**
  opens, so nothing is only on hover (D8.1). The panel itself shows the
  one "how" line (D3.25) and, for a choice with a real consequence, a
  short line under it. Never a grey paragraph under every control.
- **D3.29 Two levels of heading.** The header names the thing; section
  headings name its parts. A section never repeats the header's name
  ("Smart Chart" under "Smart Chart 2").
- **D3.30 A setting looks the same everywhere.** The same setting has the
  same label, control and place in every tool, node or page that has it
  (Maximum size, then Minimum size, then Smoothing). A setting shown in
  two places is the same setting with one home (D3.19): the pen's state
  is in the status bar, pressure response in Preferences.
- **D3.31 Edits apply as you make them.** By default a change applies
  live, as you drag, and a whole drag is one undo step (D8.4). The artist
  can choose instead to apply on release, or only on **Apply**
  (Preferences → Workflow → Changes apply): then the panel shows **Apply**
  and **Revert**, and nothing reaches the scene until Apply. Every other
  panel applies as you make the change. Dialogs that create something
  (export, new scene) have a confirming button, named for what it does.

## 4. Colour

### 4.1 Tokens
The UI uses **only** these tokens. A colour literal in UI code is a bug.
Tokens live in `crates/symphony-ui/src/theme.rs`.

| Token | Hex | Use |
|---|---|---|
| `bg.base` | `#17181A` | Window background, gaps between docks |
| `bg.panel` | `#242628` | View content background |
| `bg.raised` | `#303336` | Toolbars, tab bars, headers, buttons at rest |
| `bg.hover` | `#3C4044` | Hovered buttons and rows |
| `bg.input` | `#1D1F21` | Text fields, slider rails, wells |
| `line.subtle` | `#393C40` | Dividers and grid lines |
| `line.strong` | `#595F66` | Outlines of containers |
| `line.control` | `#949CA4` | Edges of checkboxes and radios when off |
| `text.primary` | `#E8EAEC` | Labels, values, icons |
| `text.secondary` | `#B5BAC0` | Hints, units, secondary info. Never on `bg.hover`. |
| `text.disabled` | `#747980` | Disabled controls only, never information |
| `accent.select` | `#81B4F8` | "Cel blue": selection outlines, active tool, focused tab, focus ring |
| `accent.select.fill` | `#3D63B8` | The main action's button and the current tool (white text on it is 5.7:1) |
| `accent.select.tint` | `#3B4D66` | A toggle that's on, the selected row of a list or menu, selected text |
| `bg.thumb` | `#4A4F55` | The chosen option's thumb in a switch |
| `accent.time` | `#F0A63A` | "Light-table amber": playhead, current frame, keyframes, animate mode |
| `state.danger` | `#E86A62` | Eraser, destructive actions, errors. Icons and markers only, not body text. |
| `state.ok` | `#62C484` | Confirmed good states (tablet connected). Rare. |
| `canvas.surround` | `#464749` | Area around the stage. A neutral mid grey. |
| `canvas.stage` | `#D4D5D7` | The empty stage: light neutral grey, not white (Tristan). Exports still render on white. |

### Workspace glass

The wallpaper sits behind the editor chrome. Black is the default, with
Plain, Studio, Dusk and a custom PNG or JPEG available under Preferences → Interface.
Each docked panel and the tool strip have one 12 px outer contour, one
graphite fill and a 1 px inner rim. The top highlight follows that rim.
Inset corners use the outer radius minus the inset, so nested contours
share a centre. Rectangular view content sits inside the outside corners. The menu and status
bars use a slightly more transparent tint. The Camera and Drawing surfaces,
including the stage, stay opaque so the wallpaper cannot tint artwork.

Custom images are decoded, downsized, softened and darkened off the UI
thread. The editor uploads the result once and stretches the cached texture
when resized. Plain is shown while the picture loads or if reading fails.
Built-in coloured wallpapers use a single shaded mesh. Use solid surfaces
for controls that require reliable contrast over any wallpaper.

### 4.2 Rules

Use neutral graphite surfaces around artwork to limit perceived colour casts.
Blue identifies selection, keyboard focus and primary actions. Standard
controls use neutral fills through hover and press. Amber identifies time
and animation state.
- **D4.1 Colour carries meaning, never decoration.** Blue means
  *selected/active*. Amber means *time* (now, keys, animate mode). Red
  means *destructive*. Nothing else is coloured.
- **D4.2 The canvas stays neutral.** Around the stage there is only neutral
  grey (`canvas.surround`), with no saturated colour except selection and
  time indicators drawn *on* the artwork, so colour judgement stays
  accurate.
- **D4.3 Artwork colours never appear in the UI** except as swatches.
- **D4.4 Contrast.** Text needs at least 4.5:1 against its background,
  and essential UI parts (icons, focus rings, control edges) at least 3:1.
  The values in §4.1 were measured. Any new pairing has to be measured
  before it's used.
- **D4.5 Never colour alone.** Every coloured meaning also has a shape or
  text. Keyframes are diamonds as well as amber. Errors have text as well
  as red.
- **D4.6 Themes are token swaps.** A future light or high-contrast theme
  only changes token values, never layouts or code.

### 4.3 Conventions on the canvas
- **Onion skin**: previous drawings and next drawings get two distinct
  tints, which the user can change. The defaults should match Harmony's
  convention. *(verify against Harmony 27)*
- **Selection on the canvas**: cel blue bounding box and handles.
- **Pivot**: amber, because it's tied to animation.

---

## 5. Typography

- **D5.1 One UI family: Inter** (OFL licence, bundled). Numbers in
  time-based grids (Xsheet frame numbers, Timeline ruler) use
  **JetBrains Mono** (OFL) so the digits line up. Mono is used for
  nothing else.
- **D5.2 Scale.**
  - 11 px: dense labels (ruler, cell text).
  - 13 px: body and default.
  - 15 px medium weight: view headings.
  - Nothing larger inside the app.
- **D5.3 Sentence case everywhere**, so "Tool properties" rather than
  "Tool Properties". The exception is **proper view and feature names
  that match Harmony** (D3.3), which keep Harmony's capitalisation so
  people can search for them. No ALL CAPS labels. No bold or colour to
  pick out a single word.
- **D5.4 Spelling:** Canadian/British, the same as Harmony ("Colour").
  Keep it consistent across UI and docs.
- **D5.5 Text that doesn't fit ends in an ellipsis, and hovering it shows
  the full text** (after the normal tooltip delay). Never let text run
  past its box or overlap other text. Use `widgets::fitted_text` for
  painted text and `Label::truncate()` for labels.

---

## 6. Space, size and shape

- **D6.1 4 px grid.** Every size and gap is a multiple of 4 (with 2 px
  allowed for hairline insets).
- **D6.2 Standard sizes.**
  - Top bar: 40 px. View header (tab row): 32 px. Status bar: 24 px.
  - Toolbar button: 24 px with a 16 px icon.
  - **Tool button (Tools toolbar): 32 px with a 20 px icon**, since it's
    picked with the pen all day. Tool groups are separated by 12 px.
  - Tools toolbar: 44 px wide.
  - List and Timeline row: 28 px. Xsheet row: 20 px.
  - Timeline frame cell: 16 px wide at default zoom.
  - Minimum pen target: 24 px.
  - Card inner padding: 12 px. Gutter between cards: 6 px.
- **D6.3 Corner radius: concentric everywhere.** A shape set `inset` inside
  another has radius `outer − inset`; a container around children has
  `inner + inset`. Nested curves therefore share a centre. Derive every radius
  with `theme::inside` / `theme::around` and the padding actually used, never
  a free number. When padding changes, the radius follows.
  - Controls, rows and exposure blocks: 4 px.
  - Docked glass panels and the Tools toolbar: 12 px. Their tabs are 12 − 5 = 7,
    tool buttons 12 − 6 = 6, and a view's body (canvas, graphs) is 12 − 4 = 8.
  - Menus and popups: 4 + 4 = 8. The search palette: 4 + 8 = 12.
  - Windows (Preferences, Tool Properties, dialogs): 4 + 12 = 16. Project
    dialogs: 4 + 18 = 22. The welcome card: 4 + 24 = 28.
  - Floating views keep their 12 px glass with no extra padding, so their tabs
    match docked ones.
  - Canvas overlays (Smart Chart bar): a 30 px capsule (radius 15) around
    22 px capsules (radius 11) at a 4 px inset. A switch's highlight sits 2 px
    inside its track (11 − 2 = 9).
  - Rings and glows around a point share the point's centre.
  - The stage: 0, because paper has square corners.
- **D6.4 Shadows** only on things that float above the dock (menus,
  popups, floating windows), and on the stage (D3.10). Cards are flat:
  their gutter separates them.
- **D6.5 Density over air.** We prefer showing more over padding. But
  related controls group together, and groups are separated by 8 px or
  a `line.subtle` divider, never both.
- **D6.6 UI scale** is a preference from 75% to 200%, and everything
  scales together.

- **D6.7 Shared controls.** Use `widgets::primary_button` for the main
  action in a dialog, such as Export. Use the standard button for secondary
  actions. Use `widgets::checkbox`, `widgets::radio_value` and
  `icons::button` for their respective controls so keyboard focus, disabled
  states and accessibility labels are consistent. Review new controls in the
  running app at 1280×800 and 1024×640, including a keyboard pass.

- **D6.8 A control’s appearance tells you what clicking it does.** Use the
  same role, shape, and resting cues everywhere that kind of control
  appears. Choose an existing shared widget and theme tokens. Add shared
  variants when a new role is needed.

  | Role | Appearance and behaviour |
  |---|---|
  | Primary action | Filled cel blue button for the main action in the current panel or dialog. |
  | Secondary action | Neutral button for other commands. |
  | Destructive action | Shared button or menu style with a clear verb and the destructive token. |
  | Icon action | Standard icon and hit area, with a tooltip and an accessible name. |
  | Menu trigger | A dropdown cue for contextual triggers. The menu bar uses its shared menu-label style. |
  | Tab or selectable row | Shared tab or row style with a persistent selected state. |
  | Toggle or choice | Checkbox, radio, or toolbar toggle with a visible on or selected state. |
  | Link | Link styling with a visible underline at rest. Activates a destination. |
  | Plain text | Label or body styling for information. |

- **D6.9 Make states recognisable.** Enabled controls have a resting cue
  that works with a pen and on touch. Hover, keyboard focus, and press give
  distinct feedback. Focus uses a visible outline, and selection or an on
  state persists after the pointer leaves. Disabled controls retain their
  shape, use the disabled token, and cannot be activated. Use a check,
  underline, fill, or outline alongside colour so states remain distinct
  without relying on hue alone. Preserve the hit area and layout as visual
  states change.

- **D6.10 Each family of control has its own look, and its colour follows
  what it means.** Controls that do different things never look alike.
  From strongest to quietest:

  | Family | What clicking does | Look |
  |---|---|---|
  | Main action | Does the thing the panel is for (Export, Apply) | `accent.select.fill`, white text. At most one in view. |
  | Current tool | Picks the tool you draw with | `accent.select.fill` behind the icon, in the Tools toolbar only. |
  | Toggle | Turns something on or off and stays (Render effects, onion skin) | Off: a button at rest (`bg.raised`, or no fill for icon buttons). On: `accent.select.tint` with a 1 px `accent.select` edge, text and icon unchanged. |
  | Switch (one of two to four) | Picks one option (Vector / Textured Vector / Pixel) | One sunken track (`bg.input`) holding every option, so they read as a group; the chosen one on a `bg.thumb` thumb with a 1 px `line.strong` rim, in primary text; the others in secondary text. |
  | Button | Does something once (Reset zoom, Done) | `bg.raised`, `bg.hover` on hover, primary text. No blue. |
  | Menu trigger | Opens a menu (Bookmarks, Lens) | A button with a dropdown mark. |
  | Tab | Changes what a panel shows (Camera, Drawing, Node) | No fill when inactive, secondary text; the active tab on `bg.raised`, joined to its panel. Never blue, apart from the focused view's 1 px outline. |
  | Row | Picks an item in a list or menu | `bg.hover` on hover; selected: `accent.select.tint`, primary text. |
  | Check or radio | Sets an option in a form | The box or dot filled with `accent.select.fill` when on. |

  So a solid cel blue means "the thing to do" or "the tool in your hand",
  a blue tint means "on" or "selected", a track means "one of these", and
  grey means "do this once". Shared widgets carry these looks
  (`widgets::primary_button`, `widgets::toggle_button`,
  `widgets::segmented` and `form::choice`, `icons::button` and
  `icons::tool_button`); a new control uses one of them, or adds a shared
  variant here first. The phone page follows the same families.

---

## 7. Icons

- **D7.1 Our own icon set**, drawn in code
  (`crates/symphony-ui/src/icons.rs`) so it stays sharp at any scale.
  **No emoji, and no Unicode symbols used as icons.** No third-party
  icon fonts mixed in.
- **D7.2 Drawing grid.**
  - 16×16 units, with 2 units of padding.
  - Strokes are 1.5 units with round caps and joins. Check the 16 px toolbar glyph beside its 20 px tool-strip version. Keep enclosed spaces open at the smaller size.
  - Compare related actions side by side. Directional pairs share geometry, and each drawing tool has a recognizable working tip.
  - Outline style. Solid fill only where it *means* something: play,
    record, a set keyframe, an active state.
- **D7.3 Colour.**
  - At rest: `text.primary`.
  - Active or toggled on: white on `accent.select.fill`.
  - Disabled: `text.disabled`.
  - Destructive tools may tint red only while in use.
- **D7.4 One icon, one meaning.** If two actions share an icon, one of
  them is wrong. The same action uses the same icon everywhere.
- **D7.5 Every icon button has a tooltip:** "Name (shortcut)", plus a
  short line of what it does if the name isn't obvious.
- **D7.6 Metaphors from animation.** Prefer animation objects (pegs,
  light table, exposure sheet, pencil) over generic software symbols.
- **D7.7 New icons** are added to the icon sheet (debug view, *Help →
  Icon sheet*) and reviewed next to the existing ones before merging.

---

## 8. Interaction

- **D8.1 Pen first.** Every canvas action works with the pen alone. There
  is no hover-only information, because a pen hovering above a screen
  tablet isn't reliable.
- **D8.2 Instant feedback.** Ink appears within the same frame as the pen
  sample. Any UI response takes less than 100 ms. Anything slower runs in
  the background with visible progress and a Cancel button
  ([ENGINEERING.md](ENGINEERING.md) E5).
- **D8.3 No blocking dialogs** while drawing or playing back. Dialogs are
  for setup, not for work.
- **D8.4 Undo, don't ask.** Destructive actions are undoable and never ask
  "Are you sure?". Confirmation is only for things that *can't* be undone,
  such as deleting files on disk.
- **D8.5 Visible modes.** Any mode that changes what an action does
  (Animate mode, onion skin, a locked layer) shows on screen all the time
  while it's on, in its token colour.
- **D8.6 Escape cancels** the current gesture or popup, and never does
  anything destructive.
- **D8.7 Discoverable.** Every action is in a menu, and the menu shows its
  shortcut. Shortcuts are speed-ups, never the only way.
- **D8.7a Small sets of modes.** Use the shared sliding selector for up to
  four choices. Stack the segments in a narrow panel. Put sibling actions
  such as Attach drawing and New drawing on the same row when they fit.
- **D8.8 Scrubbable numbers.** Every numeric field can be dragged to
  change it, typed into, and reset (double-click or a reset button).
- **D8.9 Selection is consistent.**
  - Click selects.
  - Shift extends.
  - Cmd/Ctrl toggles.
  - The selected item is the same across views: select a layer in the
    Timeline and it's selected in the Xsheet, the Node view and Layer
    Properties.
- **D8.10 Clicking an empty cell or empty canvas does the obvious thing.**
  For example, drawing on an empty cell creates the next drawing.

- **D8.11 Cursors show what will happen.** Over the canvas, Symphony
  draws its own cursor:
  - A crosshair at the exact hotspot, with a small icon of the active tool
    beside it. Both are drawn white over a dark outline, so they read on
    paper and on the grey surround.
  - When a shortcut or modifier changes what the pen does, the cursor
    changes at once, like Harmony's:
    - Space shows the Hand.
    - Shift+Space shows Rotate.
    - Option/Alt with the Zoom tool shows zoom out.
    - The pen's eraser end shows the Eraser.
    - A locked layer shows a "no" sign.
  - **Brush size cursor** (Preferences, as in Harmony): drawing tools add
    a circle the size of the brush. The Eraser always shows its circle.
  - Outside the canvas, the OS cursor is used as normal.

---

## 9. Motion

- **D9.1 Make the interface feel interactive.** Use small animations
  to give actions a satisfying response. A node connector can follow
  a drag, acknowledge a valid connection, and settle when it snaps
  into place. Tabs, toggles, and docking targets can respond just as
  deliberately. Keep motion close to the interaction and let it settle
  when the action ends. Brief transitions move most of the way within
  240 ms. Things that move or change size ride springs, as on iOS: a
  spring keeps its speed when its target changes mid-flight, so a
  reversal turns round instead of stopping dead, and it comes to rest
  gently (within about half a second) instead of at a fixed end.
- **D9.4 One motion per kind of action** (`symphony_ui::motion`), never
  written ad hoc, so the same action always moves the same way:
  - **Appear** (140 ms, ease-out): something opening. A plain fade: it
    doesn't grow, rise or slide.
  - **Dismiss** (110 ms, ease-in): something closing, the reverse of Appear,
    and quicker.
  - **Expand** (spring, no bounce): something changing size, like a list
    gaining results or a panel growing.
  - **Select** (snappy spring, barely a bounce): a selection or state changing, like
    tabs and toggles. Colours blend. The highlight itself slides only on
    window tabs and on switches of two or three choices (Vector / Textured
    Vector / Pixel). With four or more, or in tool strips and lists, it
    moves at once.
  - **Settle** (spring with a small overshoot): something landing
    in place, like a docked view, a snapped divider or a dropped item.
  - **Reflow** (a smooth spring, no overshoot): a layout
    rearranging for its room (Tristan, 2026-12-16: "smooth and buttery
    like iOS"). A row's control glides from beside its label to under it,
    two columns slide into one, and a bar that folds into a menu fades into
    its new shape. A view changes layout as one, like an iPhone changing
    size class, not section by section, and moving blocks keep the layout
    they end in, so text doesn't rewrap as it travels. Breakpoints hold until the width is 12 px past them
    (`adaptive::HYSTERESIS`), so a scrollbar coming and going can't make a
    layout flicker. Views draw inside `adaptive::scope`; new adaptive
    layouts use `Fit::of`, `adaptive::wider`/`past`, `adaptive::columns`
    and `adaptive::fade_on_change` instead of comparing widths directly.
- **D9.2 Motion never delays input.** An animation in progress never
  holds back a click or a stroke.
- **D9.3 Make interface motion optional.** Respect Preferences →
  Interface → Interface effects, the interface animation setting, and
  the OS reduce-motion setting. When motion is off, show the same
  feedback and final state immediately using static cues. An active
  connector or valid drop target remains identifiable without animation.

---

## 10. Words

- **D10.1 Harmony's vocabulary** for Harmony concepts: Peg, Drawing,
  Column, Exposure, Xsheet, Timeline, Composite, Display, Write, Onion
  Skin, Line Art, Colour Art, Palette, Swatch, Deformer, Pivot, Keyframe.
  New Symphony-only concepts get plain names. The project glossary lives
  in [RESEARCH.md](RESEARCH.md).
- **D10.2 Buttons start with a verb** and say exactly what happens:
  "Save scene", not "OK". An action keeps the same name everywhere: the
  menu item, button, tooltip, undo entry and message all match.
- **D10.3 Errors** say what happened and how to fix it, in plain words,
  with no apology and no vagueness. For example: "Couldn't save
  MyScene: the disk is full. Free some space and save again."
- **D10.4 Empty states invite action.** For example: "Draw here to create
  drawing 1."
- **D10.5 No filler, no jokes, no exclamation marks** in the UI.

---

## 11. Profiles: Harmony and Symphony

- **D11.1** Two profiles, with Symphony selected for new installs and both available in
  *Preferences → Workflow*:
  - **Harmony**: shortcuts and workflows as the latest Harmony does them.
  - **Symphony**: plain-letter tools with shortcuts scoped to the view under the pointer.
- **D11.2** Both profiles are always complete and fully working. A
  Symphony improvement never removes the Harmony way.
- **D11.3** Every Symphony-only difference is listed in §11.1 below, with
  its reason, so there's one place that shows how the two profiles
  differ.
- **D11.4** The profile affects **behaviour** (shortcuts, gestures, tool
  defaults, workflows). It never changes **how the app looks**, so both
  profiles share one visual identity.
- **D11.5** Users can override single shortcuts on top of either profile.
  Their overrides are stored separately and survive profile switches.

### 11.1 Symphony profile differences
| Area | Harmony profile | Symphony profile | Why |
|---|---|---|---|
| Redo on macOS | Control+Shift+Z (as Harmony 27 documents) | Cmd+Shift+Z | Matches every other Mac app |
| Tool keys | Harmony bindings | S Select, B Brush, E Eraser, L Line, T Text, P Paint, C Cutter, G Close Gap, D Dropper, N Line Editor, X Transform, H Hand, Z Zoom | Use mnemonic keys in Drawing and Camera |
| Zoom | Harmony bindings | 1 zooms in and 2 zooms out in Drawing, Camera, and Node | Use the same gesture across viewports |
| Plus and minus | Change exposure | Resize the brush in Drawing and Camera, change exposure in Timeline and Xsheet | Apply the adjustment to the view under the pointer |
| Search | Tab | Tab | Open Search from the workspace |
| Drawing and Camera | Harmony bindings | Shift+P Repaint, U Unpaint, Y Paint Unpainted, O Onion Skin, M Mirror, I Show selected points, V Preview art layers. Camera also uses Shift+R to toggle rendered effects. | Keep common drawing and preview actions near their names |
| Timeline and Xsheet | Harmony bindings | A Auto-key, C Clone, D Duplicate, I Insert in-between, K Set key, Shift+K Delete key, L Add layer, N New drawing frame, V Layer visibility | Reuse letters in the timing context |
| Node | Menus and Search | A Arrange, P Properties, R Reset view, V Render preview | Keep graph editing shortcuts inside the graph |
| Hold a letter and scroll (Drawing, Camera) | Plain scrolling only (the letters keep Harmony's meaning) | Hold R radius (size), M smoothing, W hue (colour wheel), I intensity (saturation), V value (lightness), O opacity, F frame, and scroll or drag. No letter is a tool's key; O, M, I and V share with on/off toggles, whose tap runs on key-up unless the key was used to adjust. Colour changes make a new colour | One-handed value changes over the art, with a pen as well as a wheel, without costing any tool its temporary hold |
| Hold a tool key | A tool key picks the tool and keeps it | The key picks the tool on press; a tap keeps it, a hold (0.4 s, or drawing while it's down) goes back to the previous tool on release, after any stroke in progress. Holds nest; picking another tool during a hold wins. While the key is down over the canvas the wheel sizes a drawing tool (Brush, Pencil, Line, Eraser), zooms with Zoom and turns the view with Hand; the drag still uses the tool. The Zoom tool also zooms by dragging | Erase or select for a moment without losing the brush, as in other art apps |
| Quick colour picker | Search (Harmony has no such popup) | Q opens a picker at the pointer, its marker under the pointer, that makes a new colour from the current one. Tap Q to keep it open (Q, Esc or a click outside closes it); hold Q to pick and let go to close | Pick a new colour without leaving the canvas, like other art apps; never repaints existing art |
| Smart Charts (while a chart is edited) | Search and the point bar (Harmony has no Smart Charts) | Shift+B Key or breakdown, Shift+H Hold, [ and ] move the chart a frame earlier or later, arrows nudge the point (Shift: 10). Esc finishes. | Chart actions where the chart is, without the bar |


---

## 12. One look on every OS

- **D12.1 Same pixels everywhere.** Symphony draws its whole UI itself
  with bundled fonts and its own icons. It never uses OS widgets, OS
  fonts or OS themes inside the window, so macOS, Windows and Linux look
  identical.
- **D12.2 Differences are deliberate and listed here:**
  - Modifier names and keys: Cmd and Option on macOS, Ctrl and Alt
    elsewhere. Each profile maps Cmd to Ctrl automatically.
  - Window buttons: left on macOS, inside our top bar. Right on Windows and
    Linux, in the OS frame.
  - File open and save dialogs are the OS's own, because people know
    them.
  - Scrolling, pointer acceleration and display scaling follow OS settings.
- **D12.3 The window frame is always dark.** We ask the OS for its dark
  frame, so there's never a white title bar on Windows or Linux next to the
  dark UI.
- **D12.4** Screenshots for design review come from the app's own
  screenshot mode (`scripts/screenshot.sh`), and the same scene renders
  the same on every OS.

## 13. Accessibility

- **D13.1** Contrast as in D4.4. Colour is never the only signal (D4.5).
- **D13.2** Everything can be done from the keyboard outside the canvas,
  with a visible focus ring (`accent.select`, 2 px).
- **D13.3** UI scale from 75% to 200% (D6.6).
- **D13.4** Left-handed setups work: the Tools toolbar can dock right,
  and nothing assumes a side.

---

## 14. Performance as design

Speed is part of the design (P1). Budgets are in
[ENGINEERING.md](ENGINEERING.md) E6. A feature that breaks a budget isn't
finished.

- **D14.1 Give the artist’s current action priority.** Show fresh ink,
  the result of a handle drag, or the pose at the new playhead before
  rendering nearby frames or refreshing thumbnails. Let background jobs
  yield when drawing, dragging, or scrubbing needs the same resources.
- **D14.2 Update the part that changed.** Reuse valid render results and
  recompute only affected regions and their dependencies. Account for
  effects that extend or move pixels beyond the original edit, including
  blur and distortion. Prioritize the visible Camera area and the active
  drawing, handle, or matte.
- **D14.3 Adapt preview quality during interaction.** A cheaper pass is
  useful for expensive effects during a drag or scrub when it preserves
  the cues the artist needs, such as a matte edge they are placing.
  Give visually important changes priority over refinement. Settle
  paused previews at full quality and keep them consistent with export.
- **D14.4 Match work to the hardware.** Keep input and immediate feedback
  on a short path. Move downloads, disk reads, and decoding off that path.
  Use the GPU for parallel pixel work where profiling shows an advantage
  after transfers. Size background work to leave resources for interaction.
- **D14.5 Review slow cases as well as typical ones.** Measure cold launch
  to a usable Welcome screen, pen-to-visible-ink latency, and scrub-to-pose
  latency in a busy shot. Repeat while downloading or exporting to catch
  hitches that average frame rate can hide.


---

## 15. Review checklist (every UI change)

- [ ] Only theme tokens are used, with no colour literals (D4.1).
- [ ] Any new colour pairing is contrast-checked (D4.4).
- [ ] Sizes are on the 4 px grid and use the standard sizes (D6).
- [ ] Areas separated by tone, not boxes (D3.7, D3.8). No new chrome buttons.
- [ ] Properties forms use shared rows and section order, and stay usable
      when docked narrow, floated, and scaled (§3.3).
- [ ] Looks the same on all three OSes, or the difference is listed in D12.2.
- [ ] Icons are from our set, on the grid and tooltipped. No emoji (D7).
- [ ] Works with the pen alone. Nothing is hover-only (D8.1).
- [ ] Undoable, and named the same everywhere (D8.4, D10.2).
- [ ] The action is in a menu, with its shortcut shown (D8.7).
- [ ] It lives in one place, the one Harmony uses or the menu, view or
      Preferences page whose subject it shares, and everywhere else uses
      the same name (§3.4).
- [ ] A settings panel follows §3.5: header, how, essentials first, rows
      from `symphony_ui::form`, sections that fold, no Apply button.
- [ ] Shortcuts are defined for both profiles. Any Symphony difference is
      logged in §11.1.
- [ ] Clickable controls reuse the shared style for their role. Check that
      labels, links, selection, keyboard focus, and disabled controls are
      distinguishable (D6.8–D6.9).
- [ ] Words: sentence case, Harmony vocabulary, verb-first buttons (D5.3, D10).
- [ ] Small animations respond to interactions. Check the same feedback
      with Interface effects and motion disabled (D9.1–D9.3).
- [ ] Nothing blocks input, and slow work runs in the background (D8.2).
- [ ] Waits follow §17: acknowledged at once, spinner past 150 ms, words and progress past 1 s, Cancel past 3 s.
- [ ] No generative AI. Any assisted tool is labelled, opt-in, and behind the switch (§16).
- [ ] Checked against the latest Harmony behaviour
      ([CLEAN-ROOM.md](CLEAN-ROOM.md)).

---

## 17. Feedback and waiting

Waiting is fine. Waiting *without knowing anything is happening* is not.
Every action shows that it was received, and every wait shows what's
happening and roughly how long is left.

### 17.1 Response times
| Time since the action | What the user must see |
|---|---|
| ≤ 100 ms | The direct result, or a visible acknowledgement where they acted (button pressed, row highlighted, cursor changed). |
| > 150 ms | An activity indicator **where the work was triggered**: a spinner on the button, in the view, or in the status bar. Never earlier, so fast actions don't flicker (E5.4). |
| > 1 s | **What** is happening, in words ("Opening Walk", "Rendering frame 12 of 48"), and determinate progress whenever the work can be counted. |
| > 3 s | A **Cancel** button, and elapsed time or time remaining. |
| Startup | Aim to show a usable Welcome screen within 200 ms. If essential work delays it, show the current startup step. |

### 17.2 Rules
- **D17.1 Never freeze.** The UI keeps answering while work runs. Slow
  work runs in the background (ENGINEERING E5.2). If something has to
  block, it shows a loading screen first, never a frozen frame.
- **D17.2 Say what's happening, in words.** A spinner alone isn't enough
  past one second. Name the step with the verb the user chose ("Opening",
  "Saving", "Exporting"). Mention counts if there are any.
- **D17.3 Determinate when possible.** If the work can be counted
  (frames, files, crates), show a progress bar that fills. Only use an
  indeterminate spinner when the total really can't be known.
- **D17.4 One look for waiting.** There is one Symphony spinner and one
  progress bar (in `symphony-ui`). They're drawn in **cel blue** (active),
  never amber (amber is time, D4.1). The spinner turns at a steady,
  calm speed.
- **D17.5 Background work stays visible.** Saving, autosave, export and
  imports show in the **status bar's activity area**, with spinner, label
  and progress, for as long as they run, even while the user keeps
  drawing.
- **D17.6 Confirm the finish.** When background work ends, the status bar
  says so briefly ("Saved Walk", "Exported 48 frames"), then quietly
  clears. Failures stay until read and use plain words (D10.3).
- **D17.7 Loading screens are designed screens,** not empty windows: the
  Symphony name, the current step in words, a progress bar or spinner,
  and elapsed time once it passes 3 s. Same tokens, fonts and spacing as
  the rest of the app.
- **D17.8 Placeholders over blank space.** While a view's content loads
  (a thumbnail, a big drawing), show its frame with a quiet placeholder
  and a spinner, so the layout doesn't jump when it arrives.
- **D17.9 Reduced motion.** With the OS "reduce motion" setting, spinners
  become a static "Working" label with pulsing removed. Progress bars
  still fill (D9.3).
- **D17.10 Motion here is allowed.** Loading indicators are the one
  continuous motion while waiting, because they
  answer the user's action and show it's still alive.
- **D17.11 Make startup useful in stages.** Enable Create and Open
  as soon as the Welcome screen can accept input. Use the time an artist
  spends in Welcome to warm the renderer and load recent-project previews.
  On opening a scene, give its current frame priority. Load nearby frames,
  thumbnails, and other secondary content as resources become available.
  Run optional downloads in the background when possible, with progress
  available where the artist requested them.
- **D17.12 Let visible progress reflect real work.** Reveal usable content
  as it becomes ready and keep its layout stable. For waits that need a
  dedicated screen, update the step or count as work completes. Keep the
  feedback calm, legible, and consistent with reduced-motion settings.

## 16. AI

The full policy for artists is in [AI-POLICY.md](AI-POLICY.md).

- **D16.1 No generative AI and no LLMs.** Nothing in Symphony generates
  images, drawings, colours, poses, in-betweens or text. This rule can't be
  overridden by a profile, a setting or a plugin shipped with Symphony.
- **D16.2 Assisted tools are opt-in.** A tool that uses a trained model is
  off until the artist turns it on, and **Preferences → Drawing → Use no AI** (on
  by default) disables all of them at once.
- **D16.3 Always labelled.** An assisted tool carries an "Assisted" tag in
  its tooltip, its Tool Properties header and its menu item, and is listed
  in AI-POLICY.md with what the model does.
- **D16.4 Provenance is visible.** Scene info shows **No AI used**, or lists
  the assisted tools used on that scene. Artists never have to dig for it.
- **D16.5 Plain algorithms aren't labelled as AI.** Flood fill, gap
  closing, smoothing, tracing and interpolation work with the switch on,
  and are never marketed as "smart" or "AI".

---

## Sources and notes
- Process inspired by Anthropic's *frontend-design* skill (a small token
  system decided before building, restraint, writing rules), adapted from
  web pages to a desktop creative tool.
- Dark UI practice: avoid pure black and pure white text, meet WCAG
  contrast, use few accents, keep the content first.
- Contrast ratios in §4.1 were computed with the WCAG 2.x relative
  luminance formula.
