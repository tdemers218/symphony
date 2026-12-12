# Symphony Manual

Symphony is a free, open-source 2D animation app. You draw frame by frame
or build rigs, time the animation in a Timeline or Xsheet, and composite
the shot in a node graph. It works the way Toon Boom Harmony works, so
Harmony habits carry over. It's built from Harmony's public documentation
and isn't affiliated with Toon Boom.

Symphony is in **preview**. What this manual describes is in the current
preview build. Anything that isn't built yet is marked **Planned**, and
[Planned features](planned.md) lists all of it in one place.

## Where to start

| If you want to… | Read |
| --- | --- |
| Install Symphony or update it | [Install and update](install.md) |
| Make a short animation from scratch | [Your first animation](first-animation.md) |
| Find your way around the window | [The workspace](workspace.md) |
| Draw, ink and paint | [Drawing](drawing.md) and [Colour and paint](colour.md) |
| Time drawings and add in-betweens | [Timing](timing.md) |
| Move artwork with keys, pegs and the camera | [Keys, pegs and the camera](animating.md) |
| Rig a character with bones | [Rigs and deformers](rigging.md) |
| Plan motion with timing charts | [Smart Charts](smart-charts.md) |
| Add effects or build the node graph | [Node view and effects](nodes.md) |
| Write your own effect, or have an assistant write it | [Code nodes](nodes.md#code-nodes) |
| Find and share node groups and tools | [Extra tools](workspace.md#extra-tools) |
| See what Symphony has that Harmony doesn't | [Only in Symphony](harmony.md#only-in-symphony) |
| Bring files in or render a movie | [Import and export](import-export.md) |
| Look up a key | [Keyboard shortcuts](shortcuts.md) |
| Switch from Harmony | [Coming from Harmony](harmony.md) |
| Know where your work is saved | [Projects, saving and recovery](projects.md) |
| Set up a drawing tablet | [Pens and tablets](tablets.md) |

## Three things worth knowing first

- **Search does almost everything.** Press `Tab` and type what you want:
  an action ("insert 3 frames"), a node ("blur"), a layer, a colour or a
  brush preset. Results for the view under the pointer come first. If
  you don't know where something is, search for it.
- **Two shortcut profiles.** The **Symphony** profile (the default) uses
  plain letters that depend on the view under the pointer. The
  **Harmony** profile uses Harmony 27's default shortcuts. Switch in
  **Edit → Preferences → Workflow and shortcuts**.
- **Your work is autosaved.** If Symphony closes unexpectedly, it offers
  to recover what you hadn't saved the next time it opens. See
  [Projects, saving and recovery](projects.md).

## Platforms

Symphony runs on macOS, Windows and Linux, with pen pressure and tilt on
all three: through the tablet driver on macOS, Windows Ink on Windows,
and Wayland or X11 on Linux. See [Pens and tablets](tablets.md).

## Help and feedback

- Report bugs and ideas on [GitHub Issues](https://github.com/tdemers218/symphony/issues).
- This manual is also built into Symphony: **Help → Manual**, or search
  for a topic with `Tab`.
- The pages are plain Markdown in the
  [repository](https://github.com/tdemers218/symphony/tree/main/docs/manual).
  Corrections are welcome as pull requests.
