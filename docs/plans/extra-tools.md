# Extra tools

Anyone can make and share additions to Symphony: node groups, new nodes,
and later plugins. They're published on GitHub and found from inside
Symphony, under **Preferences → Extra tools**: a browser that lists them
when it opens, with a filter, All / Installed, Download and Remove.
Symphony's own optional models (Height Map's Estimate) are listed there
too, like any other extra. The **Use no AI** switch lives in
Preferences → Drawing.

## The rule

Symphony ships only what Tristan has reviewed, with no AI in it (P7,
[AI-POLICY.md](../AI-POLICY.md)). Everything else is an **extra**: a
separate download you choose, see labelled, and can remove at any time.
An extra that uses AI follows the **Use no AI** switch, which stays the
one switch that turns every AI part off.

Each extra shows three facts before you install it:

| Fact | Values |
| --- | --- |
| Review | **Approved**: reviewed by Symphony at this exact version. **Not reviewed**: anyone's, use at your own judgement. |
| AI | **Uses AI** or nothing. Extras that use AI do nothing while Use no AI is on, and scenes they touch are marked in the status bar. |
| Licence | As the author states it, with **Non-commercial only** called out. |

## Kinds

| Kind | What it is | Runs code? | Phase |
| --- | --- | --- | --- |
| Node group | Built-in nodes, their settings, keys and connections, saved together. Inserts as a group card. | No, data only | 1 (built) |
| Model | A file an assisted tool uses (Height Map's Estimate). Uses AI. | No; Symphony's own code runs it | 1 (moved here) |
| Node | A node written from scratch in code (`code.glsl`): a per-pixel effect in Symphony's GLSL-style language (crates/symphony-code), with keyable settings, a panel laid out by its comments (labels, help, sections, menus), points to drag on the Camera view, and up to four inputs. The language can't reach files, the network or the system, and loops have a ceiling; code that doesn't compile isn't installed. | Code, sandboxed by the language | 2 (built) |
| Motion | A motion for a peg written in code: wiggle, orbit, follow… Pegs are the motion nodes; this adds to them. Same language and editor as code nodes. | Code, sandboxed by the language | 2b (next) |
| Plugin | New tools, views, panels, importers and exporters, and nodes that read or change the scene. WebAssembly only, in a sandbox, with permissions you grant. Never native code. | Yes, sandboxed | 3 |

Data-only kinds can't harm a computer, so they're safe to offer
unreviewed. Plugins can only arrive once the sandbox and permission
prompts exist, and they'll start reviewed-only.

## Phase 2b: pegs, expanded

**Status (2026-12-12):** the motion list, Orbit, Bounce, Pendulum, Spin,
Spring, Follow, Look at and Bake are in (`symphony-core/src/motion.rs`,
`Graph::linked_motion`, `Graph::bake_motions`). Shake is a motion
too (`MotionKind::Shake`); scenes that kept it in the peg's old `shake`
field load it as the first motion (`PegFile`). Wiggle is Shake. A spring replays
the last 72 frames from rest, with springs above it left out of the
replay, so chains stay linear in cost. Code motions are in too:
`symphony_code::compile_motion` with `position/angle/scale/depth`
functions, `MotionKind::Code(CodeNode)`, and the code editor opens a
`CodeTarget::Motion`. Next: expressions; sharing motions as extras.

Pegs already are Symphony's motion nodes: they move what's under them,
stack, key, follow Smart Charts and shake. So motion grows inside the
peg rather than as a new node kind, and every rig, chart and Harmony
habit keeps working.

- **Motions on a peg**: a list on the peg, applied in order on top of
  its keys, each with keyable settings (Function view curves, as code
  node settings have): **Wiggle** (smooth noise), **Orbit**, **Bounce**,
  **Pendulum**, **Spin**, **Spring** (follow-through: lags and overshoots
  when what's above it moves), **Follow** (another node's position) and
  **Look at**. Today's Shake becomes the first motion; old scenes load
  as before.
- **Your own motion in code**: a Code motion runs `motion move()` in
  the code-node language, once per frame, returning `position`,
  `angle`, `scale`, `pivot` and `depth`. Same editor, Assistant menu,
  `symphony code` checks and guide, so artists can have an assistant
  write one. Shared on GitHub as an extra of kind `motion`.
- **Expressions per function**: any peg function (X, Y, angle, scale)
  can be keys or a one-line expression (`sin(time * 2.0) * 30.0`),
  like Harmony's expression columns, with the same checks.
- **Bake to keys**: right-click → Bake turns motions and expressions
  into plain keys on every frame, for Harmony export or hand-tweaking.
- **How**: `PegParams` gets `motions: Vec<Motion>`; they're applied in
  `Graph::world_transform`, so the Camera view, export, the 3D view,
  bones and charts all see them with no new path. symphony-core takes
  a dependency on symphony-code for Code motions and expressions.
- **Tests**: each motion's shape over frames; Spring settles; a Code
  motion matches its built-in twin; Bake matches the live peg on every
  frame; old scenes with Shake load unchanged.

## Phase 3: plugins

What a built-in node, tool or view can do, a plugin can do: its own
tool with its own pointer logic on the canvas, its own panel with
buttons and lists, nodes that make or change drawings, importers and
exporters, and commands in the menus and Search.

- **Runtime**: WebAssembly through `wasmtime`, with fuel and memory
  limits so a plugin can't freeze or exhaust Symphony. It runs off the
  UI thread; the UI thread only paints what it hands back (P-rule: the
  UI never freezes).
- **API** (a `symphony-plugin` crate and a WIT interface, so plugins
  can be written in Rust, C, Zig, AssemblyScript…):
  - *Scene*: read layers, drawings, nodes, keys and the current frame;
    change them through **edits**, which go through `History` like
    every built-in change, so they undo and redo.
  - *Tools*: a tool gets pointer and pen events in scene space
    (position, pressure, tilt, modifiers) and returns edits and
    overlay shapes to draw (lines, points, handles, text).
  - *Panels*: declared, not drawn: rows, sliders, switches, choices,
    buttons, lists and previews built from the same `form` pieces as
    Symphony's own panels (DESIGN §3.5), so plugins look and behave
    like the rest of the app and stay accessible.
  - *Nodes*: a node kind with its own settings (keyable), ports, and a
    render function over images, or a function that returns
    drawings (procedural art, generators).
  - *Commands*: menu items and Search entries, placed by the same rules
    as built-ins (DESIGN §3.4).
  - *Import and export*: a file kind and a reader or writer for it.
- **Permissions**, asked on install and shown on the card, each its own
  switch: read the scene; change the scene; read files you pick; write
  files you pick; network (named hosts only). No permission for
  anything else exists: no processes, no environment, no clipboard
  without a paste.
- **Review**: plugins start reviewed-only (`extras/approved.json`).
  Unreviewed ones come later, behind a clear warning, once the sandbox
  has had outside eyes on it.
- **AI**: a plugin that uses AI says so in its manifest, follows the
  Use no AI switch, and marks scenes it touched (P7). Symphony's own
  assisted tools move to plugins where they fit.
- **Order**: the runtime and the scene API with a tool first (a sample
  "spray" tool), then panels, then nodes, then import/export.

## Publishing

An extra is a public GitHub repository:

- tagged with the topic **`symphony-extra`**, which is how Symphony
  finds it;
- with a **`symphony-extra.json`** at its root:

```json
{
  "name": "Soft glow",
  "kind": "node-group",
  "version": "1.0.0",
  "description": "Bloom, then a warm grade.",
  "author": "someone",
  "licence": "CC0-1.0",
  "uses_ai": false,
  "symphony": "0.1.0",
  "files": ["group.json"]
}
```

- and the files it lists. For a node group, `group.json` is what
  **Save as extra…** writes.

Making one: in the Node view, right-click a group → **Save as extra…**,
choose a folder, then put that folder on GitHub and add the topic.

## Review

`extras/approved.json` in the Symphony repository lists the reviewed
extras, each with the exact commit that was reviewed:

```json
[{ "repo": "owner/name", "commit": "<sha>" }]
```

An approved extra installs from that commit, so a later change by its
author isn't approved until it's reviewed again. Getting on the list is
a pull request to that file.

## Finding and installing

- Opening the page searches the `symphony-extra` topic (once per
  session; **Refresh** looks again). Only the search goes to GitHub.
- Each card shows its kind, where it comes from, Approved or Not
  reviewed, and Uses AI when it does.
- Installed extras are kept in Symphony's folder (`extras/`), not in
  projects. A scene that used a node group keeps its nodes: the extra
  isn't needed to open it.
- **Add from a folder…** installs one from disk, for authors testing
  before they publish.

## Where they show up

- Node groups: **Insert → Extra tools**, and Search ("Add Soft glow").
- Models: the tool that uses them (Height Map → Estimate).
- Motions (phase 2b): in a peg's Node Properties, under **Motion**.
- Plugins (phase 3): where their kind of command belongs (DESIGN §3.4).

## Not yet

- Nodes from groups with exposed settings (a group shown as one node).
- Phase 2b: pegs, expanded (above).
- Phase 3: the WebAssembly plugin runtime (above).
- Updates: an installed extra doesn't update by itself yet. Reinstall to
  update.
- Rigs (skeletons and bones) and drawings in shared groups.
