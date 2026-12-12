//! Editor help for the code-node language: colours for each kind of word,
//! completion, help for every built-in name, and the line edits a code
//! editor needs (indent, comment, tidy). Nothing here fails: it reads
//! half-typed code as well as finished code.
//!
//! Positions are byte offsets into the source.

use std::ops::Range;

/// What a piece of the source is, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Comment,
    Number,
    Keyword,
    Type,
    /// A built-in function or one the code defines.
    Function,
    /// A built-in value: `uv`, `time`, `PI`…
    Value,
    /// A setting the code declares with `uniform`.
    Uniform,
    Name,
    Punct,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub kind: Kind,
}

/// Where a built-in name belongs in the editor's Insert menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Code,
    Types,
    Values,
    Picture,
    Colour,
    Numbers,
    Vectors,
    Noise,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::Code,
        Group::Types,
        Group::Values,
        Group::Picture,
        Group::Colour,
        Group::Numbers,
        Group::Vectors,
        Group::Noise,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::Code => "Code",
            Group::Types => "Types",
            Group::Values => "Values",
            Group::Picture => "Picture",
            Group::Colour => "Colour",
            Group::Numbers => "Numbers",
            Group::Vectors => "Vectors",
            Group::Noise => "Noise",
        }
    }
}

/// Help for one built-in name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Help {
    pub name: &'static str,
    pub group: Group,
    pub kind: Kind,
    pub signature: &'static str,
    pub about: &'static str,
    /// What Insert and completion type; `$` is where the cursor lands.
    pub insert: &'static str,
}

const fn f(
    name: &'static str,
    group: Group,
    signature: &'static str,
    about: &'static str,
    insert: &'static str,
) -> Help {
    Help {
        name,
        group,
        kind: Kind::Function,
        signature,
        about,
        insert,
    }
}

