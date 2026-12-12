//! Code nodes (docs/plans/extra-tools.md, phase 2): artists write their own
//! per-pixel effect in a small GLSL-style language.
//!
//! ```glsl
//! // Warm it up.
//! uniform float warmth = 0.3; // 0..1
//!
//! vec4 pixel(vec2 uv) {
//!     vec4 c = sample(uv);
//!     c.r += warmth * 0.2;
//!     c.b -= warmth * 0.1;
//!     return c;
//! }
//! ```
//!
//! The source is checked and compiled once into closures, then run for every
//! pixel on every core. The language has no way to reach files, the network
//! or the system, and every loop has a ceiling, so code someone shares can
//! only ever change pixels.

pub mod guide;
pub mod tools;

use std::fmt;
use std::sync::Arc;

/// Everything is four floats; a type says how many count.
type V = [f32; 4];
const ZERO: V = [0.0; 4];
/// Loop turns allowed per pixel, across all loops.
const MAX_STEPS: u32 = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ty {
    #[default]
    Float,
    Vec2,
    Vec3,
    Vec4,
    Bool,
}

impl Ty {
    fn width(self) -> usize {
        match self {
            Ty::Float | Ty::Bool => 1,
            Ty::Vec2 => 2,
            Ty::Vec3 => 3,
            Ty::Vec4 => 4,
        }
    }

    fn vec(n: usize) -> Ty {
        match n {
            1 => Ty::Float,
            2 => Ty::Vec2,
            3 => Ty::Vec3,
            _ => Ty::Vec4,
        }
    }

    fn is_numeric(self) -> bool {
        self != Ty::Bool
    }

    pub fn name(self) -> &'static str {
        match self {
            Ty::Float => "float",
            Ty::Vec2 => "vec2",
            Ty::Vec3 => "vec3",
            Ty::Vec4 => "vec4",
            Ty::Bool => "bool",
        }
    }
}

/// A problem in the code, at a line and column (both from 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Line {}: {}", self.line, self.message)
    }
}

/// A setting the code declares with `uniform`: it shows in Node Properties.
/// The comment after it shapes how: `// 0..1 @label How dark @help …`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uniform {
    pub name: String,
    pub ty: Ty,
    pub default: V,
    /// From a `// min..max` comment after it.
    pub range: Option<(f32, f32)>,
    /// `@label`: the name shown, instead of one made from the code's.
    pub label: Option<String>,
    /// `@help`: shown when the pointer rests on the setting.
    pub help: Option<String>,
    /// From the last `// @section Name` line above it: the folding
    /// section it shows in.
    pub section: Option<String>,
    pub control: Control,
    /// Declared `int`: whole numbers only.
    pub whole: bool,
    /// `@step`: what one nudge of the value adds.
    pub step: Option<f32>,
    /// Declared `const` at the top: a fixed value, not a setting.
    pub hidden: bool,
}

/// How a setting is edited, besides what its type gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Control {
    #[default]
    Auto,
    /// `@choice Round, Square`: a menu; the value is the item's number
    /// from 0.
    Choice(Vec<String>),
    /// `@point` on a vec2: a handle on the Camera view, in uv (0 to 1).
    Point,
    /// `@angle` on a float: degrees, with a dial.
    Angle,
}

/// What the code says about the node as a whole, from `// @…` lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    /// `@name`: what a new node of this code is called.
    pub name: Option<String>,
    /// `@about`: a line under the node's name in Node Properties.
    pub about: Option<String>,
    /// `@group`: the Node Library and Insert group it's listed under.
    pub group: Option<String>,
    /// `@inputs Image, Matte`: its ports' names (and how many: 1 to 4).
    pub inputs: Vec<String>,
}

/// `@word rest` pairs in a comment, and the text before the first.
fn annotations(comment: &str) -> (&str, Vec<(&str, &str)>) {
    let mut parts = comment.split('@');
    let lead = parts.next().unwrap_or_default();
    let pairs = parts
        .map(|p| {
            let p = p.trim();
            let (k, v) = p.split_once(char::is_whitespace).unwrap_or((p, ""));
            (k, v.trim().trim_matches('"'))
        })
        .filter(|(k, _)| !k.is_empty())
        .collect();
    (lead, pairs)
}

/// The node's `@name`, `@about`, `@group` and `@inputs`, and the section
/// each source line falls under.
fn read_meta(src: &str) -> (Meta, Vec<Option<String>>) {
    let mut meta = Meta::default();
    let mut section = None;
    let mut sections = Vec::new();
    for line in src.lines() {
        if let Some(c) = line.trim_start().strip_prefix("//") {
            for (k, v) in annotations(c).1 {
                let v = v.to_owned();
                match k {
                    "name" => meta.name = Some(v),
                    "about" => meta.about = Some(v),
                    "group" => meta.group = Some(v),
                    "section" => section = (!v.is_empty()).then_some(v),
                    "inputs" => {
                        meta.inputs = v
                            .split(',')
                            .map(|n| n.trim().to_owned())
                            .filter(|n| !n.is_empty())
                            .take(MAX_INPUTS)
                            .collect()
                    }
                    _ => {}
                }
            }
        }
        sections.push(section.clone());
    }
    (meta, sections)
}

/// Pictures a code node can take.
pub const MAX_INPUTS: usize = 4;

/// An image the code reads: premultiplied RGBA, row by row.
#[derive(Clone, Copy)]
pub struct Image<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// What a run of the node sees besides its uniforms.
pub struct Inputs<'a> {
    pub image: Image<'a>,
    /// Ports 1 to 3, where something is connected (`sample2` to
    /// `sample4`).
    pub more: [Option<Image<'a>>; MAX_INPUTS - 1],
    pub frame: f32,
    pub fps: f32,
    /// Output pixels per scene pixel (previews render smaller).
    pub scale: f32,
}

/// Per-pixel state while the code runs.
pub struct Env<'a> {
    locals: Vec<V>,
    base: usize,
    ret: V,
    steps: u32,
    uniforms: &'a [V],
    image: Image<'a>,
    more: [Option<Image<'a>>; MAX_INPUTS - 1],
    uv: V,
    pos: V,
    size: V,
    frame: f32,
    time: f32,
    scale: f32,
}

type Ex = Box<dyn Fn(&mut Env) -> V + Send + Sync>;
type St = Box<dyn Fn(&mut Env) -> Flow + Send + Sync>;

#[derive(Clone, Copy, PartialEq)]
enum Flow {
    Next,
    Return,
}

struct Expr {
    ty: Ty,
    f: Ex,
}

struct FnDef {
    name: String,
    params: Vec<Ty>,
    ret: Ty,
    locals: usize,
    body: St,
}

/// Compiled code, ready to run on any number of threads.
pub struct Program {
    pub uniforms: Vec<Uniform>,
    pub meta: Meta,
    /// A code node's `pixel`; None in a peg motion.
    pixel: Option<Arc<FnDef>>,
    /// A peg motion's functions, as in [`MOTION`]: position, angle,
    /// scale, depth.
    moves: [Option<Arc<FnDef>>; 4],
}

/// What code is for: a code node (a `pixel` function) or a motion on a
/// peg (any of [`MOTION`]'s functions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Pixel,
    Motion,
}

/// A peg motion's functions: name, what it returns, and the line that
/// shows how it's written. Each is optional; a motion needs one.
pub const MOTION: [(&str, Ty, &str); 4] = [
    ("position", Ty::Vec2, "vec2 position()"),
    ("angle", Ty::Float, "float angle()"),
    ("scale", Ty::Vec2, "vec2 scale()"),
    ("depth", Ty::Float, "float depth()"),
];

/// What a motion's code gives on one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    /// Added to the peg's position, in stage pixels (y down).
    pub position: [f32; 2],
    /// Added to its angle, in degrees (positive turns clockwise on
    /// screen).
    pub angle: f32,
    /// Times its scale.
    pub scale: [f32; 2],
    /// Added to its depth.
    pub depth: f32,
}

impl Default for Moved {
    fn default() -> Self {
        Moved {
            position: [0.0; 2],
            angle: 0.0,
            scale: [1.0; 2],
            depth: 0.0,
        }
    }
}

// ---- Lexer ------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f32),
    Id(String),
    P(&'static str),
    End,
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    line: usize,
    column: usize,
}

const PUNCT: [&str; 29] = [
    "++", "--", "+=", "-=", "*=", "/=", "==", "!=", "<=", ">=", "&&", "||", "(", ")", "{", "}",
    ",", ";", ".", "+", "-", "*", "/", "%", "=", "<", ">", "!", "?",
];

