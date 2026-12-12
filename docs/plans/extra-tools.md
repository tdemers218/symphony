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
| Plugin | New tools, views or importers. WebAssembly only, in a sandbox, with permissions you grant (read the scene, change the scene, files, network). Never native code. | Yes, sandboxed | 3 |

Data-only kinds can't harm a computer, so they're safe to offer
unreviewed. Plugins can only arrive once the sandbox and permission
prompts exist, and they'll start reviewed-only.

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
- Plugins (phase 3): where their kind of command belongs (DESIGN §3.4).

## Not yet

- Nodes from groups with exposed settings (a group shown as one node).
- Phase 3: the WebAssembly plugin sandbox.
- Updates: an installed extra doesn't update by itself yet. Reinstall to
  update.
- Rigs (skeletons and bones) and drawings in shared groups.