/// Every word the language knows, with what it does.
pub const HELP: &[Help] = &[
    // Code
    Help {
        name: "pixel",
        group: Group::Code,
        kind: Kind::Function,
        signature: "vec4 pixel(vec2 uv)",
        about: "Runs for every pixel and returns its colour: red, green, blue and alpha, each 0 to 1. Every code node needs one.",
        insert: "vec4 pixel(vec2 uv) {\n    vec4 c = sample(uv);\n    $\n    return c;\n}",
    },
    Help {
        name: "uniform",
        group: Group::Code,
        kind: Kind::Keyword,
        signature: "uniform float name = 0.5; // 0..1",
        about: "A setting in Node Properties. The comment sets the slider's range; vec3 and vec4 show as colours, bool as a switch.",
        insert: "uniform float $ = 0.5; // 0..1",
    },
    Help {
        name: "const",
        group: Group::Code,
        kind: Kind::Keyword,
        signature: "const float NAME = 1.0;",
        about: "A value that never changes. At the top it's shared by every function and isn't a setting.",
        insert: "const float $ = 1.0;",
    },
    Help {
        name: "if",
        group: Group::Code,
        kind: Kind::Keyword,
        signature: "if (test) { … } else { … }",
        about: "Runs the block only when the test is true.",
        insert: "if ($) {\n}",
    },
    Help {
        name: "else",
        group: Group::Code,
        kind: Kind::Keyword,
        signature: "if (test) { … } else { … }",
        about: "Runs when the if's test is false.",
        insert: "else {\n    $\n}",
    },
    Help {
        name: "for",
        group: Group::Code,
        kind: Kind::Keyword,
        signature: "for (int i = 0; i < 8; i++) { … }",
        about: "Repeats the block. A pixel can loop 4096 times in all, so code can't run forever.",
        insert: "for (int i = 0; i < $; i++) {\n}",
    },
    Help {
        name: "return",
        group: Group::Code,
        kind: Kind::Keyword,
        signature: "return value;",
        about: "Ends the function with this value.",
        insert: "return $;",
    },
    Help {
        name: "true",
        group: Group::Code,
        kind: Kind::Keyword,
        signature: "bool true",
        about: "Yes.",
        insert: "true",
    },
    Help {
        name: "false",
        group: Group::Code,
        kind: Kind::Keyword,
        signature: "bool false",
        about: "No.",
        insert: "false",
    },
    // Types
    Help {
        name: "float",
        group: Group::Types,
        kind: Kind::Type,
        signature: "float x = 0.5;",
        about: "One number.",
        insert: "float $ = 0.0;",
    },
    Help {
        name: "int",
        group: Group::Types,
        kind: Kind::Type,
        signature: "int i = 0;",
        about: "A number, the same as float; handy for loop counters.",
        insert: "int $ = 0;",
    },
    Help {
        name: "vec2",
        group: Group::Types,
        kind: Kind::Type,
        signature: "vec2(x, y)",
        about: "Two numbers: a position or a size. Read them with .x .y.",
        insert: "vec2($)",
    },
    Help {
        name: "vec3",
        group: Group::Types,
        kind: Kind::Type,
        signature: "vec3(r, g, b)",
        about: "Three numbers: a colour without alpha. Read them with .r .g .b or .x .y .z.",
        insert: "vec3($)",
    },
    Help {
        name: "vec4",
        group: Group::Types,
        kind: Kind::Type,
        signature: "vec4(r, g, b, a)",
        about: "Four numbers: a colour with alpha. vec4(c.rgb, 1.0) builds one from parts.",
        insert: "vec4($)",
    },
    Help {
        name: "bool",
        group: Group::Types,
        kind: Kind::Type,
        signature: "bool on = true;",
        about: "true or false.",
        insert: "bool $ = true;",
    },
    // Values
    Help {
        name: "uv",
        group: Group::Values,
        kind: Kind::Value,
        signature: "vec2 uv",
        about: "Where this pixel is: 0 to 1 across the picture, top left first.",
        insert: "uv",
    },
    Help {
        name: "pos",
        group: Group::Values,
        kind: Kind::Value,
        signature: "vec2 pos",
        about: "Where this pixel is, in pixels.",
        insert: "pos",
    },
    Help {
        name: "size",
        group: Group::Values,
        kind: Kind::Value,
        signature: "vec2 size",
        about: "The picture's width and height in pixels.",
        insert: "size",
    },
    Help {
        name: "texel",
        group: Group::Values,
        kind: Kind::Value,
        signature: "vec2 texel",
        about: "One pixel, measured in uv: sample(uv + vec2(texel.x, 0.0)) reads the pixel to the right.",
        insert: "texel",
    },
    Help {
        name: "scale",
        group: Group::Values,
        kind: Kind::Value,
        signature: "float scale",
        about: "Pixels per scene pixel; smaller in previews. Multiply distances in pixels by it so previews match.",
        insert: "scale",
    },
    Help {
        name: "frame",
        group: Group::Values,
        kind: Kind::Value,
        signature: "float frame",
        about: "The frame being drawn, from 1.",
        insert: "frame",
    },
    Help {
        name: "time",
        group: Group::Values,
        kind: Kind::Value,
        signature: "float time",
        about: "Seconds since the first frame.",
        insert: "time",
    },
    Help {
        name: "PI",
        group: Group::Values,
        kind: Kind::Value,
        signature: "float PI",
        about: "3.14159…: half a turn, in radians.",
        insert: "PI",
    },
    // Picture
    f(
        "sample",
        Group::Picture,
        "vec4 sample(vec2 uv)",
        "The colour of the picture on port 0 at uv, as straight colour. Transparent outside the picture.",
        "sample($)",
    ),
    f(
        "sample2",
        Group::Picture,
        "vec4 sample2(vec2 uv)",
        "The colour of the picture on port 1 at uv. Transparent when nothing is connected.",
        "sample2($)",
    ),
    f(
        "sample3",
        Group::Picture,
        "vec4 sample3(vec2 uv)",
        "The picture on port 2. Declare the ports with // @inputs Image, Matte, Light.",
        "sample3($)",
    ),
    f(
        "sample4",
        Group::Picture,
        "vec4 sample4(vec2 uv)",
        "The picture on port 3, the last a code node can have.",
        "sample4($)",
    ),
    // Colour
    f(
        "luma",
        Group::Colour,
        "float luma(vec3 c)",
        "How light a colour looks, 0 to 1.",
        "luma($)",
    ),
    f(
        "hsv",
        Group::Colour,
        "vec3 hsv(vec3 c)",
        "A colour as hue, saturation and value, each 0 to 1. Alpha passes through.",
        "hsv($)",
    ),
    f(
        "rgb",
        Group::Colour,
        "vec3 rgb(vec3 hsv)",
        "Hue, saturation and value back to a colour.",
        "rgb($)",
    ),
    f(
        "mix",
        Group::Colour,
        "mix(a, b, t)",
        "Blends from a (t = 0) to b (t = 1). Works on numbers, vectors and colours.",
        "mix($)",
    ),
    // Numbers
    f("sin", Group::Numbers, "sin(x)", "Sine of x, in radians. x can be a number or a vector: each part on its own.", "sin($)"),
    f("cos", Group::Numbers, "cos(x)", "Cosine of x, in radians. x can be a number or a vector: each part on its own.", "cos($)"),
    f("tan", Group::Numbers, "tan(x)", "Tangent of x, in radians.", "tan($)"),
    f("asin", Group::Numbers, "asin(x)", "The angle whose sine is x.", "asin($)"),
    f("acos", Group::Numbers, "acos(x)", "The angle whose cosine is x.", "acos($)"),
    f("atan", Group::Numbers, "atan(y, x)", "The angle of the point (x, y), in radians. With one value, the angle whose tangent it is.", "atan($)"),
    f("abs", Group::Numbers, "abs(x)", "x without its sign.", "abs($)"),
    f("sign", Group::Numbers, "sign(x)", "-1, 0 or 1, following x's sign.", "sign($)"),
    f("floor", Group::Numbers, "floor(x)", "x rounded down.", "floor($)"),
    f("ceil", Group::Numbers, "ceil(x)", "x rounded up.", "ceil($)"),
    f("round", Group::Numbers, "round(x)", "x rounded to the nearest whole number.", "round($)"),
    f("fract", Group::Numbers, "fract(x)", "The part of x after the point: fract(2.25) is 0.25. Good for repeating patterns.", "fract($)"),
    f("mod", Group::Numbers, "mod(x, y)", "What's left of x after taking away whole ys. Repeats every y.", "mod($)"),
    f("min", Group::Numbers, "min(a, b)", "The smaller of a and b.", "min($)"),
    f("max", Group::Numbers, "max(a, b)", "The larger of a and b.", "max($)"),
    f("clamp", Group::Numbers, "clamp(x, lo, hi)", "x kept between lo and hi.", "clamp($)"),
    f("saturate", Group::Numbers, "saturate(x)", "x kept between 0 and 1.", "saturate($)"),
    f("step", Group::Numbers, "step(edge, x)", "0 where x is below edge, 1 from edge on.", "step($)"),
    f("smoothstep", Group::Numbers, "smoothstep(e0, e1, x)", "0 below e0, 1 above e1, and a smooth curve between.", "smoothstep($)"),
    f("pow", Group::Numbers, "pow(x, y)", "x to the power y.", "pow($)"),
    f("sqrt", Group::Numbers, "sqrt(x)", "Square root of x.", "sqrt($)"),
    f("exp", Group::Numbers, "exp(x)", "e to the power x.", "exp($)"),
    f("log", Group::Numbers, "log(x)", "Natural logarithm of x.", "log($)"),
    f("radians", Group::Numbers, "radians(degrees)", "Degrees to radians.", "radians($)"),
    f("degrees", Group::Numbers, "degrees(radians)", "Radians to degrees.", "degrees($)"),
    // Vectors
    f("length", Group::Vectors, "float length(v)", "How long v is.", "length($)"),
    f("distance", Group::Vectors, "float distance(a, b)", "How far apart a and b are.", "distance($)"),
    f("dot", Group::Vectors, "float dot(a, b)", "a and b multiplied part by part, then added.", "dot($)"),
    f("cross", Group::Vectors, "vec3 cross(vec3 a, vec3 b)", "A vector at right angles to both.", "cross($)"),
    f("normalize", Group::Vectors, "normalize(v)", "v at length 1, the same direction.", "normalize($)"),
    // Noise
    f(
        "noise",
        Group::Noise,
        "float noise(vec2 p)",
        "Smooth noise, 0 to 1. Divide p to make the grain bigger: noise(pos / 20.0).",
        "noise($)",
    ),
    f(
        "rand",
        Group::Noise,
        "float rand(vec2 p)",
        "A random number, 0 to 1, always the same for the same p.",
        "rand($)",
    ),
];