fn lex(src: &str) -> Result<Vec<Token>, Error> {
    let chars: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut col) = (0usize, 1usize, 1usize);
    let mut out = Vec::new();
    let err = |line, column, m: &str| Error {
        line,
        column,
        message: m.to_owned(),
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            col += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            let (l, cl) = (line, col);
            i += 2;
            col += 2;
            loop {
                if i + 1 >= chars.len() {
                    return Err(err(l, cl, "This comment is never closed with */."));
                }
                if chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    col += 2;
                    break;
                }
                if chars[i] == '\n' {
                    line += 1;
                    col = 1;
                } else {
                    col += 1;
                }
                i += 1;
            }
            continue;
        }
        let start_col = col;
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                i += 1;
                if i < chars.len() && (chars[i] == '-' || chars[i] == '+') {
                    i += 1;
                }
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            // GLSL's float suffix.
            let text: String = chars[start..i].iter().collect();
            if i < chars.len() && chars[i] == 'f' {
                i += 1;
            }
            let n: f32 = text
                .parse()
                .map_err(|_| err(line, start_col, &format!("{text} isn't a number.")))?;
            col += i - start;
            out.push(Token {
                tok: Tok::Num(n),
                line,
                column: start_col,
            });
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            col += i - start;
            out.push(Token {
                tok: Tok::Id(chars[start..i].iter().collect()),
                line,
                column: start_col,
            });
            continue;
        }
        let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        let p = PUNCT
            .iter()
            .find(|p| p.len() == 2 && **p == two)
            .or_else(|| PUNCT.iter().find(|p| p.len() == 1 && p.starts_with(c)))
            .or(if c == ':' { Some(&":") } else { None });
        match p {
            Some(p) => {
                i += p.len();
                col += p.len();
                out.push(Token {
                    tok: Tok::P(p),
                    line,
                    column: start_col,
                });
            }
            None if c == '#' => {
                return Err(err(
                    line,
                    start_col,
                    "# lines (#define, #ifdef…) aren't available. Use const float NAME = 1.0; for a constant.",
                ))
            }
            None => return Err(err(line, start_col, &format!("'{c}' can't be used here."))),
        }
    }
    out.push(Token {
        tok: Tok::End,
        line,
        column: col,
    });
    Ok(out)
}

// ---- Values -----------------------------------------------------------------

