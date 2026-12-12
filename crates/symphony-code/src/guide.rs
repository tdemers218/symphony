//! Help for writing code nodes with an assistant (ChatGPT, Claude, Claude
//! Code, Codex…): most artists don't code, so the code editor hands their
//! assistant everything it needs, and takes its answer back.
//!
//! Symphony itself has no AI in it (docs/AI-POLICY.md): this only writes
//! text for the artist to give to a tool of their choosing, and reads the
//! code that comes back.
//!
//! [`guide`] is the whole language, built from the same help the editor
//! shows, so it can't fall behind the compiler. The site publishes it, and
//! a folder made for an agent gets it as AGENTS.md.

use crate::tools::{Group, Kind, HELP};
use crate::{Error, EXAMPLES, MAX_INPUTS, MOTION_EXAMPLES};

/// Where the guide is published.
pub const GUIDE_URL: &str = "https://tdemers218.github.io/symphony/code-nodes.md";

const INTRO: &str = "# Writing Symphony code nodes

You are helping an artist write a **code node** for Symphony, a 2D
animation app. The artist may not know how to code: write the whole node
for them, keep it simple, and explain in a sentence or two what each
setting does. Reply with the complete code in one ```glsl block.

A code node is a small program in a GLSL-like language. Its `pixel`
function runs once for every pixel of the picture coming in and returns
that pixel's colour. The language is **not** full GLSL: use only what this
guide lists. The code can't reach files, the network or anything outside
the picture.

## The shape of a node

```glsl
// @name Warm up
// @about Makes the picture warmer.
uniform float warmth = 0.3; // 0..1 @label Warmth

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);   // the input picture at this pixel
    c.r += warmth * 0.2;
    c.b -= warmth * 0.1;
    return c;              // red, green, blue, alpha, each 0 to 1
}
```

## Rules

- `vec4 pixel(vec2 uv)` is required. `uv` runs from (0, 0) at the top left
  to (1, 1) at the bottom right. It returns straight (not premultiplied)
  red, green, blue and alpha, each 0 to 1; values outside are clipped.
- Types: `float` (`int` is the same as float), `vec2`, `vec3`, `vec4`,
  `bool`. Build vectors with `vec3(1.0, 0.5, 0.0)`, `vec4(c.rgb, 1.0)` or
  `vec2(0.5)`. Read parts with `.x .y .z .w` or `.r .g .b .a`, several at
  once (`c.rgb`, `p.yx`), and assign to them (`c.a *= 0.5;`).
- Operators: `+ - * / %`, comparisons, `&& || !`, `a ? b : c`, and `+= -=
  *= /= ++ --`. A float and a vector combine part by part.
- Statements: `if (…) { … } else { … }`, `for (int i = 0; i < 8; i++) { …
  }`, `return`. Each pixel may loop 4096 times in all; past that, loops
  stop.
- Your own functions: write them **above** where they're used, and every
  function returns a value (no `void`). No recursion.
- Constants: `const float TAU = 6.2832;` at the top or inside a function.
- Comments: `//` and `/* … */`.

## Not available (use the replacement)

| Instead of | Write |
| --- | --- |
| `void mainImage(out vec4 fragColor, in vec2 fragCoord)` | `vec4 pixel(vec2 uv) { … return colour; }` |
| `texture(iChannel0, uv)` | `sample(uv)`; `sample2(uv)` to `sample4(uv)` for the other inputs |
| `fragCoord`, `gl_FragCoord` | `pos` (pixels) or `uv` (0 to 1) |
| `iResolution` | `size` |
| `iTime`, `iFrame` | `time`, `frame` |
| `mat2`, `mat3`, `mat4` | the maths written out: `vec2(c * p.x - s * p.y, s * p.x + c * p.y)` |
| `while`, `do`, `break`, `continue`, `switch` | a `for` loop with an `if`, or an early `return` |
| `#define`, `#ifdef` | `const float NAME = 1.0;` |
| arrays, structs, `in`/`out` parameters | separate values, or a function that returns one value |
| `lerp`, `frac`, `fmod` | `mix`, `fract`, `mod` |

## Settings

Every `uniform` is a setting the artist sees in Node Properties, as a
slider, switch, colour, menu or point. Give each a sensible default. What
follows `//` on its line shapes it:

| Write | Does |
| --- | --- |
| `0..1` | The slider's range. Always give floats one. |
| `@label Soft edge` | The name the artist sees. |
| `@help How gradual the rim is.` | A tip when the pointer rests on it. |
| `@choice Round, Wide, Tall` | A menu (float); the value is the item's number from 0. |
| `@point` | A vec2 point the artist drags on the picture, in uv (0 to 1). |
| `@angle` | A float in degrees. |
| `@step 0.5` | What one nudge adds. Declare it `int` for whole numbers. |

`vec3` and `vec4` settings are colours; `bool` ones are switches. A line
`// @section Light` puts the settings after it in a folding section.
Every setting can be animated by the artist; the code doesn't need to do
anything for that.

Lines anywhere in the code describe the node: `// @name …` (its name),
`// @about …` (one line saying what it does), `// @group …` (where it's
listed: Colour, Light and Detail, Stylize…) and `// @inputs Image, Matte`
(its input pictures, up to MAX_INPUTS).

";

const CHECK: &str = "## Checking the code

Symphony checks the code as it's typed. A mistake names its line and
column, says what's wrong and often how to fix it; the node keeps its last
working code meanwhile.

An agent working in a folder can check and try code itself with the
Symphony app's command line (the folder's AGENTS.md names the app's exact
path):

- `symphony code check node.glsl`: prints `Runs` and the settings, or
  `node.glsl:LINE:COLUMN: message`. Exits 1 on a mistake. For a motion,
  it also prints where it moves on a few frames.
- `symphony code render node.glsl in.png out.png [--frame 12] [--set
  name=value …] [--input2 other.png]`: runs the node on a picture and
  saves the result, to look at.
- `symphony code guide`: prints this guide.

Symphony reloads node.glsl whenever it changes, so the artist sees each
version as soon as it's saved.
";

const MOTIONS: &str = "## Motions on pegs

The same language also writes a **motion**: movement a peg makes by
itself, on top of its keys (Add motion → Code in the peg's Node
Properties). Instead of `pixel`, a motion has any of these functions, each
run once a frame, with no arguments:

| Function | Returns | Added to the peg's |
| --- | --- | --- |
| `vec2 position()` | a move in stage pixels; y points down | position |
| `float angle()` | degrees; positive turns clockwise on screen | angle, around its pivot |
| `vec2 scale()` | 1 is unchanged | scale (multiplied), around its pivot |
| `float depth()` | positive moves away from the camera | depth |

Leave out any it doesn't need; it needs at least one. `frame` counts
frames from 1; `time` counts seconds at 24 frames a second, so use
`frame` for timing that must land on exact frames. There's no picture:
`sample`, `uv`, `pos` and `size` don't apply. Settings (uniforms) work as
in a code node, and the artist can key them.

The artist can **Bake** a motion to plain keys, so keep it the same for
the same frame: no state carried from one frame to the next.
";

/// The whole language, for an assistant: rules, every built-in, the
/// settings syntax and working examples.
pub fn guide() -> String {
    let mut out = INTRO.replace("MAX_INPUTS", &MAX_INPUTS.to_string());
    out.push_str("## Built-in values and functions\n\n");
    out.push_str("`x`, `a`, `b` stand for a number or a vector; vectors work part by part.\n");
    for group in Group::ALL {
        let items: Vec<_> = HELP
            .iter()
            .filter(|h| h.group == group && matches!(h.kind, Kind::Function | Kind::Value))
            .filter(|h| h.name != "pixel")
            .collect();
        if items.is_empty() {
            continue;
        }
        out.push_str(&format!("\n### {}\n\n", group.title()));
        for h in items {
            out.push_str(&format!("- `{}`: {}\n", h.signature, h.about));
        }
    }
    out.push('\n');
    out.push_str(CHECK);
    out.push_str("\n## Examples\n\nEach of these runs as it is.\n");
    for (name, src) in EXAMPLES {
        out.push_str(&format!(
            "\n### {name}\n\n```glsl\n{}\n```\n",
            src.trim_end()
        ));
    }
    out.push('\n');
    out.push_str(MOTIONS);
    out.push_str("\n### Example motions\n");
    for (name, src) in MOTION_EXAMPLES {
        out.push_str(&format!(
            "\n#### {name}\n\n```glsl\n{}\n```\n",
            src.trim_end()
        ));
    }
    out
}