/// Help for a built-in name.
pub fn help(name: &str) -> Option<&'static Help> {
    HELP.iter().find(|h| h.name == name)
}

fn is_type(word: &str) -> bool {
    matches!(word, "float" | "int" | "vec2" | "vec3" | "vec4" | "bool")
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "uniform" | "const" | "if" | "else" | "for" | "return" | "true" | "false"
    )
}

fn ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The source in pieces, comments and all, without classifying names.
fn raw(src: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut it = src.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let next = it.peek().map(|&(_, n)| n);
        let kind = if c.is_whitespace() {
            continue;
        } else if c == '/' && next == Some('/') {
            while it.peek().is_some_and(|&(_, n)| n != '\n') {
                it.next();
            }
            Kind::Comment
        } else if c == '/' && next == Some('*') {
            it.next();
            let mut prev = ' ';
            for (_, n) in it.by_ref() {
                if prev == '*' && n == '/' {
                    break;
                }
                prev = n;
            }
            Kind::Comment
        } else if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
            while it
                .peek()
                .is_some_and(|&(_, n)| n.is_ascii_alphanumeric() || n == '.')
            {
                it.next();
            }
            Kind::Number
        } else if ident_start(c) {
            while it.peek().is_some_and(|&(_, n)| ident_char(n)) {
                it.next();
            }
            Kind::Name
        } else {
            Kind::Punct
        };
        let end = it.peek().map_or(src.len(), |&(j, _)| j);
        out.push(Span {
            range: i..end,
            kind,
        });
    }
    out
}

/// A name the code declares.
#[derive(Clone, Debug, PartialEq)]
pub struct Declared {
    pub name: String,
    pub kind: Kind,
    /// How it was declared: `float warmth = 0.3`, `float wave(float x)`.
    pub signature: String,
    /// Where its name is.
    pub at: usize,
}

/// The uniforms, functions and local values the code declares, in order.
pub fn declared(src: &str) -> Vec<Declared> {
    let spans: Vec<Span> = raw(src)
        .into_iter()
        .filter(|s| s.kind != Kind::Comment)
        .collect();
    let text = |s: &Span| &src[s.range.clone()];
    let mut out = Vec::new();
    for (k, s) in spans.iter().enumerate() {
        if s.kind != Kind::Name || !is_type(text(s)) {
            continue;
        }
        let Some(name) = spans.get(k + 1).filter(|n| n.kind == Kind::Name) else {
            continue;
        };
        if is_type(text(name)) || is_keyword(text(name)) {
            continue;
        }
        let before = k.checked_sub(1).map(|b| text(&spans[b]));
        let after = spans.get(k + 2).map(text);
        let (kind, start, end) = if before == Some("uniform") {
            let end = spans[k..]
                .iter()
                .find(|t| text(t) == ";")
                .map_or(name.range.end, |t| t.range.start);
            (Kind::Uniform, spans[k - 1].range.start, end)
        } else if after == Some("(") && before != Some("(") && before != Some(",") {
            let mut depth = 0;
            let mut end = name.range.end;
            for t in &spans[k + 2..] {
                match text(t) {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    _ => {}
                }
                end = t.range.end;
                if depth == 0 {
                    break;
                }
            }
            (Kind::Function, s.range.start, end)
        } else {
            (Kind::Name, s.range.start, name.range.end)
        };
        out.push(Declared {
            name: text(name).to_owned(),
            kind,
            signature: src[start..end].to_owned(),
            at: name.range.start,
        });
    }
    out
}