fn bool_v(b: bool) -> V {
    [if b { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0]
}

/// Component `i` of a value of type `ty`, a float broadcasting to all.
fn comp(v: &V, ty: Ty, i: usize) -> f32 {
    if ty.width() == 1 {
        v[0]
    } else {
        v[i]
    }
}

fn map1(v: V, f: impl Fn(f32) -> f32) -> V {
    [f(v[0]), f(v[1]), f(v[2]), f(v[3])]
}

/// Bilinear sample at uv (0..1, top-left origin), as straight RGBA;
/// transparent outside the image.
fn sample(img: Image, uv: V) -> V {
    let (w, h) = (img.width as i64, img.height as i64);
    if w == 0 || h == 0 || img.data.len() < (w * h * 4) as usize {
        return ZERO;
    }
    let x = uv[0] * w as f32 - 0.5;
    let y = uv[1] * h as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let texel = |xi: i64, yi: i64| -> V {
        if xi < 0 || yi < 0 || xi >= w || yi >= h {
            return ZERO;
        }
        let i = ((yi * w + xi) * 4) as usize;
        let d = &img.data[i..i + 4];
        [
            d[0] as f32 / 255.0,
            d[1] as f32 / 255.0,
            d[2] as f32 / 255.0,
            d[3] as f32 / 255.0,
        ]
    };
    let (xi, yi) = (x0 as i64, y0 as i64);
    let a = texel(xi, yi);
    let b = texel(xi + 1, yi);
    let c = texel(xi, yi + 1);
    let d = texel(xi + 1, yi + 1);
    let mut p = ZERO;
    for k in 0..4 {
        let top = a[k] + (b[k] - a[k]) * fx;
        let bottom = c[k] + (d[k] - c[k]) * fx;
        p[k] = top + (bottom - top) * fy;
    }
    // Premultiplied in, straight out.
    if p[3] > 0.0 {
        for k in 0..3 {
            p[k] = (p[k] / p[3]).min(1.0);
        }
    }
    p
}

fn hash(x: f32, y: f32) -> f32 {
    let mut h = (x.to_bits()).wrapping_mul(0x8da6_b343) ^ (y.to_bits()).wrapping_mul(0xd816_3841);
    h = (h ^ (h >> 13)).wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// Smooth value noise in 0..1.
fn noise(x: f32, y: f32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (s(fx), s(fy));
    let a = hash(x0, y0);
    let b = hash(x0 + 1.0, y0);
    let c = hash(x0, y0 + 1.0);
    let d = hash(x0 + 1.0, y0 + 1.0);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

fn rgb_to_hsv(c: V) -> V {
    let (r, g, b) = (c[0], c[1], c[2]);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max <= 0.0 { 0.0 } else { d / max };
    [h, s, max, c[3]]
}

fn hsv_to_rgb(c: V) -> V {
    let (h, s, v) = (c[0].rem_euclid(1.0) * 6.0, c[1].clamp(0.0, 1.0), c[2]);
    let f = |n: f32| {
        let k = (n + h) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0), c[3]]
}

// ---- Parser and compiler ------------------------------------------------------

struct Local {
    name: String,
    ty: Ty,
    slot: usize,
}

struct Compiler<'s> {
    src: &'s str,
    toks: Vec<Token>,
    at: usize,
    uniforms: Vec<Uniform>,
    funcs: Vec<Arc<FnDef>>,
    scopes: Vec<Vec<Local>>,
    locals: usize,
    ret: Ty,
}

type R<T> = Result<T, Error>;

impl<'s> Compiler<'s> {
    fn peek(&self) -> &Tok {
        &self.toks[self.at].tok
    }

    fn here(&self) -> (usize, usize) {
        let t = &self.toks[self.at];
        (t.line, t.column)
    }

    /// Names in reach here, for "did you mean" after a typo.
    fn known_names(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .scopes
            .iter()
            .flatten()
            .map(|l| l.name.clone())
            .chain(self.uniforms.iter().map(|u| u.name.clone()))
            .chain(self.funcs.iter().map(|f| f.name.clone()))
            .collect();
        out.extend(tools::HELP.iter().map(|h| h.name.to_owned()));
        out
    }

    fn fail<T>(&self, message: impl Into<String>) -> R<T> {
        let (line, column) = self.here();
        Err(Error {
            line,
            column,
            message: message.into(),
        })
    }

    fn next(&mut self) -> Tok {
        let t = self.toks[self.at].tok.clone();
        if self.at + 1 < self.toks.len() {
            self.at += 1;
        }
        t
    }

    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::P(q) if *q == p)
    }

    fn eat(&mut self, p: &str) -> bool {
        if self.is(p) {
            self.next();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, p: &str) -> R<()> {
        if self.eat(p) {
            Ok(())
        } else {
            self.fail(format!("Expected '{p}' here."))
        }
    }

    fn ident(&mut self) -> R<String> {
        match self.peek().clone() {
            Tok::Id(s) => {
                self.next();
                Ok(s)
            }
            _ => self.fail("Expected a name here."),
        }
    }

    fn type_name(name: &str) -> Option<Ty> {
        Some(match name {
            "float" | "int" => Ty::Float,
            "vec2" => Ty::Vec2,
            "vec3" => Ty::Vec3,
            "vec4" => Ty::Vec4,
            "bool" => Ty::Bool,
            _ => return None,
        })
    }

    fn peek_type(&self) -> Option<Ty> {
        match self.peek() {
            Tok::Id(s) => Self::type_name(s),
            _ => None,
        }
    }

    fn lookup(&self, name: &str) -> Option<(usize, Ty)> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|s| s.iter().rev())
            .find(|l| l.name == name)
            .map(|l| (l.slot, l.ty))
    }

    fn declare(&mut self, name: String, ty: Ty) -> R<usize> {
        if Self::type_name(&name).is_some() {
            return self.fail(format!("{name} is a type, not a name you can use."));
        }
        let slot = self.locals;
        self.locals += 1;
        self.scopes
            .last_mut()
            .expect("a scope")
            .push(Local { name, ty, slot });
        Ok(slot)
    }

    // ---- Top level ----

    fn program(mut self, entry: Option<Entry>) -> R<Program> {
        while *self.peek() != Tok::End {
            if matches!(self.peek(), Tok::Id(s) if s == "uniform" || s == "const") {
                self.uniform()?;
            } else {
                self.function()?;
            }
        }
        let at_start = |message: String| Error {
            line: 1,
            column: 1,
            message,
        };
        let find = |name: &str| self.funcs.iter().find(|f| f.name == name).cloned();
        let pixel = find("pixel");
        let moves = MOTION.map(|(name, ..)| find(name));
        // Either kind: whichever the code has.
        let entry = entry.unwrap_or(if pixel.is_none() && moves.iter().any(Option::is_some) {
            Entry::Motion
        } else {
            Entry::Pixel
        });
        let (pixel, moves) = match entry {
            Entry::Pixel => {
                let pixel = pixel.ok_or_else(|| {
                    at_start("The code needs a pixel function: vec4 pixel(vec2 uv) { … }".into())
                })?;
                if pixel.ret != Ty::Vec4 || !(pixel.params.is_empty() || pixel.params == [Ty::Vec2])
                {
                    return Err(at_start(
                        "pixel must be written vec4 pixel(vec2 uv).".into(),
                    ));
                }
                (Some(pixel), Default::default())
            }
            Entry::Motion => {
                if moves.iter().all(Option::is_none) {
                    return Err(at_start(
                        "A motion needs at least one of: vec2 position(), float angle(), \
                         vec2 scale(), float depth()."
                            .into(),
                    ));
                }
                for (f, (_, ty, written)) in moves.iter().zip(MOTION) {
                    if let Some(f) = f.as_ref().filter(|f| f.ret != ty || !f.params.is_empty()) {
                        return Err(at_start(format!("{} must be written {written}.", f.name)));
                    }
                }
                (None, moves)
            }
        };
        let (meta, _) = read_meta(self.src);
        Ok(Program {
            uniforms: self.uniforms,
            meta,
            pixel,
            moves,
        })
    }

    fn uniform(&mut self) -> R<()> {
        // `const` at the top is a uniform nobody sets: a named constant.
        let hidden = matches!(self.next(), Tok::Id(t) if t == "const");
        let Some(ty) = self.peek_type() else {
            return self.fail("A uniform needs a type: float, vec2, vec3, vec4 or bool.");
        };
        let whole = matches!(self.peek(), Tok::Id(t) if t == "int");
        self.next();
        let line = self.toks[self.at].line;
        let name = self.ident()?;
        if self.uniforms.iter().any(|u| u.name == name) {
            return self.fail(format!("{name} is already a uniform."));
        }
        let default = if self.eat("=") {
            let e = self.expr()?;
            if e.ty != ty {
                return self.fail(format!(
                    "{name} is a {}, but this is a {}.",
                    ty.name(),
                    e.ty.name()
                ));
            }
            // Constant: no image, no locals.
            let mut env = empty_env();
            (e.f)(&mut env)
        } else {
            ZERO
        };
        self.expect(";")?;
        let comment = self
            .src
            .lines()
            .nth(line - 1)
            .and_then(|l| l.split_once("//"))
            .map_or("", |(_, c)| c);
        let (lead, notes) = annotations(comment);
        let mut u = Uniform {
            name,
            ty,
            default,
            range: parse_range(lead),
            section: read_meta(self.src).1.get(line - 1).cloned().flatten(),
            whole,
            hidden,
            ..Uniform::default()
        };
        for (k, v) in notes {
            match k {
                "label" => u.label = Some(v.to_owned()),
                "help" => u.help = Some(v.to_owned()),
                "step" => u.step = v.parse().ok().filter(|s: &f32| *s > 0.0),
                "choice" if ty == Ty::Float => {
                    u.control = Control::Choice(
                        v.split(',')
                            .map(|c| c.trim().to_owned())
                            .filter(|c| !c.is_empty())
                            .collect(),
                    )
                }
                "point" if ty == Ty::Vec2 => u.control = Control::Point,
                "angle" if ty == Ty::Float => u.control = Control::Angle,
                "choice" | "point" | "angle" => {
                    return self.fail(format!(
                        "@{k} doesn't fit a {}: @choice and @angle are for float, @point for vec2.",
                        ty.name()
                    ))
                }
                _ => {}
            }
        }
        self.uniforms.push(u);
        Ok(())
    }

    fn function(&mut self) -> R<()> {
        let ret = match self.peek_type() {
            Some(t) => t,
            None if matches!(self.peek(), Tok::Id(t) if t == "void") => {
                return self.fail(
                    "Functions here always return a value. Write vec4 pixel(vec2 uv) { … return colour; } instead of void mainImage or void main.",
                )
            }
            None => {
                return self
                    .fail("Expected a uniform or a function here, like vec4 pixel(vec2 uv) { … }.")
            }
        };
        self.next();
        let name = self.ident()?;
        if self.funcs.iter().any(|f| f.name == name) {
            return self.fail(format!("{name} is already a function."));
        }
        self.expect("(")?;
        self.scopes = vec![Vec::new()];
        self.locals = 0;
        let mut params = Vec::new();
        if !self.is(")") {
            loop {
                let Some(ty) = self.peek_type() else {
                    return self.fail("A parameter needs a type.");
                };
                self.next();
                let p = self.ident()?;
                self.declare(p, ty)?;
                params.push(ty);
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        self.ret = ret;
        let body = self.block()?;
        // Functions are defined before use, so none can call itself.
        self.funcs.push(Arc::new(FnDef {
            name,
            params,
            ret,
            locals: self.locals,
            body,
        }));
        Ok(())
    }

    // ---- Statements ----

    fn block(&mut self) -> R<St> {
        self.expect("{")?;
        self.scopes.push(Vec::new());
        let mut stmts = Vec::new();
        while !self.is("}") {
            if *self.peek() == Tok::End {
                return self.fail("Expected '}' to close this block.");
            }
            stmts.push(self.statement()?);
        }
        self.next();
        self.scopes.pop();
        Ok(Box::new(move |env: &mut Env| {
            for s in &stmts {
                if s(env) == Flow::Return {
                    return Flow::Return;
                }
            }
            Flow::Next
        }))
    }

    fn statement(&mut self) -> R<St> {
        if self.is("{") {
            return self.block();
        }
        if let Tok::Id(word) = self.peek().clone() {
            match word.as_str() {
                "return" => {
                    self.next();
                    let e = self.expr()?;
                    if e.ty != self.ret {
                        return self.fail(format!(
                            "This returns a {}, but the function returns a {}.",
                            e.ty.name(),
                            self.ret.name()
                        ));
                    }
                    self.expect(";")?;
                    let f = e.f;
                    return Ok(Box::new(move |env: &mut Env| {
                        env.ret = f(env);
                        Flow::Return
                    }));
                }
                "if" => return self.if_statement(),
                "for" => return self.for_statement(),
                // A local constant is a local value.
                "const" => {
                    self.next();
                    return self.statement();
                }
                _ => {}
            }
            if let Some(ty) = Self::type_name(&word) {
                // A declaration, unless it's a constructor call like vec4(…).
                if matches!(self.toks.get(self.at + 1).map(|t| &t.tok), Some(Tok::Id(_))) {
                    self.next();
                    let s = self.declaration(ty)?;
                    self.expect(";")?;
                    return Ok(s);
                }
            }
        }
        let s = self.simple()?;
        self.expect(";")?;
        Ok(s)
    }

    fn declaration(&mut self, ty: Ty) -> R<St> {
        let name = self.ident()?;
        let init = if self.eat("=") {
            let e = self.expr()?;
            if e.ty != ty {
                return self.fail(format!(
                    "{name} is a {}, but this is a {}.",
                    ty.name(),
                    e.ty.name()
                ));
            }
            Some(e.f)
        } else {
            None
        };
        let slot = self.declare(name, ty)?;
        Ok(Box::new(move |env: &mut Env| {
            let v = init.as_ref().map_or(ZERO, |f| f(env));
            let b = env.base;
            env.locals[b + slot] = v;
            Flow::Next
        }))
    }

    /// An assignment, ++/--, or a bare expression.
    fn simple(&mut self) -> R<St> {
        if let Tok::Id(name) = self.peek().clone() {
            if let Some((slot, ty)) = self.lookup(&name) {
                let save = self.at;
                self.next();
                // A swizzle on the left: c.rgb = …
                let mut lanes: Option<Vec<usize>> = None;
                if self.is(".") {
                    self.next();
                    let sw = self.ident()?;
                    lanes = Some(self.swizzle_lanes(&sw, ty)?);
                }
                let target_ty = lanes.as_ref().map_or(ty, |l| Ty::vec(l.len()));
                for (op, bin) in [
                    ("=", None),
                    ("+=", Some("+")),
                    ("-=", Some("-")),
                    ("*=", Some("*")),
                    ("/=", Some("/")),
                ] {
                    if self.is(op) {
                        self.next();
                        let rhs = self.expr()?;
                        let rhs = match bin {
                            Some(b) => {
                                let cur = self.read_target(slot, ty, lanes.clone());
                                self.binary(b, cur, rhs)?
                            }
                            None => rhs,
                        };
                        if rhs.ty != target_ty {
                            return self.fail(format!(
                                "This is a {}, but {name} needs a {}.",
                                rhs.ty.name(),
                                target_ty.name()
                            ));
                        }
                        return Ok(write_target(slot, lanes, rhs.f));
                    }
                }
                for (op, d) in [("++", 1.0f32), ("--", -1.0)] {
                    if self.is(op) && lanes.is_none() && ty == Ty::Float {
                        self.next();
                        return Ok(Box::new(move |env: &mut Env| {
                            let b = env.base;
                            env.locals[b + slot][0] += d;
                            Flow::Next
                        }));
                    }
                }
                self.at = save;
            }
        }
        let e = self.expr()?;
        let f = e.f;
        Ok(Box::new(move |env: &mut Env| {
            f(env);
            Flow::Next
        }))
    }

    fn read_target(&self, slot: usize, ty: Ty, lanes: Option<Vec<usize>>) -> Expr {
        match lanes {
            None => Expr {
                ty,
                f: Box::new(move |env: &mut Env| env.locals[env.base + slot]),
            },
            Some(l) => {
                let n = l.len();
                Expr {
                    ty: Ty::vec(n),
                    f: Box::new(move |env: &mut Env| {
                        let v = env.locals[env.base + slot];
                        let mut o = ZERO;
                        for (i, &k) in l.iter().enumerate() {
                            o[i] = v[k];
                        }
                        o
                    }),
                }
            }
        }
    }

    fn if_statement(&mut self) -> R<St> {
        self.next();
        self.expect("(")?;
        let c = self.expr()?;
        if c.ty != Ty::Bool {
            return self.fail("An if needs a true-or-false test, like a > 0.5.");
        }
        self.expect(")")?;
        let then = self.statement()?;
        let otherwise = if matches!(self.peek(), Tok::Id(s) if s == "else") {
            self.next();
            Some(self.statement()?)
        } else {
            None
        };
        let c = c.f;
        Ok(Box::new(move |env: &mut Env| {
            if c(env)[0] != 0.0 {
                then(env)
            } else if let Some(o) = &otherwise {
                o(env)
            } else {
                Flow::Next
            }
        }))
    }

    /// for (int i = 0; i < n; i++) …, with a ceiling on turns.
    fn for_statement(&mut self) -> R<St> {
        self.next();
        self.expect("(")?;
        self.scopes.push(Vec::new());
        let init = match self.peek_type() {
            Some(ty) => {
                self.next();
                self.declaration(ty)?
            }
            None => self.simple()?,
        };
        self.expect(";")?;
        let cond = self.expr()?;
        if cond.ty != Ty::Bool {
            return self.fail("A for loop needs a test, like i < 8.");
        }
        self.expect(";")?;
        let step = self.simple()?;
        self.expect(")")?;
        let body = self.statement()?;
        self.scopes.pop();
        let cond = cond.f;
        Ok(Box::new(move |env: &mut Env| {
            init(env);
            while cond(env)[0] != 0.0 {
                env.steps += 1;
                if env.steps > MAX_STEPS {
                    break;
                }
                if body(env) == Flow::Return {
                    return Flow::Return;
                }
                step(env);
            }
            Flow::Next
        }))
    }

    // ---- Expressions ----

    fn expr(&mut self) -> R<Expr> {
        let c = self.or()?;
        if self.eat("?") {
            if c.ty != Ty::Bool {
                return self.fail("Before ? goes a true-or-false test.");
            }
            let a = self.expr()?;
            self.expect(":")?;
            let b = self.expr()?;
            if a.ty != b.ty {
                return self.fail(format!(
                    "Both sides of : must match ({} and {}).",
                    a.ty.name(),
                    b.ty.name()
                ));
            }
            let ty = a.ty;
            let (c, a, b) = (c.f, a.f, b.f);
            return Ok(Expr {
                ty,
                f: Box::new(move |env: &mut Env| if c(env)[0] != 0.0 { a(env) } else { b(env) }),
            });
        }
        Ok(c)
    }

    fn or(&mut self) -> R<Expr> {
        let mut l = self.and()?;
        while self.eat("||") {
            let r = self.and()?;
            l = self.logic(l, r, true)?;
        }
        Ok(l)
    }

    fn and(&mut self) -> R<Expr> {
        let mut l = self.equality()?;
        while self.eat("&&") {
            let r = self.equality()?;
            l = self.logic(l, r, false)?;
        }
        Ok(l)
    }

    fn logic(&self, l: Expr, r: Expr, or: bool) -> R<Expr> {
        if l.ty != Ty::Bool || r.ty != Ty::Bool {
            return self.fail("&& and || join true-or-false tests.");
        }
        let (a, b) = (l.f, r.f);
        Ok(Expr {
            ty: Ty::Bool,
            f: if or {
                Box::new(move |env: &mut Env| bool_v(a(env)[0] != 0.0 || b(env)[0] != 0.0))
            } else {
                Box::new(move |env: &mut Env| bool_v(a(env)[0] != 0.0 && b(env)[0] != 0.0))
            },
        })
    }

    fn equality(&mut self) -> R<Expr> {
        let mut l = self.comparison()?;
        loop {
            let eq = if self.eat("==") {
                true
            } else if self.eat("!=") {
                false
            } else {
                return Ok(l);
            };
            let r = self.comparison()?;
            if l.ty != r.ty {
                return self.fail(format!(
                    "Can't compare a {} with a {}.",
                    l.ty.name(),
                    r.ty.name()
                ));
            }
            let n = l.ty.width();
            let (a, b) = (l.f, r.f);
            l = Expr {
                ty: Ty::Bool,
                f: Box::new(move |env: &mut Env| {
                    let (x, y) = (a(env), b(env));
                    let same = (0..n).all(|i| x[i] == y[i]);
                    bool_v(same == eq)
                }),
            };
        }
    }

    fn comparison(&mut self) -> R<Expr> {
        let mut l = self.additive()?;
        loop {
            let op = ["<=", ">=", "<", ">"].into_iter().find(|p| self.is(p));
            let Some(op) = op else { return Ok(l) };
            self.next();
            let r = self.additive()?;
            if l.ty != Ty::Float || r.ty != Ty::Float {
                return self.fail("< and > compare numbers (floats).");
            }
            let (a, b) = (l.f, r.f);
            let f: Ex = match op {
                "<" => Box::new(move |env: &mut Env| bool_v(a(env)[0] < b(env)[0])),
                ">" => Box::new(move |env: &mut Env| bool_v(a(env)[0] > b(env)[0])),
                "<=" => Box::new(move |env: &mut Env| bool_v(a(env)[0] <= b(env)[0])),
                _ => Box::new(move |env: &mut Env| bool_v(a(env)[0] >= b(env)[0])),
            };
            l = Expr { ty: Ty::Bool, f };
        }
    }

    fn additive(&mut self) -> R<Expr> {
        let mut l = self.multiplicative()?;
        loop {
            let op = if self.is("+") {
                "+"
            } else if self.is("-") {
                "-"
            } else {
                return Ok(l);
            };
            self.next();
            let r = self.multiplicative()?;
            l = self.binary(op, l, r)?;
        }
    }

    fn multiplicative(&mut self) -> R<Expr> {
        let mut l = self.unary()?;
        loop {
            let op = ["*", "/", "%"].into_iter().find(|p| self.is(p));
            let Some(op) = op else { return Ok(l) };
            self.next();
            let r = self.unary()?;
            l = self.binary(op, l, r)?;
        }
    }

    /// Arithmetic, component by component; a float on one side spreads
    /// to every component of the other.
    fn binary(&self, op: &str, l: Expr, r: Expr) -> R<Expr> {
        if !l.ty.is_numeric() || !r.ty.is_numeric() {
            return self.fail(format!("{op} works on numbers and vectors."));
        }
        let ty = if l.ty == r.ty {
            l.ty
        } else if l.ty == Ty::Float {
            r.ty
        } else if r.ty == Ty::Float {
            l.ty
        } else {
            return self.fail(format!(
                "Can't {op} a {} and a {}.",
                l.ty.name(),
                r.ty.name()
            ));
        };
        let (lt, rt) = (l.ty, r.ty);
        let (a, b) = (l.f, r.f);
        let f: fn(f32, f32) -> f32 = match op {
            "+" => |x, y| x + y,
            "-" => |x, y| x - y,
            "*" => |x, y| x * y,
            "/" => |x, y| x / y,
            _ => |x, y| x - y * (x / y).floor(),
        };
        Ok(Expr {
            ty,
            f: Box::new(move |env: &mut Env| {
                let (x, y) = (a(env), b(env));
                [
                    f(comp(&x, lt, 0), comp(&y, rt, 0)),
                    f(comp(&x, lt, 1), comp(&y, rt, 1)),
                    f(comp(&x, lt, 2), comp(&y, rt, 2)),
                    f(comp(&x, lt, 3), comp(&y, rt, 3)),
                ]
            }),
        })
    }

    fn unary(&mut self) -> R<Expr> {
        if self.eat("-") {
            let e = self.unary()?;
            if !e.ty.is_numeric() {
                return self.fail("- goes before a number or vector.");
            }
            let f = e.f;
            return Ok(Expr {
                ty: e.ty,
                f: Box::new(move |env: &mut Env| map1(f(env), |x| -x)),
            });
        }
        if self.eat("!") {
            let e = self.unary()?;
            if e.ty != Ty::Bool {
                return self.fail("! goes before a true-or-false test.");
            }
            let f = e.f;
            return Ok(Expr {
                ty: Ty::Bool,
                f: Box::new(move |env: &mut Env| bool_v(f(env)[0] == 0.0)),
            });
        }
        if self.eat("+") {
            return self.unary();
        }
        self.postfix()
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        while self.eat(".") {
            let sw = self.ident()?;
            let lanes = self.swizzle_lanes(&sw, e.ty)?;
            let f = e.f;
            e = Expr {
                ty: Ty::vec(lanes.len()),
                f: Box::new(move |env: &mut Env| {
                    let v = f(env);
                    let mut o = ZERO;
                    for (i, &k) in lanes.iter().enumerate() {
                        o[i] = v[k];
                    }
                    o
                }),
            };
        }
        Ok(e)
    }

    fn swizzle_lanes(&self, sw: &str, ty: Ty) -> R<Vec<usize>> {
        if ty.width() < 2 || sw.is_empty() || sw.len() > 4 {
            return self.fail(format!(".{sw} needs a vector."));
        }
        sw.chars()
            .map(|c| {
                let k = match c {
                    'x' | 'r' => 0,
                    'y' | 'g' => 1,
                    'z' | 'b' => 2,
                    'w' | 'a' => 3,
                    _ => usize::MAX,
                };
                if k < ty.width() {
                    Ok(k)
                } else {
                    self.fail(format!("A {} has no .{c}.", ty.name()))
                }
            })
            .collect()
    }

    fn primary(&mut self) -> R<Expr> {
        match self.peek().clone() {
            Tok::Num(n) => {
                self.next();
                Ok(Expr {
                    ty: Ty::Float,
                    f: Box::new(move |_: &mut Env| [n, n, n, n]),
                })
            }
            Tok::P("(") => {
                self.next();
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Id(name) => {
                self.next();
                if name == "true" || name == "false" {
                    let v = bool_v(name == "true");
                    return Ok(Expr {
                        ty: Ty::Bool,
                        f: Box::new(move |_: &mut Env| v),
                    });
                }
                if self.is("(") {
                    // A call that doesn't fit points at its name.
                    let named = {
                        let t = &self.toks[self.at - 1];
                        (t.line, t.column)
                    };
                    self.next();
                    let mut args = Vec::new();
                    if !self.is(")") {
                        loop {
                            args.push(self.expr()?);
                            if !self.eat(",") {
                                break;
                            }
                        }
                    }
                    self.expect(")")?;
                    return self.call(&name, args).map_err(|e| Error {
                        line: named.0,
                        column: named.1,
                        ..e
                    });
                }
                if let Some((slot, ty)) = self.lookup(&name) {
                    return Ok(Expr {
                        ty,
                        f: Box::new(move |env: &mut Env| env.locals[env.base + slot]),
                    });
                }
                if let Some(i) = self.uniforms.iter().position(|u| u.name == name) {
                    let ty = self.uniforms[i].ty;
                    return Ok(Expr {
                        ty,
                        f: Box::new(move |env: &mut Env| {
                            env.uniforms.get(i).copied().unwrap_or(ZERO)
                        }),
                    });
                }
                let global: Option<(Ty, Ex)> = match name.as_str() {
                    "uv" => Some((Ty::Vec2, Box::new(|env: &mut Env| env.uv))),
                    "pos" => Some((Ty::Vec2, Box::new(|env: &mut Env| env.pos))),
                    "size" => Some((Ty::Vec2, Box::new(|env: &mut Env| env.size))),
                    "texel" => Some((
                        Ty::Vec2,
                        Box::new(|env: &mut Env| {
                            [
                                1.0 / env.size[0].max(1.0),
                                1.0 / env.size[1].max(1.0),
                                0.0,
                                0.0,
                            ]
                        }),
                    )),
                    "frame" => Some((Ty::Float, Box::new(|env: &mut Env| [env.frame; 4]))),
                    "time" => Some((Ty::Float, Box::new(|env: &mut Env| [env.time; 4]))),
                    "scale" => Some((Ty::Float, Box::new(|env: &mut Env| [env.scale; 4]))),
                    "PI" => Some((Ty::Float, Box::new(|_: &mut Env| [std::f32::consts::PI; 4]))),
                    _ => None,
                };
                match global {
                    Some((ty, f)) => Ok(Expr { ty, f }),
                    None => self.fail(format!(
                        "{name} isn't defined.{}",
                        tools::glsl_hint(&name)
                            .map(|h| format!(" {h}"))
                            .unwrap_or_else(|| tools::did_you_mean(&name, &self.known_names()))
                    )),
                }
            }
            _ => self.fail("Expected a value here."),
        }
    }

    fn call(&mut self, name: &str, args: Vec<Expr>) -> R<Expr> {
        // Constructors: float(x), vec3(c.rgb, 1.0)…
        if let Some(ty) = Self::type_name(name) {
            if ty == Ty::Bool {
                return self.fail("bool(…) isn't available; compare instead, like x > 0.5.");
            }
            let n = ty.width();
            if args.len() == 1 && args[0].ty == Ty::Float {
                let f = args.into_iter().next().map(|a| a.f).expect("one");
                return Ok(Expr {
                    ty,
                    f: Box::new(move |env: &mut Env| {
                        let v = f(env)[0];
                        [v, v, v, v]
                    }),
                });
            }
            let total: usize = args.iter().map(|a| a.ty.width()).sum();
            if args.iter().any(|a| !a.ty.is_numeric()) || total != n {
                return self.fail(format!(
                    "{name}(…) needs {n} numbers in all; these make {total}."
                ));
            }
            let parts: Vec<(usize, Ex)> = args.into_iter().map(|a| (a.ty.width(), a.f)).collect();
            return Ok(Expr {
                ty,
                f: Box::new(move |env: &mut Env| {
                    let mut o = ZERO;
                    let mut k = 0;
                    for (w, f) in &parts {
                        let v = f(env);
                        for &c in v.iter().take(*w) {
                            o[k] = c;
                            k += 1;
                        }
                    }
                    o
                }),
            });
        }
        // The code's own functions.
        if let Some(def) = self.funcs.iter().find(|f| f.name == name).cloned() {
            if args.len() != def.params.len()
                || args.iter().zip(&def.params).any(|(a, p)| a.ty != *p)
            {
                let wants: Vec<_> = def.params.iter().map(|p| p.name()).collect();
                return self.fail(format!("{name} takes ({}).", wants.join(", ")));
            }
            let args: Vec<Ex> = args.into_iter().map(|a| a.f).collect();
            let ret = def.ret;
            return Ok(Expr {
                ty: ret,
                f: Box::new(move |env: &mut Env| call_fn(&def, &args, env)),
            });
        }
        self.builtin(name, args)
    }

    fn builtin(&self, name: &str, args: Vec<Expr>) -> R<Expr> {
        let tys: Vec<Ty> = args.iter().map(|a| a.ty).collect();
        let mut fs: Vec<Ex> = args.into_iter().map(|a| a.f).collect();
        let bad = |want: &str| self.fail::<Expr>(format!("{name} takes {want}."));
        let gen = |t: Ty| t.is_numeric();
        // One number or vector in, the same out, component by component.
        let unary: Option<fn(f32) -> f32> = match name {
            "sin" => Some(f32::sin),
            "cos" => Some(f32::cos),
            "tan" => Some(f32::tan),
            "asin" => Some(|x: f32| x.clamp(-1.0, 1.0).asin()),
            "acos" => Some(|x: f32| x.clamp(-1.0, 1.0).acos()),
            "abs" => Some(f32::abs),
            "floor" => Some(f32::floor),
            "ceil" => Some(f32::ceil),
            "round" => Some(f32::round),
            "fract" => Some(|x: f32| x - x.floor()),
            "sqrt" => Some(|x: f32| x.max(0.0).sqrt()),
            "exp" => Some(f32::exp),
            "log" => Some(|x: f32| x.max(1e-20).ln()),
            "sign" => Some(f32::signum),
            "radians" => Some(f32::to_radians),
            "degrees" => Some(f32::to_degrees),
            "saturate" => Some(|x: f32| x.clamp(0.0, 1.0)),
            _ => None,
        };
        if let Some(op) = unary {
            if tys.len() != 1 || !gen(tys[0]) {
                return bad("one number or vector");
            }
            let f = fs.pop().expect("one");
            return Ok(Expr {
                ty: tys[0],
                f: Box::new(move |env: &mut Env| map1(f(env), op)),
            });
        }
        // Two of the same (a float spreads).
        let binary: Option<fn(f32, f32) -> f32> = match name {
            "pow" => Some(|x: f32, y: f32| x.max(0.0).powf(y)),
            "min" => Some(f32::min),
            "max" => Some(f32::max),
            "mod" => Some(|x: f32, y: f32| x - y * (x / y).floor()),
            "step" => Some(|edge: f32, x: f32| if x < edge { 0.0 } else { 1.0 }),
            "atan" if tys.len() == 2 => Some(f32::atan2),
            "atan" => None,
            _ => None,
        };
        if name == "atan" && tys.len() == 1 {
            if !gen(tys[0]) {
                return bad("one number, or y and x");
            }
            let f = fs.pop().expect("one");
            return Ok(Expr {
                ty: tys[0],
                f: Box::new(move |env: &mut Env| map1(f(env), f32::atan)),
            });
        }
        if let Some(op) = binary {
            if tys.len() != 2 || !gen(tys[0]) || !gen(tys[1]) {
                return bad("two numbers or vectors");
            }
            let ty = if tys[0] == tys[1] {
                tys[0]
            } else if tys[0] == Ty::Float {
                tys[1]
            } else if tys[1] == Ty::Float {
                tys[0]
            } else {
                return bad("two of the same size (or a number and a vector)");
            };
            let (lt, rt) = (tys[0], tys[1]);
            let b = fs.pop().expect("two");
            let a = fs.pop().expect("two");
            return Ok(Expr {
                ty,
                f: Box::new(move |env: &mut Env| {
                    let (x, y) = (a(env), b(env));
                    std::array::from_fn(|i| op(comp(&x, lt, i), comp(&y, rt, i)))
                }),
            });
        }
        // Three: clamp(x, lo, hi), mix(a, b, t), smoothstep(e0, e1, x).
        if matches!(name, "clamp" | "mix" | "smoothstep") {
            if tys.len() != 3 || tys.iter().any(|t| !gen(*t)) {
                return bad("three numbers or vectors");
            }
            let ty = *tys.iter().max_by_key(|t| t.width()).expect("three");
            if tys.iter().any(|t| *t != ty && *t != Ty::Float) {
                return bad("vectors of one size (numbers spread)");
            }
            let c = fs.pop().expect("three");
            let b = fs.pop().expect("three");
            let a = fs.pop().expect("three");
            let (ta, tb, tc) = (tys[0], tys[1], tys[2]);
            let op: fn(f32, f32, f32) -> f32 = match name {
                "clamp" => |x, lo, hi| x.max(lo).min(hi),
                "mix" => |a, b, t| a + (b - a) * t,
                _ => |e0, e1, x| {
                    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                },
            };
            return Ok(Expr {
                ty,
                f: Box::new(move |env: &mut Env| {
                    let (x, y, z) = (a(env), b(env), c(env));
                    std::array::from_fn(|i| op(comp(&x, ta, i), comp(&y, tb, i), comp(&z, tc, i)))
                }),
            });
        }
        let one = |fs: &mut Vec<Ex>| fs.pop().expect("arg");
        match name {
            "length" | "normalize" => {
                if tys.len() != 1 || !gen(tys[0]) {
                    return bad("one vector");
                }
                let n = tys[0].width();
                let f = one(&mut fs);
                let len = move |v: &V| (0..n).map(|i| v[i] * v[i]).sum::<f32>().sqrt();
                if name == "length" {
                    Ok(Expr {
                        ty: Ty::Float,
                        f: Box::new(move |env: &mut Env| [len(&f(env)); 4]),
                    })
                } else {
                    Ok(Expr {
                        ty: tys[0],
                        f: Box::new(move |env: &mut Env| {
                            let v = f(env);
                            let l = len(&v);
                            if l > 0.0 {
                                map1(v, |x| x / l)
                            } else {
                                v
                            }
                        }),
                    })
                }
            }
            "distance" | "dot" => {
                if tys.len() != 2 || tys[0] != tys[1] || !gen(tys[0]) {
                    return bad("two vectors of one size");
                }
                let n = tys[0].width();
                let b = fs.pop().expect("two");
                let a = fs.pop().expect("two");
                let dist = name == "distance";
                Ok(Expr {
                    ty: Ty::Float,
                    f: Box::new(move |env: &mut Env| {
                        let (x, y) = (a(env), b(env));
                        let r = if dist {
                            (0..n).map(|i| (x[i] - y[i]).powi(2)).sum::<f32>().sqrt()
                        } else {
                            (0..n).map(|i| x[i] * y[i]).sum::<f32>()
                        };
                        [r; 4]
                    }),
                })
            }
            "cross" => {
                if tys != [Ty::Vec3, Ty::Vec3] {
                    return bad("two vec3s");
                }
                let b = fs.pop().expect("two");
                let a = fs.pop().expect("two");
                Ok(Expr {
                    ty: Ty::Vec3,
                    f: Box::new(move |env: &mut Env| {
                        let (x, y) = (a(env), b(env));
                        [
                            x[1] * y[2] - x[2] * y[1],
                            x[2] * y[0] - x[0] * y[2],
                            x[0] * y[1] - x[1] * y[0],
                            0.0,
                        ]
                    }),
                })
            }
            "luma" => {
                if tys.len() != 1 || !matches!(tys[0], Ty::Vec3 | Ty::Vec4) {
                    return bad("a colour (vec3 or vec4)");
                }
                let f = one(&mut fs);
                Ok(Expr {
                    ty: Ty::Float,
                    f: Box::new(move |env: &mut Env| {
                        let c = f(env);
                        [0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]; 4]
                    }),
                })
            }
            "hsv" | "rgb" => {
                if tys.len() != 1 || !matches!(tys[0], Ty::Vec3 | Ty::Vec4) {
                    return bad("a colour (vec3 or vec4)");
                }
                let f = one(&mut fs);
                let conv: fn(V) -> V = if name == "hsv" {
                    rgb_to_hsv
                } else {
                    hsv_to_rgb
                };
                Ok(Expr {
                    ty: tys[0],
                    f: Box::new(move |env: &mut Env| conv(f(env))),
                })
            }
            "sample" | "sample2" | "sample3" | "sample4" => {
                if tys != [Ty::Vec2] {
                    return bad("a position (vec2, 0 to 1)");
                }
                let f = one(&mut fs);
                // sample reads port 0; sampleN reads port N - 1.
                let port = name[6..].parse::<usize>().map_or(0, |n| n - 1);
                Ok(Expr {
                    ty: Ty::Vec4,
                    f: Box::new(move |env: &mut Env| {
                        let uv = f(env);
                        let img = match port {
                            0 => Some(env.image),
                            n => env.more[n - 1],
                        };
                        img.map_or(ZERO, |img| sample(img, uv))
                    }),
                })
            }
            "noise" | "rand" => {
                if tys != [Ty::Vec2] {
                    return bad("a position (vec2)");
                }
                let f = one(&mut fs);
                let smooth = name == "noise";
                Ok(Expr {
                    ty: Ty::Float,
                    f: Box::new(move |env: &mut Env| {
                        let p = f(env);
                        [if smooth {
                            noise(p[0], p[1])
                        } else {
                            hash(p[0], p[1])
                        }; 4]
                    }),
                })
            }
            _ => self.fail(format!(
                "{name}(…) isn't a function Symphony knows.{}",
                tools::glsl_hint(name)
                    .map(|h| format!(" {h}"))
                    .unwrap_or_else(|| tools::did_you_mean(name, &self.known_names()))
            )),
        }
    }
}

fn write_target(slot: usize, lanes: Option<Vec<usize>>, f: Ex) -> St {
    match lanes {
        None => Box::new(move |env: &mut Env| {
            let v = f(env);
            let b = env.base;
            env.locals[b + slot] = v;
            Flow::Next
        }),
        Some(l) => Box::new(move |env: &mut Env| {
            let v = f(env);
            let b = env.base;
            for (i, &k) in l.iter().enumerate() {
                env.locals[b + slot][k] = v[i];
            }
            Flow::Next
        }),
    }
}

fn call_fn(def: &FnDef, args: &[Ex], env: &mut Env) -> V {
    let values: Vec<V> = args.iter().map(|a| a(env)).collect();
    let old = env.base;
    let base = env.locals.len();
    env.locals.resize(base + def.locals.max(values.len()), ZERO);
    env.locals[base..base + values.len()].copy_from_slice(&values);
    env.base = base;
    env.ret = ZERO;
    (def.body)(env);
    let r = env.ret;
    env.locals.truncate(base);
    env.base = old;
    r
}

fn empty_env<'a>() -> Env<'a> {
    Env {
        locals: Vec::new(),
        base: 0,
        ret: ZERO,
        steps: 0,
        uniforms: &[],
        image: Image {
            data: &[],
            width: 0,
            height: 0,
        },
        more: [None; MAX_INPUTS - 1],
        uv: ZERO,
        pos: ZERO,
        size: ZERO,
        frame: 0.0,
        time: 0.0,
        scale: 1.0,
    }
}

/// "0..1", "-1 .. 1", "0 to 100" after a uniform's //.
fn parse_range(comment: &str) -> Option<(f32, f32)> {
    let c = comment.trim();
    let (a, b) = c.split_once("..").or_else(|| c.split_once(" to "))?;
    let num = |s: &str| {
        s.split_whitespace()
            .next()
            .and_then(|w| w.trim_end_matches([',', ';']).parse::<f32>().ok())
    };
    let (lo, hi) = (num(a.rsplit(' ').next().unwrap_or(a))?, num(b)?);
    (lo < hi).then_some((lo, hi))
}

/// Check and compile a code node. The error points at the line to fix.
pub fn compile(source: &str) -> Result<Program, Error> {
    compile_as(source, Some(Entry::Pixel))
}

/// Check and compile a motion on a peg.
pub fn compile_motion(source: &str) -> Result<Program, Error> {
    compile_as(source, Some(Entry::Motion))
}

/// Check and compile `source` as `entry`, or as whichever kind it is
/// (a motion when it has motion functions and no `pixel`).
pub fn compile_as(source: &str, entry: Option<Entry>) -> Result<Program, Error> {
    let toks = lex(source)?;
    Compiler {
        src: source,
        toks,
        at: 0,
        uniforms: Vec::new(),
        funcs: Vec::new(),
        scopes: Vec::new(),
        locals: 0,
        ret: Ty::Vec4,
    }
    .program(entry)
}

impl Program {
    /// The settings Node Properties shows: the uniforms, without the
    /// constants.
    pub fn settings(&self) -> impl Iterator<Item = &Uniform> {
        self.uniforms.iter().filter(|u| !u.hidden)
    }

    /// Values for the uniforms: `given` by name, else each default.
    pub fn uniform_values(&self, given: &dyn Fn(&str) -> Option<V>) -> Vec<V> {
        self.uniforms
            .iter()
            .map(|u| {
                if u.hidden {
                    u.default
                } else {
                    given(&u.name).unwrap_or(u.default)
                }
            })
            .collect()
    }

    /// Is it a motion on a peg (not a code node)?
    pub fn is_motion(&self) -> bool {
        self.pixel.is_none()
    }

    /// A motion's offsets on `frame`. Values that aren't finite count as
    /// none. `time` counts seconds at `fps`.
    pub fn run_motion(&self, uniforms: &[V], frame: f32, fps: f32) -> Moved {
        let mut env = empty_env();
        env.uniforms = uniforms;
        env.frame = frame;
        env.time = (frame - 1.0) / if fps > 0.0 { fps } else { 24.0 };
        let mut run = |i: usize| {
            self.moves[i].as_ref().map(|f| {
                env.steps = 0;
                env.locals.clear();
                env.base = 0;
                call_fn(f, &[], &mut env)
            })
        };
        let ok = |v: f32, or: f32| if v.is_finite() { v } else { or };
        let mut out = Moved::default();
        if let Some(v) = run(0) {
            out.position = [ok(v[0], 0.0), ok(v[1], 0.0)];
        }
        if let Some(v) = run(1) {
            out.angle = ok(v[0], 0.0);
        }
        if let Some(v) = run(2) {
            out.scale = [ok(v[0], 1.0), ok(v[1], 1.0)];
        }
        if let Some(v) = run(3) {
            out.depth = ok(v[0], 0.0);
        }
        out
    }

    /// Run the code for every pixel of `inputs.image` into `out`
    /// (premultiplied RGBA, the same size). A motion does nothing here.
    pub fn run(&self, inputs: &Inputs, uniforms: &[V], out: &mut [u8]) {
        use rayon::prelude::*;
        let Some(pixel) = &self.pixel else {
            return;
        };
        let (w, h) = (inputs.image.width as usize, inputs.image.height as usize);
        if out.len() < w * h * 4 || w == 0 {
            return;
        }
        let fps = if inputs.fps > 0.0 { inputs.fps } else { 24.0 };
        out[..w * h * 4]
            .par_chunks_mut(w * 4)
            .enumerate()
            .for_each(|(y, row)| {
                let mut env = Env {
                    locals: Vec::with_capacity(64),
                    base: 0,
                    ret: ZERO,
                    steps: 0,
                    uniforms,
                    image: inputs.image,
                    more: inputs.more,
                    uv: ZERO,
                    pos: ZERO,
                    size: [w as f32, h as f32, 0.0, 0.0],
                    frame: inputs.frame,
                    time: (inputs.frame - 1.0) / fps,
                    scale: inputs.scale,
                };
                for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    env.pos = [fx, fy, 0.0, 0.0];
                    env.uv = [fx / w as f32, fy / h as f32, 0.0, 0.0];
                    env.steps = 0;
                    env.locals.clear();
                    env.base = 0;
                    let uv = env.uv;
                    let c = call_fn(pixel, &[Box::new(move |_: &mut Env| uv)], &mut env);
                    let a = if c[3].is_finite() {
                        c[3].clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    for k in 0..3 {
                        let v = if c[k].is_finite() {
                            c[k].clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        px[k] = (v * a * 255.0).round() as u8;
                    }
                    px[3] = (a * 255.0).round() as u8;
                }
            });
    }
}

/// Code a new node starts with: passes its input through unchanged, with
/// a setting to show how uniforms work.
pub const TEMPLATE: &str = "// A code node. pixel() runs for every pixel and returns its colour.
// sample(uv) reads the input; uv runs from 0 to 1 across the picture.
// Each uniform is a setting in Node Properties; // -1..1 sets its range.

uniform float brightness = 0.0; // -1..1

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    c.rgb += brightness;
    return c;
}
";

/// Code to start from: each a working effect to read and change. Some
/// match a built-in node, so that node can be opened as code.
pub const EXAMPLES: [(&str, &str); 8] = [
    (
        "Greyscale",
        "// Greyscale: the picture's lightness, without colour.
uniform float amount = 1.0; // 0..1

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    c.rgb = mix(c.rgb, vec3(luma(c)), amount);
    return c;
}
",
    ),
    (
        "Invert",
        "// Invert: every colour turns to its opposite.
uniform float amount = 1.0; // 0..1

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    c.rgb = mix(c.rgb, 1.0 - c.rgb, amount);
    return c;
}
",
    ),
    (
        "Vignette",
        "// Vignette: darker towards the edges.
uniform float strength = 0.6; // 0..1
uniform float reach = 0.7; // 0.1..1.5

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    // Round on any shape of picture.
    vec2 d = (uv - 0.5) * vec2(size.x / size.y, 1.0);
    float edge = smoothstep(reach, reach * 0.35, length(d) * 1.4);
    c.rgb *= mix(1.0, edge, strength);
    return c;
}
",
    ),
    (
        "Posterize",
        "// Posterize: a few flat steps of each colour.
uniform float steps = 4.0; // 2..16

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    c.rgb = floor(c.rgb * steps + 0.5) / steps;
    return c;
}
",
    ),
    (
        "Pixelate",
        "// Pixelate: big square pixels.
uniform float cell = 12.0; // 2..64

vec4 pixel(vec2 uv) {
    vec2 grid = cell * scale / size;
    vec2 centre = (floor(uv / grid) + 0.5) * grid;
    return sample(centre);
}
",
    ),
    (
        "Chromatic aberration",
        "// Chromatic aberration: red and blue pulled apart, like a cheap lens.
uniform float amount = 4.0; // 0..20

vec4 pixel(vec2 uv) {
    vec2 shift = (uv - 0.5) * amount * scale * texel;
    vec4 c = sample(uv);
    c.r = sample(uv + shift).r;
    c.b = sample(uv - shift).b;
    return c;
}
",
    ),
    (
        "Soft glow",
        "// Soft glow: a blurred copy of the bright parts, added back.
uniform float radius = 6.0; // 1..30
uniform float strength = 0.6; // 0..2
uniform float threshold = 0.6; // 0..1

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    vec3 glow = vec3(0.0);
    float total = 0.0;
    for (int i = 0; i < 12; i++) {
        float a = float(i) / 12.0 * 6.2832;
        for (int r = 1; r < 4; r++) {
            vec2 o = vec2(cos(a), sin(a)) * radius * float(r) / 3.0 * scale * texel;
            vec4 s = sample(uv + o);
            glow += max(s.rgb - threshold, 0.0) * s.a;
            total += 1.0;
        }
    }
    c.rgb += glow / total * strength * 3.0;
    c.a = max(c.a, min(1.0, luma(glow / total) * strength * 3.0));
    return c;
}
",
    ),
    (
        "Spotlight",
        "// @name Spotlight
// @about A pool of light. Drag its centre on the Camera view.
// @group Light and Detail
uniform vec2 centre = vec2(0.5, 0.45); // @point @label Centre
uniform float radius = 0.3; // 0.05..1 @label Size

// @section Light
uniform vec3 tint = vec3(1.0, 0.92, 0.75); // @label Colour
uniform float darkness = 0.7; // 0..1 @help How dark it is outside the light.
uniform float softness = 0.4; // 0..1 @label Soft edge
uniform float shape = 0.0; // @choice Round, Wide, Tall

vec4 pixel(vec2 uv) {
    vec4 c = sample(uv);
    // Round on any shape of picture.
    vec2 d = (uv - centre) * vec2(size.x / size.y, 1.0);
    if (shape == 1.0) {
        d.y *= 2.0;
    }
    if (shape == 2.0) {
        d.x *= 2.0;
    }
    float light = 1.0 - smoothstep(radius * (1.0 - softness), radius, length(d));
    c.rgb *= mix(vec3(1.0 - darkness), tint, light);
    return c;
}
",
    ),
];

