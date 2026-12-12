# AI in Symphony

Symphony is made for artists who draw their own work. This page says
exactly where AI is and isn't used, so you never have to guess.

## The short version
- **Symphony has no generative AI and no chatbots or language models (LLMs).**
  It never makes images, drawings, colours, poses, in-betweens or text for
  you, and it never will.
- **Symphony has one assisted tool**, Height Map's Estimate (below). It
  does nothing until you turn AI on and download its model.
- If we ever add an *assisted* tool, one that uses a trained model to
  help with a chore (for example suggesting which zones to fill with which
  colour), it:
  - runs entirely on your computer and never sends your work anywhere,
  - is never trained on your art, and never learns from it,
  - is **off until you turn it on**,
  - is clearly marked wherever it appears,
  - is listed on this page with what it does and how.
- One switch, **Preferences → Drawing → Use no AI**, turns off every assisted
  tool at once. It's on by default.
- Each scene records whether any assisted tool was ever used on it. If
  none were, the status bar shows **No AI used**, and that record goes
  with the file, so you can show your work is entirely yours.
- Models are never bundled. Each is downloaded only when you click
  **Download** on Preferences → Extra tools, straight from its publisher,
  checked against a fixed SHA-256, and **Remove** deletes it again.
- Some models are licensed for **non-commercial work only**. Symphony
  offers them because they can be better, but says so on the download
  button, on the model, in the node using it, and in the status bar. A
  scene one works on is marked **non-commercial model** for good, so it
  isn't sold or used for paid work by mistake. The Symphony app itself
  stays free for any use.
- Anything Symphony hasn't reviewed, or that uses AI, is an **extra**
  (Preferences → Extra tools): a separate download you choose, never
  part of Symphony itself. An extra that uses AI must say so, is labelled
  **Uses AI** before you install it, and does nothing while Use no AI is
  on. Shared node groups are data only and can't contain AI. See
  [docs/plans/extra-tools.md](plans/extra-tools.md).

## Code nodes and your own assistant
Code nodes are small programs you write
([docs/manual/nodes.md](manual/nodes.md#code-nodes)). Most artists don't
code, so the code editor helps you ask **an assistant of your choosing**
(ChatGPT, Claude, Claude Code, Codex…) to write one:

- **Assistant → Copy request** puts the language guide and your code on
  the clipboard, as text. You paste it wherever you like.
  **Paste answer** takes the code back out of the reply.
- **Work on it in a folder** puts the code and the guide in a folder on
  your computer for a coding agent you run yourself, and Symphony
  reloads what it saves.

Symphony sends nothing anywhere and has no assistant inside: these only
move text through your clipboard and your files. What the code does is
plain arithmetic on pixels, the same however it was written. The **No AI
used** record covers Symphony's own assisted tools; it can't know who
wrote a code node's code, so if that matters for your work, keep track
of it yourself.

## What isn't AI
Many tools in an animation app are ordinary algorithms that follow fixed
rules, with no trained model involved. These are **not** AI, and they work
even with the switch on:
- Filling a closed area with paint (flood fill), closing small gaps.
- Smoothing and stabilising your strokes.
- Turning a scanned drawing into vector lines with a tracing algorithm.
- Interpolating keyframes, deformers, onion skin, effects and compositing.
- Lip-sync that analyses the sound wave with signal processing, if we
  build it that way. If a trained model is ever used instead, it becomes
  an assisted tool under the rules above.

## Assisted tools list
| Tool | What the model does | Runs where | Since |
|---|---|---|---|
| Height Map → Source → **Estimate** | [Depth Anything V2](https://github.com/DepthAnything/Depth-Anything-V2) guesses how near each part of the picture is. Pick one size: Small (Apache-2.0, 99 MB, any use), or Base (390 MB) or Large (1.3 GB), which are CC-BY-NC-4.0: **non-commercial work only**. The node turns that into height, normals or shading you can adjust, and Custom, Inflate and Bevel do the same job without it. | Your computer's processor, through [candle](https://github.com/huggingface/candle) | The preview after 0.1.0-preview.4 |

## Why
Animators deserve tools that respect their craft and their ownership. Some
studios, festivals and clients ask artists to confirm they used no AI.
Symphony makes that easy to answer honestly.