/// The source in coloured pieces. Gaps between spans are spaces.
pub fn spans(src: &str) -> Vec<Span> {
    let declared = declared(src);
    let mut out = raw(src);
    for s in &mut out {
        if s.kind != Kind::Name {
            continue;
        }
        let word = &src[s.range.clone()];
        s.kind = if is_keyword(word) {
            Kind::Keyword
        } else if is_type(word) {
            Kind::Type
        } else if let Some(d) = declared.iter().find(|d| d.name == word) {
            match d.kind {
                Kind::Uniform | Kind::Function => d.kind,
                _ => Kind::Name,
            }
        } else {
            help(word).map_or(Kind::Name, |h| h.kind)
        };
    }
    out
}

/// The word around `at`, if `at` touches one.
pub fn word_at(src: &str, at: usize) -> Option<Range<usize>> {
    if at > src.len() || !src.is_char_boundary(at) {
        return None;
    }
    let start = src[..at]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| ident_char(c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = src[at..]
        .char_indices()
        .find(|&(_, c)| !ident_char(c))
        .map_or(src.len(), |(i, _)| at + i);
    let word = &src[start..end];
    word.chars().next().filter(|&c| ident_start(c))?;
    Some(start..end)
}

/// Whether a cursor at `at` is inside a comment: a line comment up to its
/// line's end, a block comment before its `*/` (or to the end, unclosed).
fn in_comment(src: &str, at: usize) -> bool {
    raw(src).iter().any(|s| {
        let text = &src[s.range.clone()];
        s.kind == Kind::Comment
            && s.range.start < at
            && if text.starts_with("//") {
                at <= s.range.end
            } else {
                at < s.range.end || text.len() < 4 || !text.ends_with("*/")
            }
    })
}

/// What hovering or resting on a name shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub signature: String,
    pub about: String,
}

impl From<&Help> for Info {
    fn from(h: &Help) -> Self {
        Info {
            signature: h.signature.to_owned(),
            about: h.about.to_owned(),
        }
    }
}

fn declared_info(d: &Declared) -> Info {
    Info {
        signature: d.signature.clone(),
        about: match d.kind {
            Kind::Uniform => "A setting in Node Properties.".into(),
            Kind::Function => "A function in this code.".into(),
            _ => "A value in this code.".into(),
        },
    }
}

/// Help for the name at `at`: a built-in, or something the code declares.
pub fn info_at(src: &str, at: usize) -> Option<Info> {
    if in_comment(src, at + 1) {
        return None;
    }
    let range = word_at(src, at)?;
    let word = &src[range.clone()];
    let mine = declared(src);
    // What the code declares wins, as it does when the code runs.
    if let Some(d) = mine.iter().find(|d| d.name == word) {
        if d.name != "pixel" {
            return Some(declared_info(d));
        }
    }
    help(word).map(Info::from)
}