/// What the editor's **Copy request** puts on the clipboard: the guide,
/// the node's code and any mistake, then room for the artist to say what
/// they want.
pub fn request(code: &str, mistake: Option<&Error>) -> String {
    let mut out = guide();
    out.push_str("\n---\n\n## The node so far\n\n```glsl\n");
    out.push_str(code.trim_end());
    out.push_str("\n```\n");
    if let Some(e) = mistake {
        out.push_str(&format!(
            "\nSymphony says: {e} (column {}). Please fix it.\n",
            e.column
        ));
    }
    out.push_str(
        "\n## What I want\n\nReply with the whole code in one ```glsl block, then a short note on each setting.\n\n",
    );
    out
}

/// The code in an assistant's answer: its ```glsl (or other fenced)
/// block with a `pixel` function, else the longest block, else the whole
/// text.
pub fn extract(answer: &str) -> String {
    let mut blocks: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    for line in answer.lines() {
        if line.trim_start().starts_with("```") {
            match current.take() {
                Some(block) => blocks.push(block),
                None => current = Some(String::new()),
            }
            continue;
        }
        if let Some(block) = &mut current {
            block.push_str(line);
            block.push('\n');
        }
    }
    // An answer cut off before its closing fence still has its code.
    blocks.extend(current);
    let best = blocks
        .iter()
        .filter(|b| b.contains("pixel("))
        .max_by_key(|b| b.len())
        .or_else(|| blocks.iter().max_by_key(|b| b.len()));
    match best {
        Some(b) => b.trim_end().to_owned() + "\n",
        None => answer.trim().to_owned() + "\n",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The guide lists every built-in and every example, and each example
    /// in it compiles.
    #[test]
    fn the_guide_covers_the_language() {
        let g = guide();
        for h in HELP
            .iter()
            .filter(|h| matches!(h.kind, Kind::Function | Kind::Value) && h.name != "pixel")
        {
            assert!(g.contains(h.signature), "{} missing", h.name);
        }
        for (name, src) in EXAMPLES {
            assert!(g.contains(&format!("### {name}")));
            crate::compile(src).expect(name);
        }
        for (name, src) in MOTION_EXAMPLES {
            assert!(g.contains(&format!("#### {name}")));
            crate::compile_motion(src).expect(name);
        }
        // The node in the guide's opening runs.
        let first = extract(INTRO);
        crate::compile(&first).expect("the guide's first example");
    }

    #[test]
    fn code_comes_out_of_an_answer() {
        let answer = "Here you go!\n\n```glsl\nuniform float a = 1.0; // 0..1\nvec4 pixel(vec2 uv) { return sample(uv) * a; }\n```\n\n- **a**: how bright.\n";
        let code = extract(answer);
        assert!(code.starts_with("uniform float a"));
        crate::compile(&code).expect("runs");
        // No fences: the whole answer is the code.
        assert_eq!(
            extract("vec4 pixel(vec2 uv) { return sample(uv); }"),
            "vec4 pixel(vec2 uv) { return sample(uv); }\n"
        );
        // Cut off before the closing fence.
        assert!(extract("```\nvec4 pixel(vec2 uv) { return sample(uv); }").contains("pixel"));
    }

    #[test]
    fn a_request_carries_the_code_and_the_mistake() {
        let code = "vec4 pixel(vec2 uv) { return smaple(uv); }";
        let e = crate::compile(code).err();
        let r = request(code, e.as_ref());
        assert!(r.contains(code));
        assert!(r.contains("Did you mean sample?"));
        assert!(r.ends_with("\n\n"), "room to write what they want");
    }

    /// The published copy (docs/code-nodes.md) is the guide as it is now.
    /// SYMPHONY_UPDATE_GUIDE=1 rewrites it.
    #[test]
    fn the_published_guide_is_current() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/code-nodes.md");
        if std::env::var_os("SYMPHONY_UPDATE_GUIDE").is_some() {
            std::fs::write(path, guide()).expect("write the guide");
        }
        let published = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            published == guide(),
            "docs/code-nodes.md is out of date: run SYMPHONY_UPDATE_GUIDE=1 cargo test -p symphony-code"
        );
    }
}