/// Code a new motion starts with: a gentle float, to show the shape.
pub const MOTION_TEMPLATE: &str =
    "// A motion on a peg. Each function runs once a frame and is added
// to the peg's own position, angle, scale and depth. Leave out any you
// don't need. frame counts frames from 1.
uniform float height = 20.0; // 0..200 @label Height
uniform float period = 48.0; // 4..240 @label Frames per cycle

const float TAU = 6.2832;

vec2 position() {
    return vec2(0.0, sin(frame / period * TAU) * height);
}
";

/// Working motions, for **Start from** and the guide.
pub const MOTION_EXAMPLES: [(&str, &str); 4] = [
    (
        "Figure eight",
        "// @name Figure eight
// @about Loops along a figure of eight.
uniform float width = 80.0; // 0..400 @label Width
uniform float period = 72.0; // 8..240 @label Frames per loop

const float TAU = 6.2832;

vec2 position() {
    float a = frame / period * TAU;
    return vec2(sin(a), sin(a * 2.0) * 0.5) * width;
}
",
    ),
    (
        "Float",
        "// @name Float
// @about Bobs up and down and rocks a little, like something on water.
uniform float height = 12.0; // 0..100 @label Height
uniform float rock = 4.0; // 0..30 @label Rock @angle
uniform float period = 60.0; // 8..240 @label Frames per bob

const float TAU = 6.2832;

vec2 position() {
    return vec2(0.0, sin(frame / period * TAU) * height);
}

float angle() {
    // A quarter cycle behind the bob, as a floating thing tips.
    return sin(frame / period * TAU - 1.5708) * rock;
}
",
    ),
    (
        "Heartbeat",
        "// @name Heartbeat
// @about Two quick beats, then a rest.
uniform float strength = 0.15; // 0..0.5 @label Strength
uniform float period = 24.0; // 8..96 @label Frames per beat

float beat(float t) {
    // A quick swell that fades.
    return exp(-t * 18.0) * (1.0 - exp(-t * 60.0));
}

vec2 scale() {
    float t = fract(frame / period);
    float b = beat(t) + 0.6 * beat(max(t - 0.22, 0.0));
    return vec2(1.0 + b * strength * 2.0);
}
",
    ),
    (
        "Sway",
        "// @name Sway
// @about Sways like a plant in the wind, never quite repeating.
uniform float amount = 8.0; // 0..45 @label Amount @angle
uniform float speed = 1.0; // 0.1..4 @label Speed

float angle() {
    float t = frame * speed * 0.05;
    return (sin(t) + 0.5 * sin(t * 2.3 + 1.0) + 0.25 * sin(t * 5.1 + 2.0)) / 1.75 * amount;
}
",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_motion_runs_its_functions_and_leaves_out_the_rest() {
        let p = compile_motion(
            "uniform float h = 10.0; // 0..100
             vec2 position() { return vec2(frame, -h); }
             float depth() { return 2.0; }",
        )
        .expect("a motion");
        assert!(p.is_motion());
        let values = p.uniform_values(&|_| None);
        let m = p.run_motion(&values, 3.0, 24.0);
        assert_eq!(m.position, [3.0, -10.0]);
        assert_eq!((m.angle, m.scale, m.depth), (0.0, [1.0, 1.0], 2.0));
        // Either kind finds it's a motion; as a code node it isn't one.
        assert!(compile_as("float angle() { return 1.0; }", None)
            .unwrap()
            .is_motion());
        assert!(compile("float angle() { return 1.0; }").is_err());
    }

    #[test]
    fn a_motion_says_what_it_needs() {
        let e = compile_motion("float wobble() { return 1.0; }")
            .err()
            .unwrap();
        assert!(e.message.contains("at least one of"), "{e}");
        let e = compile_motion("float position() { return 1.0; }")
            .err()
            .unwrap();
        assert!(e.message.contains("vec2 position()"), "{e}");
    }

    #[test]
    fn every_motion_example_runs() {
        let examples = [("Template", MOTION_TEMPLATE)]
            .into_iter()
            .chain(MOTION_EXAMPLES);
        for (name, src) in examples {
            let p = compile_motion(src).unwrap_or_else(|e| panic!("{name}: {e}"));
            let values = p.uniform_values(&|_| None);
            let moved: Vec<Moved> = (1..48)
                .map(|f| p.run_motion(&values, f as f32, 24.0))
                .collect();
            assert!(moved.windows(2).any(|w| w[0] != w[1]), "{name} moves");
        }
    }

    fn run_one(src: &str, input: [u8; 4]) -> [u8; 4] {
        let p = compile(src).unwrap_or_else(|e| panic!("{e}"));
        let data = input.repeat(4);
        let inputs = Inputs {
            image: Image {
                data: &data,
                width: 2,
                height: 2,
            },
            more: [None; MAX_INPUTS - 1],
            frame: 1.0,
            fps: 24.0,
            scale: 1.0,
        };
        let mut out = vec![0u8; 16];
        let u = p.uniform_values(&|_| None);
        p.run(&inputs, &u, &mut out);
        [out[0], out[1], out[2], out[3]]
    }

    #[test]
    fn the_template_passes_its_input_through() {
        assert_eq!(run_one(TEMPLATE, [200, 100, 50, 255]), [200, 100, 50, 255]);
    }

    #[test]
    fn invert_with_swizzles_loops_and_a_helper() {
        let src = "
            uniform float strength = 1.0; // 0..1
            vec3 flip(vec3 c) { return 1.0 - c; }
            vec4 pixel(vec2 uv) {
                vec4 c = sample(uv);
                float n = 0.0;
                for (int i = 0; i < 3; i++) { n += 1.0; }
                c.rgb = mix(c.rgb, flip(c.rgb), strength * n / 3.0);
                return c;
            }";
        assert_eq!(run_one(src, [255, 0, 255, 255]), [0, 255, 0, 255]);
        assert_eq!(compile(src).unwrap().uniforms[0].range, Some((0.0, 1.0)));
    }

    #[test]
    fn comments_shape_the_panel() {
        let src = "// @name Spotlight
// @about A circle of light.
// @group Light and Detail
// @inputs Image, Matte
uniform vec2 centre = vec2(0.5, 0.5); // @point @label Centre
// @section Shape
uniform float edge = 0.2; // 0..1 @label Soft edge @help How gradual the rim is.
uniform float shape = 0.0; // @choice Round, Square, Diamond
uniform int rays = 6; // 1..24 @step 1
uniform float turn = 0.0; // @angle
vec4 pixel(vec2 uv) { return sample(uv); }";
        let p = compile(src).unwrap();
        assert_eq!(p.meta.name.as_deref(), Some("Spotlight"));
        assert_eq!(p.meta.about.as_deref(), Some("A circle of light."));
        assert_eq!(p.meta.group.as_deref(), Some("Light and Detail"));
        assert_eq!(p.meta.inputs, ["Image", "Matte"]);
        let u = &p.uniforms;
        assert_eq!(
            (u[0].control.clone(), u[0].section.clone()),
            (Control::Point, None)
        );
        assert_eq!(u[1].label.as_deref(), Some("Soft edge"));
        assert_eq!(u[1].help.as_deref(), Some("How gradual the rim is."));
        assert_eq!(u[1].range, Some((0.0, 1.0)));
        assert_eq!(u[1].section.as_deref(), Some("Shape"));
        assert_eq!(
            u[2].control,
            Control::Choice(vec!["Round".into(), "Square".into(), "Diamond".into()])
        );
        assert!(u[3].whole && u[3].step == Some(1.0) && u[3].range == Some((1.0, 24.0)));
        assert_eq!(u[4].control, Control::Angle);
        let bad = compile(
            "uniform vec3 c = vec3(1.0); // @point\nvec4 pixel(vec2 uv) { return sample(uv); }",
        );
        assert!(bad
            .err()
            .is_some_and(|e| e.message.starts_with("@point doesn't fit a vec3")));
    }

    #[test]
    fn mistakes_name_the_line() {
        let e = compile("vec4 pixel(vec2 uv) {\n  vec4 c = sample(uv);\n  return c.rgb;\n}")
            .err()
            .unwrap();
        assert_eq!(e.line, 3);
        let e = compile("vec4 pixel(vec2 uv) { return nothing; }")
            .err()
            .unwrap();
        assert!(e.message.contains("nothing"), "{}", e.message);
        assert!(compile("float f(float x) { return x; }").is_err());
    }

    #[test]
    fn an_endless_loop_stops() {
        let src = "vec4 pixel(vec2 uv) {
            float x = 0.0;
            for (int i = 0; i >= 0; i++) { x += 1.0; }
            return vec4(1.0, 1.0, 1.0, 1.0);
        }";
        assert_eq!(run_one(src, [0, 0, 0, 255]), [255, 255, 255, 255]);
    }

    #[test]
    fn ternary_and_comparisons() {
        let src = "vec4 pixel(vec2 uv) {
            vec4 c = sample(uv);
            return luma(c) > 0.5 ? vec4(1.0) : vec4(0.0, 0.0, 0.0, 1.0);
        }";
        assert_eq!(run_one(src, [250, 250, 250, 255]), [255, 255, 255, 255]);
        assert_eq!(run_one(src, [10, 10, 10, 255]), [0, 0, 0, 255]);
    }

    /// cargo test -p symphony-code --release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn speed_full_hd() {
        let src = "uniform float amount = 0.5;
            vec4 pixel(vec2 uv) {
                vec4 c = sample(uv);
                vec3 g = vec3(luma(c));
                float v = smoothstep(0.8, 0.2, distance(uv, vec2(0.5)));
                c.rgb = mix(c.rgb, g, amount) * v;
                return c;
            }";
        let p = compile(src).unwrap();
        let data = vec![128u8; 1920 * 1080 * 4];
        let mut out = vec![0u8; data.len()];
        let inputs = Inputs {
            image: Image {
                data: &data,
                width: 1920,
                height: 1080,
            },
            more: [None; MAX_INPUTS - 1],
            frame: 1.0,
            fps: 24.0,
            scale: 1.0,
        };
        let u = p.uniform_values(&|_| None);
        let t = std::time::Instant::now();
        p.run(&inputs, &u, &mut out);
        eprintln!("1920x1080: {:?}", t.elapsed());
    }

    #[test]
    fn every_example_compiles_and_runs() {
        for (name, src) in EXAMPLES {
            let p = compile(src).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!p.uniforms.is_empty(), "{name} has a setting");
            run_one(src, [120, 60, 30, 255]);
        }
    }
}