/// The call the cursor is inside, for help while typing its values:
/// what it takes, and which value the cursor is on (from 0).
pub fn call_at(src: &str, at: usize) -> Option<(Info, usize)> {
    let spans: Vec<Span> = raw(src)
        .into_iter()
        .filter(|s| s.kind != Kind::Comment && s.range.end <= at)
        .collect();
    let (mut depth, mut arg) = (0i32, 0usize);
    for (k, s) in spans.iter().enumerate().rev() {
        match &src[s.range.clone()] {
            ")" => depth += 1,
            "(" if depth > 0 => depth -= 1,
            "(" => {
                let name = spans.get(k.checked_sub(1)?)?;
                let word = &src[name.range.clone()];
                if name.kind != Kind::Name || is_keyword(word) {
                    return None;
                }
                let mine = declared(src);
                let info = mine
                    .iter()
                    .find(|d| d.name == word && d.kind == Kind::Function)
                    .map(declared_info)
                    .or_else(|| help(word).map(Info::from))?;
                return Some((info, arg));
            }
            "," if depth == 0 => arg += 1,
            ";" | "{" | "}" if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// One suggestion while typing a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    pub label: String,
    pub kind: Kind,
    pub signature: String,
    pub about: String,
    /// The text that replaces what's typed; `$` is where the cursor lands.
    pub insert: String,
}

/// Suggestions for the name being typed at `at`, and the part of the
/// source they replace. `all` suggests even before anything is typed
/// (Ctrl+Space).
pub fn completions(src: &str, at: usize, all: bool) -> Option<(Range<usize>, Vec<Completion>)> {
    if at > src.len() || !src.is_char_boundary(at) || in_comment(src, at) {
        return None;
    }
    let start = src[..at]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| ident_char(c))
        .last()
        .map_or(at, |(i, _)| i);
    let prefix = &src[start..at];
    if prefix.chars().next().is_some_and(|c| !ident_start(c)) {
        return None; // A number.
    }
    let before = src[..start].trim_end();
    // After a dot it's a swizzle, and after a type it's a new name.
    if before.ends_with('.') || (prefix.is_empty() && !all) {
        return None;
    }
    let last_word = before
        .rsplit(|c: char| !ident_char(c))
        .next()
        .unwrap_or_default();
    if is_type(last_word) && before.ends_with(last_word) {
        return None;
    }
    let opens = src[at..].trim_start().starts_with('(');
    let lower = prefix.to_lowercase();
    let mut out: Vec<Completion> = Vec::new();
    let mine = declared(src);
    for d in &mine {
        // The word being typed isn't a suggestion for itself.
        if d.at == start || out.iter().any(|c| c.label == d.name) || d.name == "pixel" {
            continue;
        }
        let info = declared_info(d);
        let insert = if d.kind == Kind::Function && !opens {
            format!("{}($)", d.name)
        } else {
            d.name.clone()
        };
        out.push(Completion {
            label: d.name.clone(),
            kind: d.kind,
            signature: info.signature,
            about: info.about,
            insert,
        });
    }
    for h in HELP {
        if out.iter().any(|c| c.label == h.name) {
            continue;
        }
        let insert = if h.insert.contains('(') && opens {
            h.name.to_owned()
        } else {
            h.insert.to_owned()
        };
        out.push(Completion {
            label: h.name.to_owned(),
            kind: h.kind,
            signature: h.signature.to_owned(),
            about: h.about.to_owned(),
            insert,
        });
    }
    out.retain(|c| c.label.to_lowercase().starts_with(&lower));
    // Exact case first, then the code's own names, then the rest by name.
    out.sort_by_key(|c| {
        (
            !c.label.starts_with(prefix),
            !mine.iter().any(|d| d.name == c.label),
            c.label.len(),
            c.label.clone(),
        )
    });
    // Nothing to add when the only suggestion is what's typed.
    if out.len() == 1 && out[0].label == prefix && !out[0].insert.contains('$') {
        return None;
    }
    (!out.is_empty()).then_some((start..at, out))
}

/// How to say a name from Shadertoy or other GLSL in this language: the
/// names assistants and tutorials reach for first.
pub fn glsl_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "texture" | "texture2D" | "texelFetch" => {
            "Use sample(uv) for the input picture (sample2(uv) for port 1)."
        }
        "iChannel0" | "iChannel1" | "iChannel2" | "iChannel3" => {
            "Use sample(uv) for port 0, sample2(uv) for port 1, and so on."
        }
        "iTime" | "iGlobalTime" => "Use time (seconds).",
        "iFrame" => "Use frame.",
        "iResolution" => "Use size (the picture's width and height, a vec2).",
        "fragCoord" | "gl_FragCoord" => "Use pos (this pixel, in pixels), or uv (0 to 1).",
        "fragColor" | "gl_FragColor" => "Return the colour from pixel() instead.",
        "mainImage" | "main" => "Write vec4 pixel(vec2 uv) { … return colour; }.",
        "mat2" | "mat3" | "mat4" => {
            "Matrices aren't available: write the maths out, like vec2(c * p.x - s * p.y, s * p.x + c * p.y)."
        }
        "while" | "do" => "Only for loops: for (int i = 0; i < 8; i++) { … }.",
        "break" | "continue" | "switch" | "case" => {
            "Not available: use if inside a for loop, or return early."
        }
        "lerp" => "Use mix(a, b, t).",
        "frac" => "Use fract(x).",
        "fmod" => "Use mod(x, y).",
        "inversesqrt" => "Use 1.0 / sqrt(x).",
        _ => return None,
    })
}

/// " Did you mean smoothstep?" when `typed` is a small typo away from one
/// of `names`, else nothing.
pub fn did_you_mean(typed: &str, names: &[String]) -> String {
    // Edits apart, a swap of neighbours counting as one (smaple, sample).
    let distance = |a: &str, b: &str| {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for (i, row) in d.iter_mut().enumerate() {
            row[0] = i;
        }
        for (j, cell) in d[0].iter_mut().enumerate() {
            *cell = j;
        }
        for i in 1..=a.len() {
            for j in 1..=b.len() {
                let cost = usize::from(a[i - 1] != b[j - 1]);
                let mut best = (d[i - 1][j] + 1)
                    .min(d[i][j - 1] + 1)
                    .min(d[i - 1][j - 1] + cost);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    best = best.min(d[i - 2][j - 2] + 1);
                }
                d[i][j] = best;
            }
        }
        d[a.len()][b.len()]
    };
    let allowed = if typed.chars().count() <= 4 { 1 } else { 2 };
    names
        .iter()
        .map(|n| (distance(&typed.to_lowercase(), &n.to_lowercase()), n))
        .filter(|(d, n)| *d <= allowed && n.as_str() != typed)
        .min_by_key(|(d, n)| (*d, n.len()))
        .map(|(_, n)| format!(" Did you mean {n}?"))
        .unwrap_or_default()
}

/// A change to the source and where the selection lands after it.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub text: String,
    pub selection: Range<usize>,
}

const INDENT: &str = "    ";

fn line_start(src: &str, at: usize) -> usize {
    src[..at].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(src: &str, at: usize) -> usize {
    src[at..].find('\n').map_or(src.len(), |i| at + i)
}

fn leading(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// Puts `snippet` in place of `range`, its later lines indented like the
/// line it lands on; the cursor goes where the snippet has `$`.
pub fn insert(src: &str, range: Range<usize>, snippet: &str) -> Edit {
    let indent = leading(&src[line_start(src, range.start)..range.start]).to_owned();
    let body = snippet.replace('\n', &format!("\n{indent}"));
    let cursor = body.find('$').unwrap_or(body.len());
    let body = body.replacen('$', "", 1);
    let text = format!("{}{}{}", &src[..range.start], body, &src[range.end..]);
    let at = range.start + cursor;
    Edit {
        text,
        selection: at..at,
    }
}

/// Enter: a new line indented like this one, one step more after `{`.
/// Between `{` and `}` the brace moves down a line of its own.
pub fn newline(src: &str, selection: Range<usize>) -> Edit {
    let start = line_start(src, selection.start);
    let indent = leading(&src[start..selection.start]).to_owned();
    let opens = src[start..selection.start].trim_end().ends_with('{');
    let closes = src[selection.end..]
        .trim_start_matches(' ')
        .starts_with('}');
    let inner = if opens {
        format!("{indent}{INDENT}")
    } else {
        indent.clone()
    };
    let mut add = format!("\n{inner}");
    let at = selection.start + add.len();
    if opens && closes {
        add.push('\n');
        add.push_str(&indent);
    }
    let rest = src[selection.end..].trim_start_matches(' ');
    Edit {
        text: format!("{}{}{}", &src[..selection.start], add, rest),
        selection: at..at,
    }
}

/// Typing `}` on a line of only spaces: one step less indent first.
pub fn close_brace(src: &str, at: usize) -> Option<Edit> {
    let start = line_start(src, at);
    let before = &src[start..at];
    if before.is_empty() || !before.chars().all(|c| c == ' ' || c == '\t') {
        return None;
    }
    let keep = before.len().saturating_sub(INDENT.len());
    let text = format!("{}}}{}", &src[..start + keep], &src[at..]);
    let cursor = start + keep + 1;
    Some(Edit {
        text,
        selection: cursor..cursor,
    })
}

/// The lines a selection touches, as their start offsets.
fn touched_lines(src: &str, selection: &Range<usize>) -> Vec<usize> {
    let first = line_start(src, selection.start);
    // A selection ending at a line's start doesn't take that line.
    let last_at = if selection.end > selection.start && src[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        selection.end
    };
    let mut out = vec![first];
    let mut i = first;
    while let Some(n) = src[i..last_at.max(i)].find('\n') {
        i += n + 1;
        out.push(i);
    }
    out
}

/// Changes the lines a selection touches, keeping the same lines selected.
fn edit_lines(src: &str, selection: &Range<usize>, change: impl Fn(&str) -> String) -> Edit {
    let lines = touched_lines(src, selection);
    let first = lines[0];
    let last = line_end(src, *lines.last().unwrap_or(&first));
    let body: Vec<String> = src[first..last].split('\n').map(change).collect();
    let body = body.join("\n");
    let end = first + body.len();
    Edit {
        text: format!("{}{}{}", &src[..first], body, &src[last..]),
        selection: if selection.is_empty() {
            // One line: the cursor keeps its place in the text.
            let shift = body.len() as isize - (last - first) as isize;
            let at = (selection.start as isize + shift).clamp(first as isize, end as isize);
            at as usize..at as usize
        } else {
            first..end
        },
    }
}

/// Tab: spaces to the next step, or with lines selected, each one step in.
pub fn indent(src: &str, selection: Range<usize>) -> Edit {
    if !src[selection.clone()].contains('\n') {
        let col = selection.start - line_start(src, selection.start);
        let add = &INDENT[..INDENT.len() - col % INDENT.len()];
        let at = selection.start + add.len();
        return Edit {
            text: format!(
                "{}{}{}",
                &src[..selection.start],
                add,
                &src[selection.end..]
            ),
            selection: at..at,
        };
    }
    edit_lines(src, &selection, |l| {
        if l.trim().is_empty() {
            l.to_owned()
        } else {
            format!("{INDENT}{l}")
        }
    })
}

/// Shift+Tab: the touched lines one step out.
pub fn dedent(src: &str, selection: Range<usize>) -> Edit {
    edit_lines(src, &selection, |l| {
        let n = leading(l).len().min(INDENT.len());
        l[n..].to_owned()
    })
}

/// Cmd+/: comments the touched lines out, or back in when they all are.
pub fn toggle_comment(src: &str, selection: Range<usize>) -> Edit {
    let lines = touched_lines(src, &selection);
    let text_of = |s: usize| &src[s..line_end(src, s)];
    let filled: Vec<&str> = lines
        .iter()
        .map(|&s| text_of(s))
        .filter(|l| !l.trim().is_empty())
        .collect();
    let all_commented =
        !filled.is_empty() && filled.iter().all(|l| l.trim_start().starts_with("//"));
    let col = filled.iter().map(|l| leading(l).len()).min().unwrap_or(0);
    edit_lines(src, &selection, |l| {
        if l.trim().is_empty() {
            l.to_owned()
        } else if all_commented {
            let n = leading(l).len();
            let rest = &l[n + 2..];
            format!("{}{}", &l[..n], rest.strip_prefix(' ').unwrap_or(rest))
        } else {
            format!("{}// {}", &l[..col], &l[col..])
        }
    })
}

/// Every line indented by how deep in braces it is, trailing spaces gone.
/// Lines inside a /* … */ comment keep their own layout.
pub fn tidy(src: &str) -> String {
    let spans = raw(src);
    let mut out = String::with_capacity(src.len());
    let mut depth = 0i32;
    let mut start = 0;
    for line in src.split('\n') {
        let end = start + line.len();
        let in_block = spans
            .iter()
            .any(|s| s.kind == Kind::Comment && s.range.start < start && s.range.end > start);
        let body = line.trim();
        if in_block {
            out.push_str(line.trim_end());
        } else if !body.is_empty() {
            let closes = body.starts_with('}');
            let level = (depth - i32::from(closes)).max(0) as usize;
            out.push_str(&INDENT.repeat(level));
            out.push_str(body);
        }
        for s in spans
            .iter()
            .filter(|s| s.kind == Kind::Punct && s.range.start >= start && s.range.start < end)
        {
            match &src[s.range.clone()] {
                "{" => depth += 1,
                "}" => depth -= 1,
                _ => {}
            }
        }
        out.push('\n');
        start = end + 1;
    }
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "// Warm it up.
uniform float warmth = 0.3; // 0..1

float wave(float x) {
    return sin(x * PI);
}

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    c.r += warmth * wave(time);
    return c;
}";

    fn kind_of(word: &str) -> Kind {
        let at = SRC.rfind(word).expect("word");
        spans(SRC)
            .into_iter()
            .find(|s| s.range.start == at)
            .expect("span")
            .kind
    }

    #[test]
    fn each_kind_of_word_gets_its_colour() {
        assert_eq!(
            [
                kind_of("// Warm"),
                kind_of("0.3"),
                kind_of("return"),
                kind_of("vec4"),
                kind_of("sample"),
                kind_of("wave"),
                kind_of("time"),
                kind_of("warmth"),
                kind_of("c;"),
            ],
            [
                Kind::Comment,
                Kind::Number,
                Kind::Keyword,
                Kind::Type,
                Kind::Function,
                Kind::Function,
                Kind::Value,
                Kind::Uniform,
                Kind::Name,
            ]
        );
    }

    #[test]
    fn declarations_are_found_with_how_they_were_declared() {
        let d = declared(SRC);
        let sigs: Vec<(&str, Kind, &str)> = d
            .iter()
            .map(|d| (d.name.as_str(), d.kind, d.signature.as_str()))
            .collect();
        assert_eq!(
            sigs,
            [
                ("warmth", Kind::Uniform, "uniform float warmth = 0.3"),
                ("wave", Kind::Function, "float wave(float x)"),
                ("x", Kind::Name, "float x"),
                ("pixel", Kind::Function, "vec4 pixel(vec2 uv)"),
                ("uv", Kind::Name, "vec2 uv"),
                ("c", Kind::Name, "vec4 c"),
            ]
        );
    }

    #[test]
    fn completion_offers_matching_names_the_codes_own_first() {
        let src = "uniform float warmth = 0.3;\nvec4 pixel(vec2 uv) { float w = wa";
        let (range, items) = completions(src, src.len(), false).expect("some");
        assert_eq!(&src[range], "wa");
        assert_eq!(items[0].label, "warmth");
        let src = "vec4 pixel(vec2 uv) { return sm";
        let (_, items) = completions(src, src.len(), false).expect("some");
        assert_eq!(items[0].label, "smoothstep");
        assert_eq!(items[0].insert, "smoothstep($)");
    }

    #[test]
    fn completion_stays_quiet_in_comments_swizzles_and_new_names() {
        for src in ["// sa", "c.rg", "float sa", "1.5"] {
            assert_eq!(completions(src, src.len(), false), None, "{src}");
        }
    }

    #[test]
    fn help_names_the_call_being_typed_and_which_value() {
        let src = "vec4 c = mix(a, sample(uv), ";
        let (info, arg) = call_at(src, src.len()).expect("in a call");
        assert_eq!((info.signature.as_str(), arg), ("mix(a, b, t)", 2));
        let src = "float wave(float x) {}\nc.r += wave(";
        assert_eq!(
            call_at(src, src.len()).expect("own function").0.signature,
            "float wave(float x)"
        );
    }

    #[test]
    fn hovering_a_name_explains_it() {
        let at = SRC.find("sample").expect("sample") + 2;
        assert_eq!(
            info_at(SRC, at).expect("help").signature,
            "vec4 sample(vec2 uv)"
        );
        let at = SRC.rfind("warmth").expect("warmth");
        assert_eq!(
            info_at(SRC, at).expect("help").about,
            "A setting in Node Properties."
        );
        assert_eq!(info_at(SRC, 3), None, "inside a comment");
    }

    #[test]
    fn enter_indents_and_splits_braces() {
        let src = "vec4 pixel(vec2 uv) {}";
        let e = newline(src, 21..21);
        assert_eq!(e.text, "vec4 pixel(vec2 uv) {\n    \n}");
        assert_eq!(e.selection, 26..26);
        let src = "    c.r = 1.0;";
        assert_eq!(newline(src, 14..14).text, "    c.r = 1.0;\n    ");
    }

    #[test]
    fn closing_brace_steps_back_out() {
        let src = "{\n        ";
        assert_eq!(
            close_brace(src, src.len()).expect("dedent").text,
            "{\n    }"
        );
        assert_eq!(close_brace("a ", 2), None);
    }

    #[test]
    fn tab_and_shift_tab_move_selected_lines() {
        let src = "a;\nb;\nc;";
        let e = indent(src, 0..4);
        assert_eq!(e.text, "    a;\n    b;\nc;");
        assert_eq!(dedent(&e.text, e.selection).text, src);
        assert_eq!(indent("ab", 1..1).text, "a   b");
    }

    #[test]
    fn comment_toggle_round_trips() {
        let src = "    a;\n\n    b;";
        let e = toggle_comment(src, 0..src.len());
        assert_eq!(e.text, "    // a;\n\n    // b;");
        assert_eq!(toggle_comment(&e.text, e.selection).text, src);
    }

    #[test]
    fn tidy_reindents_by_braces() {
        let src = "vec4 pixel(vec2 uv) {\nif (true) {\n  return sample(uv);   \n}\n        return vec4(0.0); // }\n}";
        assert_eq!(
            tidy(src),
            "vec4 pixel(vec2 uv) {\n    if (true) {\n        return sample(uv);\n    }\n    return vec4(0.0); // }\n}"
        );
    }

    #[test]
    fn a_typo_suggests_the_name_meant() {
        let e = crate::compile("vec4 pixel(vec2 uv) { return smaple(uv); }").err();
        assert_eq!(
            e.map(|e| e.message),
            Some("smaple(…) isn't a function Symphony knows. Did you mean sample?".into())
        );
        let e = crate::compile(
            "uniform float warmth = 0.3;\nvec4 pixel(vec2 uv) { return vec4(wamth); }",
        );
        assert!(e
            .err()
            .is_some_and(|e| e.message.ends_with("Did you mean warmth?")));
        assert_eq!(did_you_mean("zzzz", &["sample".into()]), "");
    }

    #[test]
    fn shadertoy_names_point_to_ours() {
        let e = crate::compile("vec4 pixel(vec2 uv) { return texture(iChannel0, uv); }").err();
        assert!(e.is_some_and(|e| e.message.contains("Use sample(uv)")));
        let e = crate::compile("void mainImage(out vec4 c, in vec2 p) { }").err();
        assert!(e.is_some_and(|e| e.message.contains("vec4 pixel(vec2 uv)")));
        let e =
            crate::compile("#define PI2 6.28\nvec4 pixel(vec2 uv) { return sample(uv); }").err();
        assert!(e.is_some_and(|e| e.message.contains("const float")));
    }

    #[test]
    fn constants_are_fixed_not_settings() {
        let p = crate::compile(
            "const float LIMIT = 2.5;\nvec4 pixel(vec2 uv) { const float k = LIMIT * 0.5; return vec4(k); }",
        )
        .expect("const works");
        assert!(p.uniforms[0].hidden);
        assert_eq!(p.uniform_values(&|_| Some([0.0; 4]))[0][0], 2.5);
    }

    #[test]
    fn insert_indents_snippets_and_places_the_cursor() {
        let src = "    ";
        let e = insert(src, 4..4, "if ($) {\n}");
        assert_eq!(e.text, "    if () {\n    }");
        assert_eq!(e.selection, 8..8);
    }

    /// Every function and value in the help is one the language knows,
    /// and every function in the manual has help.
    #[test]
    fn help_matches_the_language() {
        for h in HELP {
            let body = match h.kind {
                Kind::Function if h.name != "pixel" => format!("float t = {}(uv);", h.name),
                Kind::Value => format!("float t = {};", h.name),
                _ => continue,
            };
            let src = format!("vec4 pixel(vec2 uv) {{ {body} return vec4(0.0); }}");
            if let Err(e) = crate::compile(&src) {
                assert!(
                    !e.message.contains("isn't a function") && !e.message.contains("isn't defined"),
                    "{}: {}",
                    h.name,
                    e.message
                );
            }
        }
        let manual = "sin cos tan asin acos atan abs floor ceil round fract sqrt exp log sign pow \
            min max mod step clamp mix smoothstep length distance dot cross normalize radians \
            degrees saturate luma hsv rgb noise rand sample sample2 uv pos size texel scale \
            frame time PI";
        for name in manual.split_whitespace() {
            assert!(help(name).is_some(), "{name} has no help");
        }
    }
}
