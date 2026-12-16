//! Node graph. Data flows top to bottom like Harmony's Node view:
//! Peg -> Drawing -> Composite -> Display / Write.
//!
//! Node IDs are slots that are never reused, so removing a node leaves a
//! gap instead of renumbering the others (E2.2).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::anim::{Key, Value};
use crate::id::Id;
use crate::math::Affine;
use crate::rig::{Bone, BoneField, BonePose};
use crate::xsheet::Xsheet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId(pub usize);

/// Transform parameters on a peg. Order: scale and rotate around the
/// pivot, then translate by position.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "PegFile")]
pub struct PegParams {
    pub x: Value,
    pub y: Value,
    /// Positive depth places artwork farther from the camera.
    #[serde(default)]
    pub z: Value,
    pub rotation: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<Box<[Value; 2]>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tilt_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub face_camera: bool,
    pub scale_x: Option<Value>,
    pub scale_y: Option<Value>,
    pub pivot: (f32, f32),
    /// What it takes from a Smart Chart on its Motion port, if one is
    /// connected there.
    #[serde(default, skip_serializing_if = "Follow::is_default")]
    pub follow: Follow,
    /// Movement it makes by itself (Shake, Orbit, Bounce…), on top of its
    /// keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<crate::motion::Motion>,
}

/// A peg as files store it. Scenes from before motions kept a peg's shake
/// in a field of its own; it loads as the first motion.
#[derive(Deserialize)]
struct PegFile {
    x: Value,
    y: Value,
    #[serde(default)]
    z: Value,
    rotation: Value,
    #[serde(default)]
    tilt: Option<Box<[Value; 2]>>,
    #[serde(default)]
    tilt_enabled: bool,
    #[serde(default)]
    face_camera: bool,
    scale_x: Option<Value>,
    scale_y: Option<Value>,
    pivot: (f32, f32),
    #[serde(default)]
    follow: Follow,
    #[serde(default)]
    shake: Option<Box<crate::shake::Shake>>,
    #[serde(default)]
    motions: Vec<crate::motion::Motion>,
}

impl From<PegFile> for PegParams {
    fn from(f: PegFile) -> Self {
        let mut motions = f.motions;
        if let Some(shake) = f.shake {
            motions.insert(
                0,
                crate::motion::Motion::new(crate::motion::MotionKind::Shake(shake)),
            );
        }
        PegParams {
            x: f.x,
            y: f.y,
            z: f.z,
            rotation: f.rotation,
            tilt: f.tilt,
            tilt_enabled: f.tilt_enabled,
            face_camera: f.face_camera,
            scale_x: f.scale_x,
            scale_y: f.scale_y,
            pivot: f.pivot,
            follow: f.follow,
            motions,
        }
    }
}

/// Which parts of a chart's motion a following peg takes. Position always.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Follow {
    #[serde(default = "crate::chart::yes")]
    pub rotation: bool,
    #[serde(default = "crate::chart::yes")]
    pub scale: bool,
    /// The chart's 3D tilt.
    #[serde(default = "crate::chart::yes")]
    pub tilt: bool,
}

impl Default for Follow {
    fn default() -> Self {
        Follow {
            rotation: true,
            scale: true,
            tilt: true,
        }
    }
}

impl Follow {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The input port where a peg takes a Smart Chart's motion (port 0 is its
/// parent).
pub const MOTION_PORT: usize = 1;

impl PegParams {
    pub fn transform_at(&self, frame: u32) -> Affine {
        self.stage_transform(frame).transform
    }

    fn flat_transform_at(&self, frame: u32) -> Affine {
        let sx = self.scale_x.as_ref().map_or(1.0, |v| v.at(frame));
        let sy = self.scale_y.as_ref().map_or(1.0, |v| v.at(frame));
        let (px, py) = self.pivot;
        Affine::translate(self.x.at(frame), self.y.at(frame))
            .compose(Affine::translate(px, py))
            .compose(Affine::rotate_deg(self.rotation.at(frame)))
            .compose(Affine::scale(sx, sy))
            .compose(Affine::translate(-px, -py))
    }

    fn stage_transform(&self, frame: u32) -> StagePose {
        let base = self.flat_transform_at(frame);
        let z = self.z.at(frame);
        let Some(angles) = self.tilt.as_ref().filter(|_| self.tilt_enabled) else {
            return StagePose::from_rows([
                [base.a, base.c, 0.0, base.tx],
                [base.b, base.d, 0.0, base.ty],
                [0.0, 0.0, 1.0, z],
            ]);
        };
        let angle = |v: &Value| {
            let value = v.at(frame);
            if value.is_finite() {
                value.to_radians()
            } else {
                0.0
            }
        };
        let (sx, cx) = angle(&angles[0]).sin_cos();
        let (sy, cy) = angle(&angles[1]).sin_cos();
        let (px, py) = base.apply(self.pivot.0, self.pivot.1);
        let rotate = |x: f32, y: f32| [cy * x + sy * sx * y, cx * y, -sy * x + cy * sx * y];
        let a = rotate(base.a, base.b);
        let b = rotate(base.c, base.d);
        let t = rotate(base.tx - px, base.ty - py);
        StagePose::from_rows([
            [a[0], b[0], sy * cx, t[0] + px],
            [a[1], b[1], -sx, t[1] + py],
            [a[2], b[2], cy * cx, t[2] + z],
        ])
    }

    /// Does any parameter have a key on `frame`?
    pub fn has_key(&self, frame: u32) -> bool {
        [
            Some(&self.x),
            Some(&self.y),
            Some(&self.z),
            Some(&self.rotation),
            self.scale_x.as_ref(),
            self.scale_y.as_ref(),
        ]
        .into_iter()
        .flatten()
        .chain(self.tilt.iter().flat_map(|angles| angles.iter()))
        .any(|v| v.has_key(frame))
            || self.motions.iter().any(|m| m.has_key(frame))
    }

    /// Does it move by itself (any motion on)?
    pub fn moves_by_itself(&self) -> bool {
        self.motions.iter().any(|m| m.on)
    }

    /// Does it shake (the library's Shake)?
    pub fn shakes(&self) -> bool {
        self.motions
            .iter()
            .any(|m| matches!(m.kind, crate::motion::MotionKind::Shake(_)))
    }

    /// The peg's motions on `frame`, given where its keys and
    /// chart put it (`placed`): what goes before `placed` (moves and turns
    /// in its parent's space), what goes after (a scale in its own space),
    /// and the depth change. None when it doesn't move by itself.
    /// `linked` is what its Spring, Follow and Look at add
    /// ([`Graph::linked_motion`]).
    fn motion_at(
        &self,
        frame: u32,
        placed: Affine,
        linked: crate::motion::Offset,
    ) -> Option<(Affine, Affine, f32)> {
        if !self.moves_by_itself() {
            return None;
        }
        let mut total = crate::motion::total(&self.motions, frame);
        total.add(linked);
        Some(total.around(placed, self.pivot))
    }
}

/// Input ports a code node can have (symphony_code::MAX_INPUTS).
pub const CODE_PORTS: usize = 4;

/// A code node: its source, and the values set for its uniforms by name
/// (any not set use the default the code gives). A setting with keys is
/// animated: each of its parts is a function of its own, like a peg's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CodeNode {
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, [f32; 4]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, [Value; 4]>,
}

impl CodeNode {
    /// A setting's value on `frame`: from its keys, else as set; `None`
    /// when it still has the code's default.
    pub fn value_at(&self, name: &str, frame: u32) -> Option<[f32; 4]> {
        match self.keys.get(name) {
            Some(parts) => Some(std::array::from_fn(|i| parts[i].at(frame))),
            None => self.values.get(name).copied(),
        }
    }

    pub fn has_key(&self, frame: u32) -> bool {
        self.keys
            .values()
            .any(|parts| parts.iter().any(|p| p.has_key(frame)))
    }

    /// Every frame with a key on some setting, in order.
    pub fn key_frames(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .keys
            .values()
            .flat_map(|parts| parts.iter().flat_map(|p| p.keys().iter().map(|k| k.frame)))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Set a setting on `frame`. An animated setting (or any, while
    /// `animate` is on) takes a key; otherwise the value just changes.
    pub fn set(&mut self, name: &str, value: [f32; 4], frame: u32, animate: bool) {
        if let Some(parts) = self.keys.get_mut(name) {
            for (part, v) in parts.iter_mut().zip(value) {
                part.set_key(frame, v);
            }
        } else if animate {
            let mut parts = value.map(Value::Constant);
            for (part, v) in parts.iter_mut().zip(value) {
                part.set_key(frame, v);
            }
            self.keys.insert(name.to_owned(), parts);
            self.values.remove(name);
        } else {
            self.values.insert(name.to_owned(), value);
        }
    }

    /// Key every setting on `frame` at its current value. `current` gives
    /// each setting the code declares, with its value when unset.
    pub fn key_all(&mut self, frame: u32, current: &[(String, [f32; 4])]) {
        for (name, default) in current {
            let v = self.value_at(name, frame).unwrap_or(*default);
            self.set(name, v, frame, true);
        }
    }

    /// Remove every setting's key on `frame`. A setting left without keys
    /// keeps the value it had there.
    pub fn remove_keys(&mut self, frame: u32) {
        let names: Vec<String> = self.keys.keys().cloned().collect();
        for name in names {
            let Some(parts) = self.keys.get_mut(&name) else {
                continue;
            };
            for part in parts.iter_mut() {
                part.remove_key(frame);
            }
            if parts.iter().all(|p| p.keys().is_empty()) {
                let v = std::array::from_fn(|i| parts[i].at(frame));
                self.keys.remove(&name);
                self.values.insert(name, v);
            }
        }
    }

    /// This node as it is on `frame`: every animated setting at its value
    /// there, so running it needs no keys.
    pub fn at_frame(&self, frame: u32) -> CodeNode {
        let mut values = self.values.clone();
        for name in self.keys.keys() {
            if let Some(v) = self.value_at(name, frame) {
                values.insert(name.clone(), v);
            }
        }
        CodeNode {
            source: self.source.clone(),
            values,
            keys: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodeKind {
    /// Shows whatever drawing its xsheet column exposes on the current frame.
    Drawing {
        column: Id,
    },
    Peg(PegParams),
    Skeleton(PegParams),
    Bone(Bone),
    /// Bends the artwork under it with a grid of points (Harmony's Mesh
    /// Warp). A position node, like a peg.
    /// Boxed: it's much bigger than the other kinds.
    MeshWarp(Box<crate::warp::MeshWarp>),
    /// Stacks its inputs. Port 0 (leftmost) is in front.
    Composite,
    Effect(Effect),
    /// The artist's own effect, written in code (symphony-code). Port 0 is
    /// the picture it reads, port 1 an optional second one.
    Code(Box<CodeNode>),
    Gradient(Gradient),
    /// A Smart Chart: motion described on its own (chart.rs). It draws
    /// nothing and changes no artwork; nodes that follow it read it.
    /// Boxed: its points make it big.
    Chart(Box<crate::chart::Chart>),
    /// What the Camera view shows.
    Display,
    /// Render output.
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Surface {
    Image(u64),
    Paper,
    Linen,
    Dots,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    Texture {
        pattern: Surface,
        mode: BlendMode,
        amount: f32,
        size: f32,
    },
    Mask {
        inverted: bool,
    },
    Blur {
        radius: f32,
        #[serde(default)]
        mode: BlurMode,
    },
    Grain {
        amount: f32,
        seed: u32,
    },
    Opacity {
        amount: f32,
    },
    /// Blends its input onto everything behind it with `mode`, at
    /// `amount` opacity (the Blend Modes node).
    Blend {
        mode: BlendMode,
        amount: f32,
    },
    /// A colour or image filter (filter.rs). Port 1 takes an optional
    /// matte: only what it covers changes (what it doesn't, inverted).
    Filter {
        filter: crate::filter::Filter,
        #[serde(default)]
        invert_matte: bool,
    },
    /// Re-times its input: holds each pose for `step` frames (on twos,
    /// threes, …: After Effects' Posterize Time) and shifts it by
    /// `offset` frames.
    Time {
        step: u32,
        offset: i32,
    },
}

impl Effect {
    /// Takes a matte on port 1 (Mask needs one; filters and blurs can use
    /// one).
    pub fn has_matte_port(&self) -> bool {
        matches!(
            self,
            Effect::Mask { .. } | Effect::Filter { .. } | Effect::Blur { .. }
        )
    }
}

impl Graph {
    /// Any node here uses an assisted tool (docs/AI-POLICY.md), at its
    /// own settings or at a key.
    pub fn uses_assisted(&self) -> bool {
        let assisted =
            |e: &Effect| matches!(e, Effect::Filter { filter, .. } if filter.is_assisted());
        self.nodes().any(|(id, n)| {
            matches!(&n.kind, NodeKind::Effect(e) if assisted(e))
                || self.keys(id).is_some_and(|keys| {
                    keys.values()
                        .any(|k| k.effect.as_ref().is_some_and(assisted))
                })
        })
    }
}

/// The frame a Time effect shows on `frame`.
pub fn retime(frame: u32, step: u32, offset: i32) -> u32 {
    let shifted = (i64::from(frame) + i64::from(offset)).max(0) as u32;
    let step = step.max(1);
    shifted / step * step
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum BlurMode {
    #[default]
    Box,
    Gaussian,
    /// A blur along one direction (Harmony's Blur-Directional). Saved as
    /// "Motion", its name before the real Motion blur came.
    Motion {
        angle: f32,
    },
    RadialSpin,
    RadialZoom,
    /// Real motion blur (Harmony's Motion-Blur): the input drawn where it
    /// was over the last `duration` frames, `samples` times a frame, the
    /// older ones fainter by `falloff` (0: all alike, 1: a cubic fade).
    Trail {
        duration: f32,
        samples: u8,
        falloff: f32,
    },
    /// A lens blur whose bright spots take the lens's shape (Harmony's
    /// Bokeh-Blur).
    Bokeh(Bokeh),
    /// More blur where the matte on the second port is solid, less where
    /// it's clear (Harmony's Blur-Variable). The node's radius is the
    /// white radius.
    Variable {
        black_radius: f32,
        keep_inside: bool,
    },
}

/// Bokeh-Blur's lens.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bokeh {
    pub shape: BokehShape,
    /// Blades and Star: 3 to 12.
    pub sides: u8,
    /// Star: 0 (no points) to 1 (points to the middle).
    pub indentation: f32,
    /// Blades and Star: 0 (sharp corners) to 1 (a disk).
    pub roundness: f32,
    pub angle: f32,
    /// A brighter rim on each spot, 0 to 1.
    pub sharpness: f32,
    /// Brighten parts above `luminance` (0 to 1) by `multiplier` first,
    /// so highlights bloom into clear lens shapes.
    pub threshold: bool,
    pub luminance: f32,
    pub multiplier: f32,
    /// Treat what's past the frame's edge as its edge pixels, so edges
    /// don't darken.
    pub repeat_edges: bool,
}

impl Default for Bokeh {
    fn default() -> Self {
        Bokeh {
            shape: BokehShape::Disk,
            sides: 6,
            indentation: 0.5,
            roundness: 0.0,
            angle: 0.0,
            sharpness: 0.0,
            threshold: true,
            luminance: 0.8,
            multiplier: 3.0,
            repeat_edges: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BokehShape {
    Blades,
    #[default]
    Disk,
    Star,
}

impl BokehShape {
    pub const ALL: [Self; 3] = [Self::Blades, Self::Disk, Self::Star];

    pub fn title(self) -> &'static str {
        match self {
            Self::Blades => "Blades",
            Self::Disk => "Disk",
            Self::Star => "Star",
        }
    }
}

impl BlurMode {
    pub const ALL: [Self; 8] = [
        Self::Box,
        Self::Gaussian,
        Self::Motion { angle: 0.0 },
        Self::RadialSpin,
        Self::RadialZoom,
        Self::Trail {
            duration: 3.0,
            samples: 4,
            falloff: 0.5,
        },
        Self::Bokeh(Bokeh {
            shape: BokehShape::Disk,
            sides: 6,
            indentation: 0.5,
            roundness: 0.0,
            angle: 0.0,
            sharpness: 0.0,
            threshold: true,
            luminance: 0.8,
            multiplier: 3.0,
            repeat_edges: true,
        }),
        Self::Variable {
            black_radius: 0.0,
            keep_inside: false,
        },
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Gaussian => "Gaussian",
            Self::Motion { .. } => "Directional",
            Self::RadialSpin => "Radial Spin",
            Self::RadialZoom => "Radial Zoom",
            Self::Trail { .. } => "Motion",
            Self::Bokeh(_) => "Bokeh",
            Self::Variable { .. } => "Variable",
        }
    }

    /// The same mode, whatever its settings.
    pub fn same_mode(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

/// How an image combines with what's behind it. Formulas follow the W3C
/// Compositing and Blending spec, plus Add, Subtract, Divide and Linear
/// Burn as painting apps define them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    LinearBurn,
    Add,
    Subtract,
    Divide,
    Difference,
    Exclusion,
    HardLight,
    SoftLight,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [BlendMode; 20] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::LinearBurn,
        BlendMode::Add,
        BlendMode::Subtract,
        BlendMode::Divide,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];

    pub fn title(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Multiply => "Multiply",
            BlendMode::Screen => "Screen",
            BlendMode::Overlay => "Overlay",
            BlendMode::Darken => "Darken",
            BlendMode::Lighten => "Lighten",
            BlendMode::ColorDodge => "Color Dodge",
            BlendMode::ColorBurn => "Color Burn",
            BlendMode::LinearBurn => "Linear Burn",
            BlendMode::Add => "Add",
            BlendMode::Subtract => "Subtract",
            BlendMode::Divide => "Divide",
            BlendMode::Difference => "Difference",
            BlendMode::Exclusion => "Exclusion",
            BlendMode::HardLight => "Hard Light",
            BlendMode::SoftLight => "Soft Light",
            BlendMode::Hue => "Hue",
            BlendMode::Saturation => "Saturation",
            BlendMode::Color => "Color",
            BlendMode::Luminosity => "Luminosity",
        }
    }

    /// Plain words people use for what this mode does, for search.
    pub fn words(self) -> &'static str {
        match self {
            BlendMode::Normal => "over regular default",
            BlendMode::Multiply => "shadow shade darker tint ink",
            BlendMode::Screen => "light glow brighter lighter",
            BlendMode::Overlay => "contrast texture light shadow",
            BlendMode::Darken => "darker min minimum",
            BlendMode::Lighten => "lighter max maximum",
            BlendMode::ColorDodge => "glow highlight bright light",
            BlendMode::ColorBurn => "dark deep shadow contrast",
            BlendMode::LinearBurn => "dark shadow burn",
            BlendMode::Add => "plus linear dodge glow light additive",
            BlendMode::Subtract => "minus remove take away",
            BlendMode::Divide => "divide brighten remove colour cast",
            BlendMode::Difference => "invert compare difference",
            BlendMode::Exclusion => "invert soft difference",
            BlendMode::HardLight => "contrast strong light",
            BlendMode::SoftLight => "gentle soft contrast light",
            BlendMode::Hue => "colour color hue tint recolour",
            BlendMode::Saturation => "colour color saturation vivid grey",
            BlendMode::Color => "colour color tint recolour colorize",
            BlendMode::Luminosity => "brightness light value luminance",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gradient {
    pub start: [u8; 4],
    pub end: [u8; 4],
    pub angle: f32,
}

impl Default for Gradient {
    fn default() -> Self {
        Self {
            start: [35, 48, 77, 255],
            end: [173, 196, 211, 255],
            angle: 90.0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum RenderCommand {
    Drawing(RenderItem),
    Gradient(Gradient),
    BeginEffect,
    EndEffect(Effect),
    EndMask {
        inverted: bool,
    },
    /// Closes a filter: the image was pushed after a `BeginEffect`, and,
    /// when `matte` is set, a matte after a second one (inverted if true).
    EndFilter {
        filter: crate::filter::Filter,
        matte: Option<bool>,
    },
    /// Closes a blur: the image after a `BeginEffect`, and with `matte`, a
    /// matte after a second one (Variable's radius map, or a limit).
    EndBlur {
        radius: f32,
        mode: BlurMode,
        matte: bool,
    },
    /// Closes a code node: its input after a `BeginEffect`, then each
    /// connected port of 1 to 3 (`more`) after one of its own, in order.
    EndCode {
        code: Box<CodeNode>,
        frame: u32,
        more: [bool; 3],
    },
    /// Closes a motion trail: the last `samples` layers are the input at
    /// earlier times, newest first; they blend, fading by `falloff`.
    EndTrail {
        samples: u16,
        falloff: f32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    pub kind: NodeKind,
    pub enabled: bool,
}

/// Animated properties shared by every node, with image parameters where applicable.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeKey {
    pub enabled: bool,
    pub effect: Option<Effect>,
    pub gradient: Option<Gradient>,
}

impl NodeKey {
    pub fn from_node(node: &Node) -> Self {
        Self {
            enabled: node.enabled,
            effect: match node.kind {
                NodeKind::Effect(value) => Some(value),
                _ => None,
            },
            gradient: match node.kind {
                NodeKind::Gradient(value) => Some(value),
                _ => None,
            },
        }
    }

    fn between(self, next: Self, t: f32) -> Self {
        let lerp = |from: f32, to: f32| from + (to - from) * t;
        let effect = match (self.effect, next.effect) {
            (
                Some(Effect::Blur { radius: a, mode }),
                Some(Effect::Blur {
                    radius: b,
                    mode: next,
                }),
            ) => {
                let mode = match (mode, next) {
                    (BlurMode::Motion { angle: a }, BlurMode::Motion { angle: b }) => {
                        let delta = (b - a + 180.0).rem_euclid(360.0) - 180.0;
                        BlurMode::Motion {
                            angle: (a + delta * t).rem_euclid(360.0),
                        }
                    }
                    (
                        BlurMode::Trail {
                            duration: a,
                            samples,
                            falloff: f,
                        },
                        BlurMode::Trail {
                            duration: b,
                            falloff: g,
                            ..
                        },
                    ) => BlurMode::Trail {
                        duration: lerp(a, b),
                        samples,
                        falloff: lerp(f, g),
                    },
                    (
                        BlurMode::Variable {
                            black_radius: a,
                            keep_inside,
                        },
                        BlurMode::Variable {
                            black_radius: b, ..
                        },
                    ) => BlurMode::Variable {
                        black_radius: lerp(a, b),
                        keep_inside,
                    },
                    (BlurMode::Bokeh(a), BlurMode::Bokeh(b)) => BlurMode::Bokeh(Bokeh {
                        indentation: lerp(a.indentation, b.indentation),
                        roundness: lerp(a.roundness, b.roundness),
                        angle: lerp(a.angle, b.angle),
                        sharpness: lerp(a.sharpness, b.sharpness),
                        luminance: lerp(a.luminance, b.luminance),
                        multiplier: lerp(a.multiplier, b.multiplier),
                        ..a
                    }),
                    _ if mode == next => mode,
                    _ => return self,
                };
                Some(Effect::Blur {
                    radius: lerp(a, b),
                    mode,
                })
            }
            (
                Some(Effect::Texture {
                    pattern,
                    mode,
                    amount: a,
                    size: x,
                }),
                Some(Effect::Texture {
                    amount: b, size: y, ..
                }),
            ) => Some(Effect::Texture {
                pattern,
                mode,
                amount: lerp(a, b),
                size: lerp(x, y),
            }),
            (Some(Effect::Grain { amount: a, seed }), Some(Effect::Grain { amount: b, .. })) => {
                Some(Effect::Grain {
                    amount: lerp(a, b),
                    seed,
                })
            }
            (Some(Effect::Opacity { amount: a }), Some(Effect::Opacity { amount: b })) => {
                Some(Effect::Opacity { amount: lerp(a, b) })
            }
            (
                Some(Effect::Filter {
                    filter,
                    invert_matte,
                }),
                Some(Effect::Filter { filter: next, .. }),
            ) => Some(Effect::Filter {
                filter: filter.between(next, t),
                invert_matte,
            }),
            // The mode holds until the next key; its opacity eases.
            (Some(Effect::Blend { mode, amount: a }), Some(Effect::Blend { amount: b, .. })) => {
                Some(Effect::Blend {
                    mode,
                    amount: lerp(a, b),
                })
            }
            _ => self.effect,
        };
        let gradient = self
            .gradient
            .zip(next.gradient)
            .map(|(a, b)| {
                let colour = |from: [u8; 4], to: [u8; 4]| {
                    std::array::from_fn(|i| lerp(from[i] as f32, to[i] as f32).round() as u8)
                };
                Gradient {
                    start: colour(a.start, b.start),
                    end: colour(a.end, b.end),
                    angle: lerp(a.angle, b.angle),
                }
            })
            .or(self.gradient);
        Self {
            enabled: self.enabled,
            effect,
            gradient,
        }
    }
}

/// Output of `from` feeds input port `port` of `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub from: NodeId,
    pub to: NodeId,
    pub port: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Graph {
    nodes: Vec<Option<Node>>,
    links: Vec<Link>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    keys: BTreeMap<NodeId, BTreeMap<u32, NodeKey>>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    matte_drawings: std::collections::BTreeSet<NodeId>,
}

/// Spatial pose of a drawing plane and its affine projection onto XY.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StagePose {
    pub transform: Affine,
    pub depth: f32,
    rows: [[f32; 4]; 3],
    front: Option<Affine>,
    camera_facing: bool,
}

impl StagePose {
    fn from_rows(rows: [[f32; 4]; 3]) -> Self {
        let [[a, c, _, tx], [b, d, _, ty], [_, _, _, depth]] = rows;
        Self {
            transform: Affine { a, b, c, d, tx, ty },
            depth,
            rows,
            front: None,
            camera_facing: false,
        }
    }

    /// A 3D turn about X then Y (degrees), as a peg's tilt turns.
    fn tilt(angles: [f32; 2]) -> Self {
        let (sx, cx) = angles[0].to_radians().sin_cos();
        let (sy, cy) = angles[1].to_radians().sin_cos();
        Self::from_rows([
            [cy, sy * sx, sy * cx, 0.0],
            [0.0, cx, -sx, 0.0],
            [-sy, cy * sx, cy * cx, 0.0],
        ])
    }

    fn flat(t: Affine) -> Self {
        Self::from_rows([
            [t.a, t.c, 0.0, t.tx],
            [t.b, t.d, 0.0, t.ty],
            [0.0, 0.0, 1.0, 0.0],
        ])
    }

    fn compose(self, rhs: Self) -> Self {
        Self::from_rows(self.rows.map(|row| {
            std::array::from_fn(|column| {
                let projected = row[0] * rhs.rows[0][column]
                    + row[1] * rhs.rows[1][column]
                    + row[2] * rhs.rows[2][column];
                if column == 3 {
                    projected + row[3]
                } else {
                    projected
                }
            })
        }))
    }

    pub fn artwork_plane(self) -> Option<Affine> {
        if !self.camera_facing {
            return None;
        }
        let [[a, c, _, tx], [b, d, _, ty], _] = self.rows;
        Some(Affine { a, b, c, d, tx, ty })
    }

    pub fn point_at(self, x: f32, y: f32) -> [f32; 3] {
        self.rows.map(|row| row[0] * x + row[1] * y + row[3])
    }
}

impl Default for StagePose {
    fn default() -> Self {
        Self::from_rows([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ])
    }
}

/// One drawing to draw, with its accumulated transform.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderItem {
    pub node: NodeId,
    pub column: Id,
    pub drawing: Id,
    /// The pegs' transform (Mesh Warps count as no change here: tools
    /// work on the drawing as drawn).
    pub transform: Affine,
    /// Physical plane for centre paths and fills when stroke width faces Camera.
    pub image_transform: Option<Affine>,
    pub depth: f32,
    pub matte_pass: bool,
    /// Mesh Warps above the drawing that bend it, if any.
    pub warp: Option<std::sync::Arc<crate::warp::Warp>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EvalError {
    /// The graph loops back on itself (or is absurdly deep).
    Cycle(NodeId),
    UnknownNode(NodeId),
}

const MAX_DEPTH: usize = 512;

impl Graph {
    pub fn add(&mut self, name: impl Into<String>, kind: NodeKind) -> NodeId {
        self.nodes.push(Some(Node {
            name: name.into(),
            kind,
            enabled: true,
        }));
        NodeId(self.nodes.len() - 1)
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0).and_then(Option::as_ref)
    }

    pub fn keys(&self, id: NodeId) -> Option<&BTreeMap<u32, NodeKey>> {
        self.keys.get(&id)
    }

    pub fn has_key(&self, id: NodeId, frame: u32) -> bool {
        self.keys(id).is_some_and(|keys| keys.contains_key(&frame))
            || self.node(id).is_some_and(|node| match &node.kind {
                NodeKind::Peg(peg) | NodeKind::Skeleton(peg) => peg.has_key(frame),
                NodeKind::Bone(bone) => bone.has_key(frame),
                NodeKind::MeshWarp(warp) => warp.has_key(frame),
                NodeKind::Code(code) => code.has_key(frame),
                _ => false,
            })
    }

    pub(crate) fn set_keys(&mut self, id: NodeId, keys: BTreeMap<u32, NodeKey>) {
        if keys.is_empty() {
            self.keys.remove(&id);
        } else {
            self.keys.insert(id, keys);
        }
    }

    fn sample_key(&self, id: NodeId, frame: u32) -> Option<NodeKey> {
        let keys = self.keys(id)?;
        let Some((&start, &value)) = keys.range(..=frame).next_back() else {
            return keys.first_key_value().map(|(_, key)| *key);
        };
        if start == frame {
            return Some(value);
        }
        Some(match keys.range(frame..).next() {
            Some((&end, &next)) => {
                value.between(next, (frame - start) as f32 / (end - start) as f32)
            }
            None => value,
        })
    }

    pub fn node_at_frame(&self, id: NodeId, frame: u32) -> Option<Node> {
        let mut node = self.node(id)?.clone();
        if let Some(key) = self.sample_key(id, frame) {
            node.enabled = key.enabled;
            match &mut node.kind {
                NodeKind::Effect(effect) => *effect = key.effect.unwrap_or(*effect),
                NodeKind::Gradient(gradient) => *gradient = key.gradient.unwrap_or(*gradient),
                _ => {}
            }
        }
        Some(node)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(id.0).and_then(Option::as_mut)
    }

    /// Remove a node and its links. Returns them so the removal can be undone.
    pub fn remove(&mut self, id: NodeId) -> Option<(Node, Vec<Link>)> {
        let node = self.nodes.get_mut(id.0)?.take()?;
        let (gone, keep): (Vec<Link>, Vec<Link>) =
            self.links.iter().partition(|l| l.from == id || l.to == id);
        self.links = keep;
        Some((node, gone))
    }

    /// Put a removed node back in its original slot.
    pub fn restore(&mut self, id: NodeId, node: Node, links: &[Link]) {
        if self.nodes.len() <= id.0 {
            self.nodes.resize(id.0 + 1, None);
        }
        self.nodes[id.0] = Some(node);
        for l in links {
            self.connect(l.from, l.to, l.port);
        }
    }

    pub fn next_id(&self) -> NodeId {
        NodeId(self.nodes.len())
    }

    pub fn replace_links(&mut self, links: Vec<Link>) {
        self.links = links;
    }

    pub fn is_drawing_matte(&self, id: NodeId) -> bool {
        self.matte_drawings.contains(&id)
    }

    pub(crate) fn set_drawing_matte(&mut self, id: NodeId, matte: bool) {
        if matte {
            self.matte_drawings.insert(id);
        } else {
            self.matte_drawings.remove(&id);
        }
    }

    pub fn can_connect_to(&self, from: NodeId, to: NodeId, port: usize) -> bool {
        let Some(target) = self.node(to) else {
            return false;
        };
        // Port 1: a matte, or a code node's second picture.
        let mask = matches!(&target.kind, NodeKind::Effect(e) if e.has_matte_port())
            || matches!(target.kind, NodeKind::Code(_));
        if self.is_drawing_matte(from) && !(mask && port == 1) {
            return false;
        }
        // A peg's Motion port takes a chart, and a chart goes nowhere else.
        let peg = matches!(target.kind, NodeKind::Peg(_));
        let chart = matches!(self.node(from).map(|n| &n.kind), Some(NodeKind::Chart(_)));
        if chart != (peg && port == MOTION_PORT) {
            return false;
        }
        let last = if peg {
            MOTION_PORT
        } else if matches!(target.kind, NodeKind::Code(_)) {
            // Up to four pictures; the node shows the ports its code names.
            CODE_PORTS - 1
        } else {
            usize::from(mask)
        };
        if !matches!(target.kind, NodeKind::Composite) && port > last {
            return false;
        }
        self.can_connect(from, to)
    }

    /// Image and transform ports carry different data. Reject incompatible
    /// endpoints and cycles before committing an interactive connection.
    pub fn can_connect(&self, from: NodeId, to: NodeId) -> bool {
        let (Some(source), Some(target)) = (self.node(from), self.node(to)) else {
            return false;
        };
        let valid = match source.kind {
            NodeKind::Peg(_) | NodeKind::MeshWarp(_) => matches!(
                target.kind,
                NodeKind::Peg(_)
                    | NodeKind::MeshWarp(_)
                    | NodeKind::Skeleton(_)
                    | NodeKind::Drawing { .. }
            ),
            NodeKind::Skeleton(_) => matches!(target.kind, NodeKind::Bone(_)),
            NodeKind::Bone(_) => matches!(
                target.kind,
                NodeKind::Bone(_)
                    | NodeKind::Peg(_)
                    | NodeKind::MeshWarp(_)
                    | NodeKind::Drawing { .. }
            ),
            NodeKind::Composite
            | NodeKind::Drawing { .. }
            | NodeKind::Effect(_)
            | NodeKind::Code(_)
            | NodeKind::Gradient(_) => matches!(
                target.kind,
                NodeKind::Composite
                    | NodeKind::Effect(_)
                    | NodeKind::Code(_)
                    | NodeKind::Display
                    | NodeKind::Write
            ),
            // Only on a peg's Motion port (checked by `can_connect_to`).
            NodeKind::Chart(_) => matches!(target.kind, NodeKind::Peg(_)),
            NodeKind::Display | NodeKind::Write => false,
        };
        if !valid {
            return false;
        }
        if self.bone(to).is_some_and(|bone| bone.smart.is_some())
            && self.bone(from).is_some_and(|bone| {
                bone.smart.is_some() || self.smart_child(from).is_some_and(|other| other != to)
            })
        {
            return false;
        }
        let mut pending = vec![to];
        let mut visited = std::collections::BTreeSet::new();
        while let Some(node) = pending.pop() {
            if node == from {
                return false;
            }
            if visited.insert(node) {
                pending.extend(self.links.iter().filter(|l| l.from == node).map(|l| l.to));
            }
        }
        true
    }

    pub fn nodes(&self) -> impl Iterator<Item = (NodeId, &Node)> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.as_ref().map(|n| (NodeId(i), n)))
    }

    pub fn links(&self) -> &[Link] {
        &self.links
    }

    /// Connect `from` into `to`'s input `port`, replacing whatever was there.
    pub fn connect(&mut self, from: NodeId, to: NodeId, port: usize) {
        self.links.retain(|l| !(l.to == to && l.port == port));
        self.links.push(Link { from, to, port });
    }

    pub fn disconnect_inputs(&mut self, to: NodeId) {
        self.links.retain(|l| l.to != to);
    }

    pub fn input(&self, to: NodeId, port: usize) -> Option<NodeId> {
        self.links
            .iter()
            .find(|l| l.to == to && l.port == port)
            .map(|l| l.from)
    }

    /// Inputs sorted by port.
    fn inputs(&self, to: NodeId) -> Vec<(usize, NodeId)> {
        let mut v: Vec<_> = self
            .links
            .iter()
            .filter(|l| l.to == to)
            .map(|l| (l.port, l.from))
            .collect();
        v.sort();
        v
    }

    /// Everything visible from `out` (a Display or Write) on `frame`, back to front.
    pub fn evaluate(
        &self,
        out: NodeId,
        xsheet: &Xsheet,
        frame: u32,
    ) -> Result<Vec<RenderItem>, EvalError> {
        Ok(self
            .render_commands(out, xsheet, frame)?
            .into_iter()
            .filter_map(|command| match command {
                RenderCommand::Drawing(item) if !item.matte_pass => Some(item),
                _ => None,
            })
            .collect())
    }

    pub fn render_commands(
        &self,
        out: NodeId,
        xsheet: &Xsheet,
        frame: u32,
    ) -> Result<Vec<RenderCommand>, EvalError> {
        let mut commands = Vec::new();
        self.eval_image(out, xsheet, frame, 0, false, &mut commands)?;
        Ok(commands)
    }

    /// The full transform a drawing node gets from its pegs on `frame`.
    pub fn world_transform(&self, drawing: NodeId, frame: u32) -> Result<Affine, EvalError> {
        self.world_pose(drawing, frame).map(|pose| pose.transform)
    }

    pub fn world_pose(&self, node: NodeId, frame: u32) -> Result<StagePose, EvalError> {
        match self.input(node, 0) {
            Some(p) => self.eval_transform(p, frame, 0),
            None => Ok(StagePose::default()),
        }
    }

    fn get(&self, id: NodeId, depth: usize) -> Result<&Node, EvalError> {
        if depth > MAX_DEPTH {
            return Err(EvalError::Cycle(id));
        }
        self.node(id).ok_or(EvalError::UnknownNode(id))
    }

    fn eval_image(
        &self,
        id: NodeId,
        xs: &Xsheet,
        frame: u32,
        depth: usize,
        matte_pass: bool,
        out: &mut Vec<RenderCommand>,
    ) -> Result<(), EvalError> {
        let node = self.get(id, depth)?;
        let key = self.sample_key(id, frame);
        let enabled = key.map_or(node.enabled, |key| key.enabled);
        if !enabled && !matches!(node.kind, NodeKind::Effect(_) | NodeKind::Code(_)) {
            return Ok(());
        }
        match &node.kind {
            NodeKind::Display | NodeKind::Write => {
                if let Some(src) = self.input(id, 0) {
                    self.eval_image(src, xs, frame, depth + 1, matte_pass, out)?;
                }
            }
            NodeKind::Composite => {
                // Highest port is furthest back, so it's emitted first.
                for (_, src) in self.inputs(id).into_iter().rev() {
                    self.eval_image(src, xs, frame, depth + 1, matte_pass, out)?;
                }
            }
            NodeKind::Gradient(gradient) => out.push(RenderCommand::Gradient(
                key.and_then(|key| key.gradient).unwrap_or(*gradient),
            )),
            // Motion, not an image: a chart never renders.
            NodeKind::Chart(_) => {}
            NodeKind::Code(code) => {
                if let Some(image) = self.input(id, 0) {
                    if !enabled {
                        return self.eval_image(image, xs, frame, depth + 1, matte_pass, out);
                    }
                    out.push(RenderCommand::BeginEffect);
                    self.eval_image(image, xs, frame, depth + 1, matte_pass, out)?;
                    let mut more = [false; 3];
                    for (port, on) in more.iter_mut().enumerate() {
                        if let Some(src) = self.input(id, port + 1) {
                            out.push(RenderCommand::BeginEffect);
                            self.eval_image(src, xs, frame, depth + 1, matte_pass, out)?;
                            *on = true;
                        }
                    }
                    out.push(RenderCommand::EndCode {
                        code: Box::new(code.at_frame(frame)),
                        frame,
                        more,
                    });
                }
            }
            NodeKind::Effect(Effect::Mask { inverted }) => {
                if let Some(image) = self.input(id, 0) {
                    if let Some(matte) = self.input(id, 1).filter(|_| enabled) {
                        let inverted = match key.and_then(|key| key.effect) {
                            Some(Effect::Mask { inverted }) => inverted,
                            _ => *inverted,
                        };
                        out.push(RenderCommand::BeginEffect);
                        self.eval_image(image, xs, frame, depth + 1, matte_pass, out)?;
                        out.push(RenderCommand::BeginEffect);
                        self.eval_image(matte, xs, frame, depth + 1, true, out)?;
                        out.push(RenderCommand::EndMask { inverted });
                    } else {
                        self.eval_image(image, xs, frame, depth + 1, matte_pass, out)?;
                    }
                }
            }
            NodeKind::Effect(Effect::Filter {
                filter,
                invert_matte,
            }) => {
                if let Some(image) = self.input(id, 0) {
                    if !enabled {
                        return self.eval_image(image, xs, frame, depth + 1, matte_pass, out);
                    }
                    let (filter, invert) = match key.and_then(|key| key.effect) {
                        Some(Effect::Filter {
                            filter,
                            invert_matte,
                        }) => (filter, invert_matte),
                        _ => (*filter, *invert_matte),
                    };
                    let filter = filter.at_frame(frame);
                    out.push(RenderCommand::BeginEffect);
                    self.eval_image(image, xs, frame, depth + 1, matte_pass, out)?;
                    let matte = match self.input(id, 1) {
                        Some(matte) => {
                            out.push(RenderCommand::BeginEffect);
                            self.eval_image(matte, xs, frame, depth + 1, true, out)?;
                            Some(invert)
                        }
                        None => None,
                    };
                    out.push(RenderCommand::EndFilter { filter, matte });
                }
            }
            NodeKind::Effect(Effect::Time { step, offset }) => {
                if let Some(image) = self.input(id, 0) {
                    let (step, offset) = match key.and_then(|key| key.effect) {
                        Some(Effect::Time { step, offset }) => (step, offset),
                        _ => (*step, *offset),
                    };
                    let shown = if enabled {
                        retime(frame, step, offset)
                    } else {
                        frame
                    };
                    self.eval_image(image, xs, shown, depth + 1, matte_pass, out)?;
                }
            }
            NodeKind::Effect(Effect::Blur { radius, mode }) => {
                if let Some(image) = self.input(id, 0) {
                    if !enabled {
                        return self.eval_image(image, xs, frame, depth + 1, matte_pass, out);
                    }
                    let (radius, mode) = match key.and_then(|key| key.effect) {
                        Some(Effect::Blur { radius, mode }) => (radius, mode),
                        _ => (*radius, *mode),
                    };
                    out.push(RenderCommand::BeginEffect);
                    match mode {
                        BlurMode::Trail {
                            duration,
                            samples,
                            falloff,
                        } => self.eval_trail(
                            image,
                            xs,
                            frame,
                            depth,
                            matte_pass,
                            (duration, samples, falloff),
                            out,
                        )?,
                        _ => self.eval_image(image, xs, frame, depth + 1, matte_pass, out)?,
                    }
                    let matte = match self.input(id, 1) {
                        Some(matte) => {
                            out.push(RenderCommand::BeginEffect);
                            self.eval_image(matte, xs, frame, depth + 1, true, out)?;
                            true
                        }
                        None => false,
                    };
                    out.push(RenderCommand::EndBlur {
                        radius,
                        mode,
                        matte,
                    });
                }
            }
            NodeKind::Effect(effect) => {
                if let Some(src) = self.input(id, 0) {
                    if enabled {
                        out.push(RenderCommand::BeginEffect);
                    }
                    self.eval_image(src, xs, frame, depth + 1, matte_pass, out)?;
                    if enabled {
                        out.push(RenderCommand::EndEffect(
                            key.and_then(|key| key.effect).unwrap_or(*effect),
                        ));
                    }
                }
            }
            NodeKind::Drawing { column } => {
                if !matte_pass && self.is_drawing_matte(id) {
                    return Ok(());
                }
                let col = xs.column(*column);
                if let Some(drawing) = col.filter(|c| c.visible).and_then(|c| c.get(frame)) {
                    let pose = match self.input(id, 0) {
                        Some(p) => self.eval_transform(p, frame, depth + 1)?,
                        None => StagePose::default(),
                    };
                    let warp = match self.input(id, 0) {
                        Some(p) => self.warp_chain(p, frame, depth + 1)?,
                        None => None,
                    };
                    out.push(RenderCommand::Drawing(RenderItem {
                        node: id,
                        column: *column,
                        drawing,
                        transform: pose.transform,
                        image_transform: pose.artwork_plane(),
                        depth: pose.depth,
                        matte_pass,
                        warp,
                    }));
                }
            }
            NodeKind::Peg(_)
            | NodeKind::MeshWarp(_)
            | NodeKind::Skeleton(_)
            | NodeKind::Bone(_) => {}
        }
        Ok(())
    }

    /// The input at the times a motion trail samples, newest first, each
    /// in its own layer, then the command that blends them. Times between
    /// frames come from the frames on either side, with each drawing's
    /// transform blended (`between_commands`), so a trail is smooth even
    /// though the graph is evaluated on whole frames.
    #[allow(clippy::too_many_arguments)]
    fn eval_trail(
        &self,
        image: NodeId,
        xs: &Xsheet,
        frame: u32,
        depth: usize,
        matte_pass: bool,
        (duration, samples, falloff): (f32, u8, f32),
        out: &mut Vec<RenderCommand>,
    ) -> Result<(), EvalError> {
        // Duration 3 spans from 2 frames before up to this one.
        let per_frame = f32::from(samples.clamp(1, 16));
        let span = (duration.clamp(1.0, 64.0) - 1.0) * per_frame;
        let count = (span.round() as u32 + 1).min(64);
        let mut cache: std::collections::HashMap<u32, Vec<RenderCommand>> = Default::default();
        let mut at = |f: u32| -> Result<Vec<RenderCommand>, EvalError> {
            if let Some(c) = cache.get(&f) {
                return Ok(c.clone());
            }
            let mut c = Vec::new();
            self.eval_image(image, xs, f, depth + 1, matte_pass, &mut c)?;
            cache.insert(f, c.clone());
            Ok(c)
        };
        let mut used = 0;
        for k in 0..count {
            let t = frame as f32 - k as f32 / per_frame;
            // No samples before the first frame.
            if t < 0.0 {
                break;
            }
            let whole = t.floor();
            let part = t - whole;
            let commands = if part <= 1e-4 {
                at(whole as u32)?
            } else {
                let before = at(whole as u32)?;
                let after = at(whole as u32 + 1)?;
                between_commands(&before, &after, part)
            };
            out.push(RenderCommand::BeginEffect);
            out.extend(commands);
            used += 1;
        }
        out.push(RenderCommand::EndTrail {
            samples: used,
            falloff,
        });
        Ok(())
    }

    /// The Mesh Warps between a drawing and the stage, from the position
    /// node `id` above it upward; None when none of them bends anything.
    fn warp_chain(
        &self,
        id: NodeId,
        frame: u32,
        depth: usize,
    ) -> Result<Option<std::sync::Arc<crate::warp::Warp>>, EvalError> {
        // The chain from the nearest node up to the root.
        let mut chain = Vec::new();
        let mut at = Some(id);
        while let Some(n) = at {
            if chain.len() + depth > MAX_DEPTH {
                return Err(EvalError::Cycle(n));
            }
            chain.push(n);
            at = self.input(n, 0);
        }
        let bound_bone = chain
            .iter()
            .copied()
            .find(|&id| self.bone(id).is_some() && self.enabled_at(id, frame));
        let mut steps = Vec::new();
        let mut outer = Affine::IDENTITY;
        let mut lines = crate::warp::WarpLines::Paths;
        for &n in chain.iter().rev() {
            let node = self.get(n, depth)?;
            let enabled = self
                .sample_key(n, frame)
                .map_or(node.enabled, |key| key.enabled);
            if !enabled {
                continue;
            }
            match &node.kind {
                NodeKind::Peg(p) | NodeKind::Skeleton(p) => {
                    outer = outer.compose(self.peg_transform(n, p, frame))
                }
                NodeKind::Bone(bone) if bound_bone == Some(n) => {
                    let pose = self.bone_pose_inner(n, frame, depth)?;
                    let radius = self
                        .parent_bone(n)
                        .map_or(0.0, |_| bone.bend_radius.clamp(0.0, pose.length));
                    let field = BoneField {
                        rest_inverse: pose.rest.inverse().unwrap_or(Affine::IDENTITY),
                        parent: pose.parent_skin,
                        child: pose.skin(),
                        radius,
                    };
                    steps.push(crate::warp::WarpStep {
                        outer,
                        field: crate::warp::WarpField::Bone(Box::new(field)),
                    });
                    outer = Affine::IDENTITY;
                }
                NodeKind::MeshWarp(w) => {
                    if let Some(field) = w.field_at(frame) {
                        steps.push(crate::warp::WarpStep { outer, field });
                        if w.lines == crate::warp::WarpLines::Shape {
                            lines = w.lines;
                        }
                        outer = Affine::IDENTITY;
                    }
                }
                _ => {}
            }
        }
        let warp = crate::warp::Warp {
            steps,
            inner: outer,
            lines,
        };
        Ok((!warp.steps.is_empty() && !warp.is_flat()).then(|| std::sync::Arc::new(warp)))
    }

    /// The nearest bone above a drawing and the intervening peg transform.
    fn drawing_bone_binding(&self, drawing: NodeId, frame: u32) -> Option<(NodeId, Affine)> {
        let mut id = drawing;
        let mut inner = Affine::IDENTITY;
        for _ in 0..MAX_DEPTH {
            id = self.input(id, 0)?;
            match &self.node(id)?.kind {
                NodeKind::Bone(_) => return Some((id, inner)),
                NodeKind::Peg(peg) => {
                    if self.enabled_at(id, frame) {
                        inner = self.peg_transform(id, peg, frame).compose(inner);
                    }
                }
                NodeKind::MeshWarp(_) => {}
                _ => return None,
            }
        }
        None
    }

    pub fn drawing_bone(&self, drawing: NodeId, frame: u32) -> Option<NodeId> {
        self.drawing_bone_binding(drawing, frame).map(|(id, _)| id)
    }

    /// The attached bone's rest endpoints in the drawing's local coordinates.
    pub fn drawing_bone_guide(&self, drawing: NodeId, frame: u32) -> Option<[(f32, f32); 2]> {
        let (id, inner) = self.drawing_bone_binding(drawing, frame)?;
        let pose = self.bone_pose(id, frame)?;
        let guide = inner.inverse()?.compose(pose.rest);
        Some([guide.apply(0.0, 0.0), guide.apply(pose.length, 0.0)])
    }

    pub fn bone(&self, id: NodeId) -> Option<&Bone> {
        match &self.node(id)?.kind {
            NodeKind::Bone(bone) => Some(bone),
            _ => None,
        }
    }

    pub fn parent_bone(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.input(id, 0)?;
        self.bone(parent).map(|_| parent)
    }

    fn enabled_at(&self, id: NodeId, frame: u32) -> bool {
        self.node(id).is_some_and(|node| {
            self.sample_key(id, frame)
                .map_or(node.enabled, |key| key.enabled)
        })
    }

    fn smart_child(&self, upper: NodeId) -> Option<NodeId> {
        self.links
            .iter()
            .filter(|link| link.from == upper && link.port == 0)
            .map(|link| link.to)
            .filter(|&id| self.bone(id).is_some_and(|b| b.smart.is_some()))
            .min()
    }

    /// The lower bone storing the active IK target for either member of the pair.
    pub fn smart_controller(&self, id: NodeId, frame: u32) -> Option<NodeId> {
        if !self.enabled_at(id, frame) {
            return None;
        }
        let controller = if self.parent_bone(id).is_some_and(|parent| {
            self.enabled_at(parent, frame) && self.smart_child(parent) == Some(id)
        }) {
            Some(id)
        } else {
            self.smart_child(id)
                .filter(|&child| self.enabled_at(child, frame))
        };
        controller.filter(|_| !self.rig_has_anchors(self.rig_root(id), frame))
    }

    /// A smart joint owns two bones, so another solver cannot drive either one.
    pub fn can_make_smart(&self, lower: NodeId) -> bool {
        let Some(upper) = self.parent_bone(lower) else {
            return false;
        };
        self.bone(lower).is_some_and(|b| b.smart.is_none())
            && self.bone(upper).is_some_and(|b| b.smart.is_none())
            && self.smart_child(upper).is_none()
            && self.smart_child(lower).is_none()
    }

    /// Position of the bone relative to its skeleton, before Camera projection.
    pub fn bone_pose(&self, id: NodeId, frame: u32) -> Option<BonePose> {
        self.bone(id)?;
        self.bone_pose_inner(id, frame, 0).ok()
    }

    fn bone_pose_inner(&self, id: NodeId, frame: u32, depth: usize) -> Result<BonePose, EvalError> {
        self.get(id, depth)?;
        let bone = self.bone(id).ok_or(EvalError::UnknownNode(id))?;
        let parent = self.parent_bone(id);
        let (rest_base, posed_base, parent_skin) = if let Some(parent) = parent {
            let parent = self.bone_pose_inner(parent, frame, depth + 1)?;
            // Children start at the stretched tip, without being stretched.
            (
                parent.rest.compose(Affine::translate(parent.length, 0.0)),
                parent.posed.compose(Affine::translate(parent.reach(), 0.0)),
                parent.skin(),
            )
        } else {
            let origin = Affine::translate(bone.origin[0], bone.origin[1]);
            (origin, origin, Affine::IDENTITY)
        };
        let rest_turn = Affine::rotate_deg(bone.rest_angle);
        let mut turn = bone.rest_angle;
        if self.enabled_at(id, frame) {
            turn += bone.rotation.at(frame);
            if let Some(lower) = self.smart_controller(id, frame) {
                if let Some((upper, lower_bone)) = self
                    .parent_bone(lower)
                    .and_then(|upper| self.bone(upper))
                    .zip(self.bone(lower))
                {
                    if let Some(joint) = &lower_bone.smart {
                        let [aim, bend] = joint.solve(frame, upper.length(), lower_bone.length());
                        turn = if lower == id {
                            bend
                        } else {
                            bone.rest_angle + aim
                        };
                    }
                }
            }
        }
        let stretch = if self.enabled_at(id, frame) {
            bone.stretch_at(frame)
        } else {
            1.0
        };
        Ok(BonePose {
            rest: rest_base.compose(rest_turn),
            posed: posed_base.compose(Affine::rotate_deg(turn)),
            parent_skin,
            length: bone.length(),
            scale: bone.stretch_scale(stretch),
        })
    }

    /// Every bone in the rig `root` (see [`Graph::rig_root`]), parents
    /// before their children.
    pub fn rig_bones(&self, root: NodeId) -> Vec<NodeId> {
        let mut bones: Vec<(usize, NodeId)> = self
            .nodes()
            .filter(|(id, _)| self.bone(*id).is_some() && self.rig_root(*id) == root)
            .map(|(id, _)| {
                let mut depth = 0;
                let mut at = id;
                while let Some(p) = self.parent_bone(at) {
                    depth += 1;
                    at = p;
                    if depth > MAX_DEPTH {
                        break;
                    }
                }
                (depth, id)
            })
            .collect();
        bones.sort();
        bones.into_iter().map(|(_, id)| id).collect()
    }

    /// Pose a tip, or move its anchor target, while preserving every locked
    /// tip in the rig. Coordinates are relative to the skeleton peg.
    pub fn solve_rig(
        &self,
        dragged: NodeId,
        target: [f32; 2],
        frame: u32,
    ) -> Option<crate::rig::RigSolution> {
        let root = self.rig_root(dragged);
        self.solve_anchored_rig(root, Some((dragged, target)), [0.0; 2], frame, None)
    }

    /// Translate the skeleton by a local delta while its anchors remain
    /// in their original stage positions.
    pub fn solve_rig_translation(
        &self,
        root: NodeId,
        delta: [f32; 2],
        frame: u32,
    ) -> Option<crate::rig::RigSolution> {
        self.solve_anchored_rig(root, None, delta, frame, None)
    }

    pub fn flip_anchored_bend(&self, bone: NodeId, frame: u32) -> Option<crate::rig::RigSolution> {
        let lower = if self.parent_bone(bone).is_some() {
            bone
        } else {
            self.links
                .iter()
                .find(|link| link.from == bone && self.bone(link.to).is_some())?
                .to
        };
        self.solve_anchored_rig(self.rig_root(lower), None, [0.0; 2], frame, Some(lower))
    }

    pub fn rig_has_anchors(&self, root: NodeId, frame: u32) -> bool {
        self.rig_bones(root).into_iter().any(|id| {
            self.enabled_at(id, frame) && self.bone(id).is_some_and(|bone| bone.anchor.is_some())
        })
    }

    fn solve_anchored_rig(
        &self,
        root: NodeId,
        drag: Option<(NodeId, [f32; 2])>,
        translation: [f32; 2],
        frame: u32,
        flip: Option<NodeId>,
    ) -> Option<crate::rig::RigSolution> {
        use crate::rig::{AnchorKind, RigEdge, RigSolution};
        let bones = self.rig_bones(root);
        let mut joint_index = BTreeMap::new();
        let mut points = Vec::new();
        let mut pins = Vec::new();
        let mut aims = Vec::new();
        let mut edges = Vec::new();
        let mut bases = Vec::new();
        for &id in &bones {
            let bone = self.bone(id)?;
            let pose = self.bone_pose(id, frame)?;
            let start = if let Some(parent) = self.parent_bone(id) {
                *joint_index.get(&parent)?
            } else {
                let index = points.len();
                points.push([pose.posed.tx, pose.posed.ty]);
                bases.push(index);
                index
            };
            let end = points.len();
            let (x, y) = pose.tip();
            points.push([x, y]);
            joint_index.insert(id, end);
            let (min, max) = bone.stretch_range();
            let length = bone.length();
            edges.push(RigEdge {
                start,
                end,
                length: pose.reach(),
                range: [length * min, length * max],
                spring_stiffness: bone.spring_stiffness,
                rest_angle: bone.rest_angle,
            });
            if let Some(anchor) = bone.anchor.as_ref().filter(|_| self.enabled_at(id, frame)) {
                let goal = [anchor.target[0].at(frame), anchor.target[1].at(frame)];
                match anchor.kind {
                    AnchorKind::Locked => pins.push((end, goal)),
                    AnchorKind::Aim => aims.push((end, goal)),
                }
            }
        }
        if pins.is_empty() && aims.is_empty() {
            return None;
        }
        let reflected = flip.and_then(|id| {
            let upper = self.parent_bone(id)?;
            let joint = joint_index[&upper];
            if pins.iter().any(|&(i, _)| i == joint) {
                return None;
            }
            let tip = joint_index[&id];
            let edge = edges.iter().find(|edge| edge.end == joint)?;
            let [x, y] = points[edge.start];
            let axis = [points[tip][0] - x, points[tip][1] - y];
            let len_squared = axis[0] * axis[0] + axis[1] * axis[1];
            if len_squared < 1e-6 {
                return None;
            }
            let d = [points[joint][0] - x, points[joint][1] - y];
            let along = (d[0] * axis[0] + d[1] * axis[1]) / len_squared;
            let next = [
                x + 2.0 * along * axis[0] - d[0],
                y + 2.0 * along * axis[1] - d[1],
            ];
            Some((joint, tip, next))
        });
        if flip.is_some() && reflected.is_none() {
            return Some(RigSolution::default());
        }
        let drive = drag.and_then(|(id, mut goal)| {
            let index = *joint_index.get(&id)?;
            let bone = self.bone(id)?;
            if bone.spring_stiffness > 0.0 && bone.anchor.is_none() {
                let pose = self.bone_pose(id, frame)?;
                let (x, y) = pose.posed.inverse()?.apply(goal[0], goal[1]);
                let wanted = bone.rotation.at(frame) + y.atan2(x).to_degrees();
                let turn = (bone.spring_rotation(wanted) - bone.rotation.at(frame)).to_radians();
                let reach = x.hypot(y);
                let (x, y) = pose.posed.apply(reach * turn.cos(), reach * turn.sin());
                goal = [x, y];
            }
            Some((index, goal))
        });
        let attempt = |fraction: f32| {
            let shift = translation.map(|v| v * fraction);
            let local = |p: [f32; 2]| [p[0] - shift[0], p[1] - shift[1]];
            let mut hard: Vec<_> = bases.iter().map(|&i| (i, points[i])).collect();
            let mut soft: Vec<_> = aims.iter().map(|&(i, goal)| (i, local(goal))).collect();
            let mut seed = points.clone();
            if let Some((joint, tip, next)) = reflected {
                seed[joint] = next;
                if !pins.iter().any(|&(i, _)| i == tip) {
                    hard.push((tip, local(points[tip])));
                }
            }
            let mut accepted_target = None;
            for &(i, goal) in &pins {
                let target = if let Some((_, desired)) = drive.filter(|(index, _)| *index == i) {
                    let target = [
                        goal[0] + (desired[0] - goal[0]) * fraction,
                        goal[1] + (desired[1] - goal[1]) * fraction,
                    ];
                    accepted_target = Some(target);
                    target
                } else {
                    local(goal)
                };
                hard.push((i, target));
            }
            if let Some((i, goal)) = drive {
                if aims.iter().any(|&(j, _)| j == i) {
                    soft.retain(|&(j, _)| j != i);
                    soft.push((i, goal));
                    accepted_target = Some(goal);
                } else if !pins.iter().any(|&(j, _)| j == i) {
                    let from = points[i];
                    hard.push((
                        i,
                        [
                            from[0] + (goal[0] - from[0]) * fraction,
                            from[1] + (goal[1] - from[1]) * fraction,
                        ],
                    ));
                }
            }
            let solved = crate::rig::solve_tree(&seed, &edges, &hard, &soft)?;
            Some((solved, shift, accepted_target))
        };
        let result = attempt(1.0).or_else(|| {
            let mut result = attempt(0.0);
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..10 {
                let middle = (lo + hi) * 0.5;
                if let Some(solution) = attempt(middle) {
                    result = Some(solution);
                    lo = middle;
                } else {
                    hi = middle;
                }
            }
            result
        });
        let Some((solved, translation, target)) = result else {
            return Some(RigSolution::default());
        };
        let mut angles = BTreeMap::new();
        let mut changes = Vec::new();
        for (&id, edge) in bones.iter().zip(&edges) {
            let bone = self.bone(id)?;
            let [x, y] = solved[edge.start];
            let [tx, ty] = solved[edge.end];
            let angle = (ty - y).atan2(tx - x).to_degrees();
            let parent_angle = self
                .parent_bone(id)
                .and_then(|p| angles.get(&p))
                .copied()
                .unwrap_or(0.0);
            angles.insert(id, angle);
            let wanted = angle - parent_angle - bone.rest_angle;
            let now = bone.rotation.at(frame);
            let rotation = now + (wanted - now + 180.0).rem_euclid(360.0) - 180.0;
            let stretch = (tx - x).hypot(ty - y) / bone.length();
            if (rotation - now).abs() > 1e-3 || (stretch - bone.stretch_at(frame)).abs() > 1e-4 {
                changes.push((id, rotation, stretch));
            }
        }
        Some(RigSolution {
            changes,
            feasible: true,
            translation,
            target,
        })
    }

    /// The skeleton that owns this bone, or the disconnected chain's root bone.
    pub fn rig_root(&self, mut id: NodeId) -> NodeId {
        for _ in 0..MAX_DEPTH {
            if self.bone(id).is_none() {
                break;
            }
            let Some(parent) = self.input(id, 0) else {
                break;
            };
            id = parent;
        }
        id
    }

    /// Scene-space peg above the bone chain.
    pub fn rig_stage_pose(&self, mut id: NodeId, frame: u32) -> Option<StagePose> {
        for _ in 0..MAX_DEPTH {
            match self.parent_bone(id) {
                Some(parent) => id = parent,
                None => return self.world_pose(id, frame).ok(),
            }
        }
        None
    }

    /// The IK target axes relative to the skeleton peg.
    pub fn smart_target_basis(&self, lower: NodeId, frame: u32) -> Option<Affine> {
        let upper = self.parent_bone(lower)?;
        let bone = self.bone(upper)?;
        let base = if let Some(parent) = self.parent_bone(upper) {
            let pose = self.bone_pose(parent, frame)?;
            pose.posed.compose(Affine::translate(pose.reach(), 0.0))
        } else {
            Affine::translate(bone.origin[0], bone.origin[1])
        };
        Some(base.compose(Affine::rotate_deg(bone.rest_angle)))
    }

    /// The pegs following chart `chart`, lowest id first.
    pub fn chart_followers(&self, chart: NodeId) -> Vec<NodeId> {
        let mut pegs: Vec<NodeId> = self
            .links
            .iter()
            .filter(|l| l.from == chart && l.port == MOTION_PORT)
            .map(|l| l.to)
            .filter(|&to| matches!(self.node(to).map(|n| &n.kind), Some(NodeKind::Peg(_))))
            .collect();
        pegs.sort();
        pegs
    }

    /// The Smart Chart on a peg's Motion port, if it's there and enabled.
    pub fn followed_chart(&self, peg: NodeId) -> Option<(NodeId, &crate::chart::Chart)> {
        let id = self.input(peg, MOTION_PORT)?;
        match &self.node(id)?.kind {
            NodeKind::Chart(chart) => Some((id, chart)),
            _ => None,
        }
    }

    /// What a peg's chart adds on `frame`, in the peg's parent space: the
    /// artwork travels with the chart from where the chart starts, and
    /// turns, tilts and scales around the chart's current position. None
    /// when the peg follows no chart, or the chart is off. Also the flat
    /// part (without tilt) and whether it tilts.
    fn chart_motion_parts(&self, peg: NodeId, frame: u32) -> Option<(StagePose, Affine, bool)> {
        let NodeKind::Peg(p) = &self.node(peg)?.kind else {
            return None;
        };
        let (id, chart) = self.followed_chart(peg)?;
        if !self.enabled_at(id, frame) {
            return None;
        }
        let curve = crate::chart::shared_curve(chart);
        let start = curve.position(f32::MIN)?;
        let m = curve.sample(frame as f32)?;
        let at = Affine::translate(m.position[0], m.position[1]);
        let mut turn = Affine::IDENTITY;
        if p.follow.rotation {
            turn = turn.compose(Affine::rotate_deg(m.rotation));
        }
        if p.follow.scale {
            turn = turn.compose(Affine::scale(m.scale[0], m.scale[1]));
        }
        let turn = turn.compose(Affine::translate(-start[0], -start[1]));
        let flat = at.compose(turn);
        let tilted = p.follow.tilt && m.tilt != [0.0; 2];
        let pose = if tilted {
            StagePose::flat(at)
                .compose(StagePose::tilt(m.tilt))
                .compose(StagePose::flat(turn))
        } else {
            StagePose::flat(flat)
        };
        Some((pose, flat, tilted))
    }

    /// The chart motion a peg gets on `frame`, as a 2D transform (a 3D
    /// tilt as seen by the camera). None when it follows no chart.
    pub fn chart_motion(&self, peg: NodeId, frame: u32) -> Option<Affine> {
        self.chart_motion_parts(peg, frame)
            .map(|(pose, ..)| pose.transform)
    }

    /// A peg's own transform on `frame`, with the chart it follows.
    pub fn peg_transform(&self, id: NodeId, peg: &PegParams, frame: u32) -> Affine {
        let own = peg.stage_transform(frame);
        let placed = self
            .chart_motion_parts(id, frame)
            .map_or(own, |(m, ..)| m.compose(own))
            .transform;
        let parent = self.parent_world(id, frame, 0, true);
        let linked = self.linked_motion(id, peg, frame, parent, placed, 0);
        peg.motion_at(frame, placed, linked)
            .map_or(placed, |(before, after, _)| {
                before.compose(placed).compose(after)
            })
    }

    /// Where peg `id`'s parent puts it on `frame` (the identity with no
    /// parent, or when it can't be worked out).
    fn parent_world(&self, id: NodeId, frame: u32, depth: usize, springs: bool) -> Affine {
        self.input(id, 0)
            .and_then(|p| self.eval_transform_with(p, frame, depth + 1, springs).ok())
            .map_or(Affine::IDENTITY, |pose| pose.transform)
    }

    /// Where node `id`'s pivot is in the scene on `frame` (a peg's pivot,
    /// or the origin of anything else it moves).
    fn pivot_in_scene(&self, id: NodeId, frame: u32, depth: usize) -> Option<[f32; 2]> {
        let pivot = match &self.node(id)?.kind {
            NodeKind::Peg(p) | NodeKind::Skeleton(p) => p.pivot,
            _ => (0.0, 0.0),
        };
        let pose = self.eval_transform(id, frame, depth + 1).ok()?;
        let (x, y) = pose.transform.apply(pivot.0, pivot.1);
        Some([x, y])
    }

    /// Does peg `id` carry `other`: is it above `other` in its chain of
    /// parents? Following or looking at something it carries would chase
    /// its own tail.
    pub fn carries(&self, id: NodeId, other: NodeId) -> bool {
        let mut at = Some(other);
        for _ in 0..=MAX_DEPTH {
            match at {
                Some(n) if n == id => return true,
                Some(n) => at = self.input(n, 0),
                None => return false,
            }
        }
        true
    }

    /// What peg `id`'s motions that react to the scene (Spring, Follow,
    /// Look at) add on `frame`. `parent` is where its parent puts it and
    /// `placed` where its keys and chart put it, in its parent's space.
    fn linked_motion(
        &self,
        id: NodeId,
        peg: &PegParams,
        frame: u32,
        parent: Affine,
        placed: Affine,
        depth: usize,
    ) -> crate::motion::Offset {
        use crate::motion::{spring_step, MotionKind, Offset};
        let mut out = Offset::default();
        // Scene-space moves into the parent's space.
        let Some(back) = parent.inverse() else {
            return out;
        };
        let vector = |v: [f32; 2]| [back.a * v[0] + back.c * v[1], back.b * v[0] + back.d * v[1]];
        for m in peg.motions.iter().filter(|m| m.on && m.is_linked()) {
            match &m.kind {
                MotionKind::Spring { stiffness, damping } => {
                    // Where its pivot would be with no spring, frame by
                    // frame: the spring chases it.
                    let pivot_at = |f: u32| {
                        let parent = self.parent_world(id, f, depth, false);
                        let chart = self.chart_motion(id, f).unwrap_or(Affine::IDENTITY);
                        let placed = chart.compose(peg.flat_transform_at(f));
                        let (x, y) = parent.compose(placed).apply(peg.pivot.0, peg.pivot.1);
                        [x, y]
                    };
                    let start = frame.saturating_sub(crate::motion::SPRING_FRAMES);
                    let (mut at, mut speed) = (pivot_at(start), [0.0; 2]);
                    let mut goal = at;
                    for f in start + 1..=frame {
                        goal = pivot_at(f);
                        (at, speed) = spring_step(at, speed, goal, *stiffness, *damping);
                    }
                    let d = vector([at[0] - goal[0], at[1] - goal[1]]);
                    out.position[0] += d[0];
                    out.position[1] += d[1];
                }
                MotionKind::Follow {
                    target: Some(target),
                    amount,
                    delay,
                } if *target != id && !self.carries(id, *target) => {
                    let then = frame.saturating_sub(*delay).max(1);
                    let (Some(now), Some(first)) = (
                        self.pivot_in_scene(*target, then, depth),
                        self.pivot_in_scene(*target, 1, depth),
                    ) else {
                        continue;
                    };
                    let k = amount.at(frame);
                    let d = vector([(now[0] - first[0]) * k, (now[1] - first[1]) * k]);
                    out.position[0] += d[0];
                    out.position[1] += d[1];
                }
                MotionKind::LookAt {
                    target: Some(target),
                    amount,
                    facing,
                } if *target != id && !self.carries(id, *target) => {
                    let Some(seen) = self.pivot_in_scene(*target, frame, depth) else {
                        continue;
                    };
                    let (tx, ty) = back.apply(seen[0], seen[1]);
                    let (px, py) = placed.apply(peg.pivot.0, peg.pivot.1);
                    let (px, py) = (px + out.position[0], py + out.position[1]);
                    if (tx - px).hypot(ty - py) < 1e-3 {
                        continue;
                    }
                    let want = (ty - py).atan2(tx - px).to_degrees();
                    let own = placed.b.atan2(placed.a).to_degrees();
                    let turn = (want - facing - own + 180.0).rem_euclid(360.0) - 180.0;
                    out.angle += turn * amount.at(frame);
                }
                _ => {}
            }
        }
        out
    }

    /// Peg `id` with its shake and motions turned into plain keys on
    /// every frame of `frames`: X, Y, Rotation, and Scale and Depth where
    /// they move. Played back, it moves as before (a chart it follows
    /// stays and is still applied on top). None when it isn't a peg that
    /// moves by itself.
    pub fn bake_motions(
        &self,
        id: NodeId,
        frames: std::ops::RangeInclusive<u32>,
    ) -> Option<PegParams> {
        let (NodeKind::Peg(peg) | NodeKind::Skeleton(peg)) = &self.node(id)?.kind else {
            return None;
        };
        if !peg.moves_by_itself() || frames.is_empty() {
            return None;
        }
        let (px, py) = peg.pivot;
        let mut x = Vec::new();
        let mut y = Vec::new();
        let mut z = Vec::new();
        let mut rotation: Vec<Key> = Vec::new();
        let mut sx = Vec::new();
        let mut sy = Vec::new();
        for f in frames {
            // Flat, before any 3D tilt, which stays as it is.
            let chart = self.chart_motion(id, f).unwrap_or(Affine::IDENTITY);
            let placed = chart.compose(peg.flat_transform_at(f));
            let parent = self.parent_world(id, f, 0, true);
            let linked = self.linked_motion(id, peg, f, parent, placed, 0);
            let moving = peg.motion_at(f, placed, linked);
            let whole = moving.map_or(placed, |(before, after, _)| {
                before.compose(placed).compose(after)
            });
            // What its own keys must give so the chart on top lands it
            // where it is now: T(x, y) · around the pivot: R(r) · S(sx, sy).
            let own = chart.inverse().map_or(whole, |c| c.compose(whole));
            let width = own.a.hypot(own.b);
            let mut r = own.b.atan2(own.a).to_degrees();
            // No jumps where the angle wraps past ±180°.
            if let Some(prev) = rotation.last() {
                r += ((prev.value - r) / 360.0).round() * 360.0;
            }
            let (cx, cy) = own.apply(px, py);
            let dz = moving.map_or(0.0, |(.., dz)| dz);
            x.push(Key::new(f, cx - px));
            y.push(Key::new(f, cy - py));
            z.push(Key::new(f, peg.z.at(f) + dz));
            rotation.push(Key::new(f, r));
            sx.push(Key::new(f, width));
            sy.push(Key::new(
                f,
                (own.a * own.d - own.b * own.c) / width.max(1e-6),
            ));
        }
        let moved = |keys: &[Key], before: Option<&Value>| {
            keys.iter()
                .any(|k| (k.value - before.map_or(1.0, |v| v.at(k.frame))).abs() > 1e-4)
        };
        let mut out = peg.clone();
        out.motions.clear();
        out.x = Value::Keys(x);
        out.y = Value::Keys(y);
        out.rotation = Value::Keys(rotation);
        if moved(&sx, peg.scale_x.as_ref()) || moved(&sy, peg.scale_y.as_ref()) {
            out.scale_x = Some(Value::Keys(sx));
            out.scale_y = Some(Value::Keys(sy));
        }
        if moved(&z, Some(&peg.z)) {
            out.z = Value::Keys(z);
        }
        Some(out)
    }

    fn eval_transform(&self, id: NodeId, frame: u32, depth: usize) -> Result<StagePose, EvalError> {
        self.eval_transform_with(id, frame, depth, true)
    }

    /// `springs`: false leaves out Spring motions, which a spring itself
    /// does while it plays its parent's past frames. Otherwise each spring
    /// in a chain would replay every spring above it, frame by frame.
    fn eval_transform_with(
        &self,
        id: NodeId,
        frame: u32,
        depth: usize,
        springs: bool,
    ) -> Result<StagePose, EvalError> {
        let node = self.get(id, depth)?;
        let parent = match self.input(id, 0) {
            Some(p) => self.eval_transform_with(p, frame, depth + 1, springs)?,
            None => StagePose::default(),
        };
        Ok(match &node.kind {
            NodeKind::Peg(p) | NodeKind::Skeleton(p)
                if self
                    .sample_key(id, frame)
                    .map_or(node.enabled, |key| key.enabled) =>
            {
                let motion = self.chart_motion_parts(id, frame);
                let local = p.stage_transform(frame);
                let local = motion.as_ref().map_or(local, |(m, ..)| m.compose(local));
                let linked = if springs || p.motions.iter().all(|m| !m.is_linked()) {
                    self.linked_motion(id, p, frame, parent.transform, local.transform, depth)
                } else {
                    // Follow and Look at, without the spring.
                    let mut quiet = p.clone();
                    quiet
                        .motions
                        .retain(|m| !matches!(m.kind, crate::motion::MotionKind::Spring { .. }));
                    self.linked_motion(id, &quiet, frame, parent.transform, local.transform, depth)
                };
                let moving = p.motion_at(frame, local.transform, linked);
                let local = moving.map_or(local, |(before, after, dz)| {
                    StagePose::flat(before)
                        .compose(StagePose::from_rows([
                            [1.0, 0.0, 0.0, 0.0],
                            [0.0, 1.0, 0.0, 0.0],
                            [0.0, 0.0, 1.0, dz],
                        ]))
                        .compose(local)
                        .compose(StagePose::flat(after))
                });
                let mut pose = parent.compose(local);
                // A chart's tilt turns the peg in 3D like its own tilt does.
                let tilted = p.tilt_enabled || motion.as_ref().is_some_and(|(.., t)| *t);
                if parent.front.is_some() || tilted {
                    let flat = p.flat_transform_at(frame);
                    let front = parent
                        .front
                        .unwrap_or(parent.transform)
                        .compose(moving.map_or(Affine::IDENTITY, |(t, ..)| t))
                        .compose(motion.as_ref().map_or(flat, |(_, m, _)| m.compose(flat)))
                        .compose(moving.map_or(Affine::IDENTITY, |(_, t, _)| t));
                    pose.front = Some(front);
                    if tilted && p.face_camera {
                        let (x, y) = p.pivot;
                        let [px, py, _] = pose.point_at(x, y);
                        let (fx, fy) = front.apply(x, y);
                        pose.transform = Affine::translate(px - fx, py - fy).compose(front);
                        pose.camera_facing = true;
                    } else if parent.camera_facing {
                        pose.transform = parent.transform.compose(local.transform);
                        pose.camera_facing = true;
                    }
                }
                pose
            }
            _ => parent,
        })
    }
}

/// The commands part way (`t`) from `a` to `b`: the same drawings with
/// their transforms blended, when both frames draw the same things in the
/// same order; otherwise the nearer frame's.
fn between_commands(a: &[RenderCommand], b: &[RenderCommand], t: f32) -> Vec<RenderCommand> {
    let lerp = |x: Affine, y: Affine| Affine {
        a: x.a + (y.a - x.a) * t,
        b: x.b + (y.b - x.b) * t,
        c: x.c + (y.c - x.c) * t,
        d: x.d + (y.d - x.d) * t,
        tx: x.tx + (y.tx - x.tx) * t,
        ty: x.ty + (y.ty - x.ty) * t,
    };
    let matches = a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (RenderCommand::Drawing(x), RenderCommand::Drawing(y)) => {
                x.node == y.node && x.drawing == y.drawing
            }
            (x, y) => std::mem::discriminant(x) == std::mem::discriminant(y),
        });
    if !matches {
        return if t < 0.5 { a.to_vec() } else { b.to_vec() };
    }
    a.iter()
        .zip(b)
        .map(|pair| match pair {
            (RenderCommand::Drawing(x), RenderCommand::Drawing(y)) => {
                let mut item = x.clone();
                item.transform = lerp(x.transform, y.transform);
                item.image_transform = x
                    .image_transform
                    .zip(y.image_transform)
                    .map(|(p, q)| lerp(p, q));
                item.depth = x.depth + (y.depth - x.depth) * t;
                RenderCommand::Drawing(item)
            }
            (x, _) => x.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xsheet::Column;

    /// A chart is motion only: having one changes no render, and its one
    /// place in the graph is a peg's Motion port.
    #[test]
    fn a_chart_renders_nothing_and_connects_only_to_a_peg_motion_port() {
        let mut graph = Graph::default();
        let drawing = graph.add("Drawing", NodeKind::Drawing { column: Id(1) });
        let display = graph.add("Display", NodeKind::Display);
        let peg = graph.add("Peg", NodeKind::Peg(PegParams::default()));
        graph.connect(drawing, display, 0);
        let count = |g: &Graph| {
            g.render_commands(display, &Xsheet::default(), 1)
                .map(|c| c.len())
        };
        let before = count(&graph);
        let chart = graph.add("Head", NodeKind::Chart(Box::default()));
        for other in [drawing, display] {
            assert!(!graph.can_connect_to(chart, other, 0));
            assert!(!graph.can_connect_to(other, chart, 0));
        }
        assert!(graph.can_connect_to(chart, peg, MOTION_PORT));
        assert!(!graph.can_connect_to(chart, peg, 0));
        let other = graph.add("Other", NodeKind::Peg(PegParams::default()));
        assert!(!graph.can_connect_to(other, peg, MOTION_PORT));
        assert!(graph.can_connect_to(other, peg, 0));
        assert_eq!(count(&graph), before);
    }

    /// A drawing under a peg on a chart: where the chart starts, it's
    /// where it was drawn; then it travels, turns and scales with the
    /// chart. Turning the chart off, or the parts off on the peg, stops it.
    #[test]
    fn a_peg_follows_its_chart() {
        use crate::chart::{Chart, Role};
        let mut graph = Graph::default();
        let drawing = graph.add("Ball", NodeKind::Drawing { column: Id(1) });
        let peg = graph.add("Ball-P", NodeKind::Peg(PegParams::default()));
        graph.connect(peg, drawing, 0);
        let mut chart = Chart::default();
        chart.set_point(1, [10.0, 20.0], Role::Key);
        chart.set_point(11, [110.0, 20.0], Role::Key);
        chart.set_rotation(1, 0.0);
        chart.set_rotation(11, 90.0);
        let id = graph.add("Chart", NodeKind::Chart(Box::new(chart)));
        graph.connect(id, peg, MOTION_PORT);
        let at = |g: &Graph, frame: u32, p: (f32, f32)| {
            let (x, y) = g.world_transform(drawing, frame).unwrap().apply(p.0, p.1);
            [(x * 100.0).round() / 100.0, (y * 100.0).round() / 100.0]
        };
        // The chart starts at (10, 20): artwork there doesn't move.
        assert_eq!(at(&graph, 1, (10.0, 20.0)), [10.0, 20.0]);
        assert_eq!(at(&graph, 1, (20.0, 20.0)), [20.0, 20.0]);
        // At the end it's moved 100 along and turned a quarter.
        assert_eq!(at(&graph, 11, (10.0, 20.0)), [110.0, 20.0]);
        assert_eq!(at(&graph, 11, (20.0, 20.0)), [110.0, 30.0]);
        // Position only.
        let mut only = graph.clone();
        if let Some(NodeKind::Peg(p)) = only.node_mut(peg).map(|n| &mut n.kind) {
            p.follow.rotation = false;
        }
        assert_eq!(at(&only, 11, (20.0, 20.0)), [120.0, 20.0]);
        // A disabled chart drives nothing.
        let mut off = graph.clone();
        off.node_mut(id).unwrap().enabled = false;
        assert_eq!(at(&off, 11, (10.0, 20.0)), [10.0, 20.0]);
    }

    /// A chart's 3D tilt reaches a following peg: tilting 60° about Y
    /// foreshortens the artwork across (cos 60° = half), around the chart's
    /// position, and the peg can leave it out.
    #[test]
    fn a_peg_takes_its_charts_tilt() {
        use crate::chart::{Chart, Role};
        let mut graph = Graph::default();
        let drawing = graph.add("Card", NodeKind::Drawing { column: Id(1) });
        let peg = graph.add("Card-P", NodeKind::Peg(PegParams::default()));
        graph.connect(peg, drawing, 0);
        let mut chart = Chart::default();
        chart.set_point(1, [10.0, 0.0], Role::Key);
        chart.set_point(9, [10.0, 0.0], Role::Key);
        chart.set_tilt(1, [0.0, 0.0]);
        chart.set_tilt(9, [0.0, 60.0]);
        let id = graph.add("Chart", NodeKind::Chart(Box::new(chart)));
        graph.connect(id, peg, MOTION_PORT);
        let x = |g: &Graph, frame: u32, px: f32| {
            g.world_transform(drawing, frame).unwrap().apply(px, 0.0).0
        };
        assert!((x(&graph, 1, 30.0) - 30.0).abs() < 1e-3);
        // 20 across from the chart's point becomes 10 at 60°.
        assert!(
            (x(&graph, 9, 30.0) - 20.0).abs() < 1e-3,
            "{}",
            x(&graph, 9, 30.0)
        );
        assert!(
            (x(&graph, 9, 10.0) - 10.0).abs() < 1e-3,
            "turns around the chart"
        );
        if let Some(NodeKind::Peg(p)) = graph.node_mut(peg).map(|n| &mut n.kind) {
            p.follow.tilt = false;
        }
        assert!((x(&graph, 9, 30.0) - 30.0).abs() < 1e-3);
    }

    #[test]
    fn face_camera_preserves_ink_orientation_without_flattening_the_stage_plane() {
        let mut graph = Graph::default();
        let id = graph.add(
            "Tilt",
            NodeKind::Peg(PegParams {
                tilt_enabled: true,
                face_camera: true,
                tilt: Some(Box::new([Value::Constant(0.0), Value::Constant(90.0)])),
                pivot: (10.0, 0.0),
                ..Default::default()
            }),
        );
        let child = graph.add("Child peg", NodeKind::Peg(PegParams::default()));
        let drawing = graph.add("Drawing", NodeKind::Drawing { column: Id(1) });
        graph.connect(id, child, 0);
        graph.connect(child, drawing, 0);
        let pose = graph.world_pose(drawing, 1).unwrap();
        assert_eq!(pose.transform.apply(20.0, 0.0), (20.0, 0.0));
        let [x, _, z] = pose.point_at(20.0, 0.0);
        assert!((x - 10.0).abs() < 1e-4 && (z + 10.0).abs() < 1e-4);
        assert!(pose.artwork_plane().unwrap().a.abs() < 1e-4);
    }

    #[test]
    fn tilted_peg_has_spatial_depth_and_retains_its_pivot() {
        let mut graph = Graph::default();
        let mut peg = PegParams {
            x: Value::Constant(15.0),
            z: Value::Constant(30.0),
            pivot: (2.0, 0.0),
            tilt_enabled: true,
            tilt: Some(Box::new([Value::Constant(0.0), Value::Constant(60.0)])),
            ..Default::default()
        };
        let mut angle = peg.tilt.as_ref().unwrap()[1].clone();
        angle.set_key(1, 60.0);
        angle.set_key(12, 0.0);
        peg.tilt.as_mut().unwrap()[1] = angle;
        let id = graph.add("Tilt", NodeKind::Peg(peg));
        let drawing = graph.add("Drawing", NodeKind::Drawing { column: Id(1) });
        graph.connect(id, drawing, 0);
        assert!(graph.has_key(id, 1));
        let pose = graph.world_pose(drawing, 1).unwrap();
        let pivot = pose.point_at(2.0, 0.0);
        let end = pose.point_at(12.0, 0.0);
        assert!((pivot[0] - 17.0).abs() < 1e-4 && (pivot[2] - 30.0).abs() < 1e-4);
        assert!((end[0] - 22.0).abs() < 1e-4 && end[2] < 22.0);
        assert_eq!(
            graph.world_pose(drawing, 12).unwrap().point_at(12.0, 0.0),
            [27.0, 0.0, 30.0]
        );
    }

    #[test]
    fn blur_reads_legacy_box_settings_and_holds_modes_at_keys() {
        let effect = serde_json::from_str::<Effect>(r#"{"Blur":{"radius":12.0}}"#).unwrap();
        assert_eq!(
            effect,
            Effect::Blur {
                radius: 12.0,
                mode: BlurMode::Box
            }
        );
        let key = |radius, mode| NodeKey {
            enabled: true,
            effect: Some(Effect::Blur { radius, mode }),
            gradient: None,
        };
        let start = key(12.0, BlurMode::Box);
        assert_eq!(start.between(key(24.0, BlurMode::Gaussian), 0.5), start);
        assert_eq!(
            start.between(key(24.0, BlurMode::Box), 0.5),
            key(18.0, BlurMode::Box),
        );
    }

    /// Body (back) under a peg, Head (front); a Composite into a Display.
    fn scene() -> (Graph, Xsheet, NodeId, NodeId) {
        let (head_c, body_c) = (Id(1), Id(2));
        let mut xs = Xsheet::default();
        let mut head = Column::new(head_c, "Head");
        head.expose(Id(10), 1, 4);
        let mut body = Column::new(body_c, "Body");
        body.expose(Id(20), 1, 2);
        xs.columns = vec![head, body];

        let mut g = Graph::default();
        let mut peg = PegParams::default();
        peg.x.set_key(1, 0.0);
        peg.x.set_key(3, 20.0);
        let body_peg = g.add("Body-P", NodeKind::Peg(peg));
        let head_n = g.add("Head", NodeKind::Drawing { column: head_c });
        let body_n = g.add("Body", NodeKind::Drawing { column: body_c });
        let comp = g.add("Composite", NodeKind::Composite);
        let display = g.add("Display", NodeKind::Display);
        g.connect(body_peg, body_n, 0);
        g.connect(head_n, comp, 0);
        g.connect(body_n, comp, 1);
        g.connect(comp, display, 0);
        (g, xs, display, body_peg)
    }

    /// The body drawn through `effect`, between its drawing and the
    /// composite.
    fn through(effect: Effect) -> (Graph, Xsheet, NodeId) {
        let (mut g, xs, display, _) = scene();
        let body = g
            .nodes()
            .find(|(_, n)| n.name == "Body")
            .map(|(id, _)| id)
            .unwrap();
        let comp = g
            .nodes()
            .find(|(_, n)| n.name == "Composite")
            .map(|(id, _)| id)
            .unwrap();
        let fx = g.add("Effect", NodeKind::Effect(effect));
        g.connect(body, fx, 0);
        g.connect(fx, comp, 1);
        (g, xs, display)
    }

    fn body_moves(commands: &[RenderCommand]) -> Vec<f32> {
        commands
            .iter()
            .filter_map(|c| match c {
                RenderCommand::Drawing(item) if item.column == Id(2) => Some(item.transform.tx),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn time_holds_poses_on_twos_and_shifts_them() {
        assert_eq!(retime(3, 2, 0), 2);
        assert_eq!(retime(5, 1, -2), 3);
        assert_eq!(retime(1, 1, -5), 0);
        let (g, xs, display) = through(Effect::Time { step: 2, offset: 0 });
        // Frame 3 has no body drawing, but on twos it shows frame 2's.
        assert_eq!(
            body_moves(&g.render_commands(display, &xs, 3).unwrap()),
            [10.0]
        );
    }

    #[test]
    fn a_motion_trail_samples_earlier_poses_between_frames() {
        let (g, xs, display) = through(Effect::Blur {
            radius: 0.0,
            mode: BlurMode::Trail {
                duration: 2.0,
                samples: 2,
                falloff: 0.0,
            },
        });
        let commands = g.render_commands(display, &xs, 2).unwrap();
        // Frame 2, then half way back to frame 1, then frame 1.
        assert_eq!(body_moves(&commands), [10.0, 5.0, 0.0]);
        assert!(commands
            .iter()
            .any(|c| matches!(c, RenderCommand::EndTrail { samples: 3, .. })));
    }

    #[test]
    fn shake_moves_the_render_but_not_the_pegs_own_transform() {
        let (mut g, xs, display, peg) = scene();
        let plain = body_moves(&g.render_commands(display, &xs, 2).unwrap());
        if let Some(NodeKind::Peg(p)) = g.node_mut(peg).map(|n| &mut n.kind) {
            p.motions.push(crate::motion::Motion::new(
                crate::motion::MotionKind::Shake(Box::default()),
            ));
        }
        let shaken = body_moves(&g.render_commands(display, &xs, 2).unwrap());
        assert_ne!(plain, shaken);
        let Some(NodeKind::Peg(p)) = g.node(peg).map(|n| &n.kind) else {
            panic!()
        };
        assert_eq!(p.transform_at(2).tx, 10.0);
    }

    #[test]
    fn motions_move_the_render_and_bake_to_the_same_keys() {
        let (mut g, xs, display, peg) = scene();
        let plain = body_moves(&g.render_commands(display, &xs, 2).unwrap());
        let [_, orbit, bounce, pendulum, _] = crate::motion::Motion::defaults();
        if let Some(NodeKind::Peg(p)) = g.node_mut(peg).map(|n| &mut n.kind) {
            p.pivot = (5.0, 3.0);
            p.motions = vec![orbit, bounce, pendulum];
            p.motions.push(crate::motion::Motion::new(
                crate::motion::MotionKind::Shake(Box::default()),
            ));
        }
        // The body is only exposed on frames 1 and 2: read the peg itself.
        let at = |g: &Graph, f| g.eval_transform(peg, f, 0).unwrap().transform;
        let live: Vec<Affine> = (1..=30).map(|f| at(&g, f)).collect();
        assert_ne!(
            plain,
            body_moves(&g.render_commands(display, &xs, 2).unwrap())
        );
        // The peg's own transform (what tools edit) is unchanged.
        let Some(NodeKind::Peg(p)) = g.node(peg).map(|n| &n.kind) else {
            panic!()
        };
        assert_eq!(p.transform_at(2).tx, 10.0);
        let baked = g.bake_motions(peg, 1..=30).expect("bakes");
        assert!(!baked.moves_by_itself() && baked.has_key(17));
        g.node_mut(peg).unwrap().kind = NodeKind::Peg(baked);
        for (f, want) in (1..=30).zip(live) {
            let got = at(&g, f);
            for (a, b) in [
                (got.a, want.a),
                (got.b, want.b),
                (got.c, want.c),
                (got.d, want.d),
                (got.tx, want.tx),
                (got.ty, want.ty),
            ] {
                assert!((a - b).abs() < 1e-3, "frame {f}: {got:?} vs {want:?}");
            }
        }
    }

    /// Two pegs side by side: `a` keyed from x 0 on frame 1 to 100 on
    /// frame 10, and `b` (still, at x 0) with `motion`.
    fn two_pegs(motion: crate::motion::MotionKind) -> (Graph, NodeId, NodeId) {
        let mut g = Graph::default();
        let mut a = PegParams::default();
        a.x.set_key(1, 0.0);
        a.x.set_key(10, 100.0);
        let a = g.add("A", NodeKind::Peg(a));
        let b = g.add(
            "B",
            NodeKind::Peg(PegParams {
                motions: vec![crate::motion::Motion::new(motion)],
                ..PegParams::default()
            }),
        );
        (g, a, b)
    }

    fn x_of(g: &Graph, id: NodeId, f: u32) -> f32 {
        g.eval_transform(id, f, 0).unwrap().transform.tx
    }

    #[test]
    fn a_spring_lags_overshoots_and_settles_on_a_moving_parent() {
        use crate::motion::MotionKind;
        let (mut g, a, b) = two_pegs(MotionKind::Spring {
            stiffness: 0.2,
            damping: 0.25,
        });
        g.connect(a, b, 0);
        assert!(x_of(&g, b, 6) < x_of(&g, a, 6) - 1.0, "lags");
        assert!((12..40).any(|f| x_of(&g, b, f) > 100.5), "overshoots");
        assert!((x_of(&g, b, 80) - 100.0).abs() < 0.05, "settles");
        // Bake keeps the spring's motion.
        let live: Vec<f32> = (1..=40).map(|f| x_of(&g, b, f)).collect();
        let baked = g.bake_motions(b, 1..=40).unwrap();
        g.node_mut(b).unwrap().kind = NodeKind::Peg(baked);
        for (f, want) in (1..=40).zip(live) {
            assert!((x_of(&g, b, f) - want).abs() < 1e-3, "frame {f}");
        }
    }

    #[test]
    fn chained_springs_stay_quick() {
        use crate::motion::{Motion, MotionKind};
        let (mut g, a, _) = two_pegs(MotionKind::Spin {
            speed: Value::Constant(0.0),
        });
        let mut above = a;
        for i in 0..6 {
            let next = g.add(
                format!("Tail {i}"),
                NodeKind::Peg(PegParams {
                    x: Value::Constant(10.0),
                    motions: vec![Motion::linked_defaults()[0].clone()],
                    ..PegParams::default()
                }),
            );
            g.connect(above, next, 0);
            above = next;
        }
        let start = std::time::Instant::now();
        for f in 1..=48 {
            x_of(&g, above, f);
        }
        assert!(start.elapsed().as_secs_f32() < 2.0, "{:?}", start.elapsed());
    }

    #[test]
    fn follow_moves_with_a_target_frames_behind() {
        use crate::motion::MotionKind;
        let (mut g, a, b) = two_pegs(MotionKind::Follow {
            target: None,
            amount: Value::Constant(1.0),
            delay: 2,
        });
        assert_eq!(x_of(&g, b, 8), 0.0, "no target: still");
        if let Some(NodeKind::Peg(p)) = g.node_mut(b).map(|n| &mut n.kind) {
            if let MotionKind::Follow { target, .. } = &mut p.motions[0].kind {
                *target = Some(a);
            }
        }
        assert!((x_of(&g, b, 8) - x_of(&g, a, 6)).abs() < 1e-3);
        assert!((x_of(&g, b, 12) - 100.0).abs() < 1e-3);
    }

    #[test]
    fn look_at_faces_the_target_and_never_its_own_child() {
        use crate::motion::MotionKind;
        let (mut g, a, b) = two_pegs(MotionKind::LookAt {
            target: None,
            amount: Value::Constant(1.0),
            facing: 0.0,
        });
        if let Some(NodeKind::Peg(p)) = g.node_mut(a).map(|n| &mut n.kind) {
            p.x = Value::Constant(100.0);
            p.y = Value::Constant(100.0);
        }
        if let Some(NodeKind::Peg(p)) = g.node_mut(b).map(|n| &mut n.kind) {
            if let MotionKind::LookAt { target, .. } = &mut p.motions[0].kind {
                *target = Some(a);
            }
        }
        let t = g.eval_transform(b, 1, 0).unwrap().transform;
        assert!((t.b.atan2(t.a).to_degrees() - 45.0).abs() < 1e-3);
        // Carried by what it looks at: ignored, not an endless loop.
        g.connect(b, a, 0);
        assert!(g.carries(b, a));
        let t = g.eval_transform(b, 1, 0).unwrap().transform;
        assert_eq!(t.b, 0.0);
    }

    /// Scenes saved before motions kept the shake in its own field: it
    /// loads as the first motion, and saves back as one.
    #[test]
    fn an_old_shake_loads_as_a_motion() {
        let old = r#"{"x":{"Constant":0.0},"y":{"Constant":0.0},"rotation":{"Constant":0.0},
            "scale_x":null,"scale_y":null,"pivot":[0.0,0.0],
            "shake":{"style":"Quake","seed":3,"position":[{"Constant":12.0},{"Constant":12.0},{"Constant":0.0}],
            "rotation":{"Constant":1.0},"frequency":0.5,"octaves":1,"multiplier":0.5,"steps":1,
            "pivot":[0.0,0.0],"hold":2,"interpolate":false,"move_amplitude":{"Constant":12.0},
            "axes":[true,true,false],"rotation_amplitude":{"Constant":0.0}},
            "motions":[{"kind":{"type":"Spin","speed":{"Constant":1.0}}}]}"#;
        let peg: PegParams = serde_json::from_str(old).unwrap();
        assert_eq!(peg.motions.len(), 2);
        let crate::motion::MotionKind::Shake(sh) = &peg.motions[0].kind else {
            panic!("{:?}", peg.motions[0]);
        };
        assert_eq!((sh.seed, sh.hold), (3, 2));
        let again: PegParams = serde_json::from_str(&serde_json::to_string(&peg).unwrap()).unwrap();
        assert_eq!(again, peg);
    }

    #[test]
    fn back_to_front_with_peg() {
        let (g, xs, display, _) = scene();
        let items = g.evaluate(display, &xs, 2).unwrap();
        let cols: Vec<_> = items.iter().map(|i| i.column).collect();
        assert_eq!(cols, [Id(2), Id(1)]);
        assert_eq!(items[0].transform.tx, 10.0);
        assert_eq!(items[1].transform, Affine::IDENTITY);
    }

    #[test]
    fn empty_cell_draws_nothing() {
        let (g, xs, display, _) = scene();
        let items = g.evaluate(display, &xs, 3).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].column, Id(1));
    }

    #[test]
    fn hidden_column_draws_nothing() {
        let (g, mut xs, display, _) = scene();
        xs.columns[0].visible = false;
        assert_eq!(g.evaluate(display, &xs, 1).unwrap().len(), 1);
    }

    #[test]
    fn cycle_is_an_error() {
        let (mut g, xs, display, body_peg) = scene();
        g.connect(body_peg, body_peg, 0);
        assert!(matches!(
            g.evaluate(display, &xs, 1),
            Err(EvalError::Cycle(_))
        ));
    }

    #[test]
    fn drawing_bone_guide_uses_rest_pose_and_accounts_for_drawing_peg() {
        let (mut graph, _, _, peg) = scene();
        let drawing = graph
            .links()
            .iter()
            .find(|link| link.from == peg)
            .unwrap()
            .to;
        assert_eq!(graph.drawing_bone_guide(drawing, 2), None);
        let bone = graph.add(
            "Bone",
            NodeKind::Bone(Bone {
                origin: [30.0, 40.0],
                length: 80.0,
                rotation: Value::Constant(90.0),
                ..Bone::default()
            }),
        );
        graph.connect(bone, peg, 0);
        assert_eq!(
            graph.drawing_bone_guide(drawing, 2),
            Some([(20.0, 40.0), (100.0, 40.0)])
        );
    }

    #[test]
    fn a_bone_deforms_multiple_drawings_and_emits_no_artwork_of_its_own() {
        let (mut graph, xs, display, _) = scene();
        let drawings: Vec<_> = graph
            .nodes()
            .filter_map(|(id, node)| matches!(node.kind, NodeKind::Drawing { .. }).then_some(id))
            .collect();
        let skeleton = graph.add(
            "Skeleton",
            NodeKind::Skeleton(PegParams {
                x: Value::Constant(30.0),
                ..PegParams::default()
            }),
        );
        let upper = graph.add(
            "Upper",
            NodeKind::Bone(Bone {
                length: 100.0,
                ..Bone::default()
            }),
        );
        let lower = graph.add(
            "Lower",
            NodeKind::Bone(Bone {
                rotation: Value::Constant(90.0),
                ..Bone::default()
            }),
        );
        assert!(graph.can_connect(skeleton, upper));
        assert!(graph.can_connect(upper, lower));
        assert!(!graph.can_connect(lower, display));
        graph.connect(skeleton, upper, 0);
        graph.connect(upper, lower, 0);
        for id in drawings {
            assert!(graph.can_connect(lower, id));
            graph.connect(lower, id, 0);
        }

        let commands = graph.render_commands(display, &xs, 1).unwrap();
        assert_eq!(commands.len(), 2);
        for command in commands {
            let RenderCommand::Drawing(item) = command else {
                panic!("expected drawing")
            };
            let warp = item.warp.unwrap();
            assert_eq!(warp.bend([50.0, 0.0]), [50.0, 0.0]);
            let near_joint = warp.bend([114.0, 0.0]);
            assert!(near_joint[0] > 100.0 && near_joint[0] < 114.0);
            assert!(near_joint[1] > 0.0 && near_joint[1] < 14.0);
            let tip = warp.bend([160.0, 0.0]);
            assert!((tip[0] - 100.0).abs() < 0.001 && (tip[1] - 60.0).abs() < 0.001);
            assert_eq!(warp.outer().tx, 30.0);
            let raster = warp.raster_transform().unwrap().apply(160.0, 0.0);
            assert!((raster.0 - 130.0).abs() < 0.001 && (raster.1 - 60.0).abs() < 0.001);
        }
        assert!(graph.render_commands(lower, &xs, 1).unwrap().is_empty());
    }

    #[test]
    fn smart_joint_reaches_an_animated_target_and_holds_bone_lengths() {
        use crate::rig::SmartJoint;
        let mut graph = Graph::default();
        let upper = graph.add(
            "Upper",
            NodeKind::Bone(Bone {
                length: 100.0,
                ..Bone::default()
            }),
        );
        let lower = graph.add(
            "Lower",
            NodeKind::Bone(Bone {
                length: 80.0,
                ..Bone::default()
            }),
        );
        graph.connect(upper, lower, 0);
        assert!(graph.can_make_smart(lower));
        let mut x = Value::Constant(100.0);
        x.set_key(1, 100.0);
        x.set_key(3, 140.0);
        let NodeKind::Bone(bone) = &mut graph.node_mut(lower).unwrap().kind else {
            unreachable!()
        };
        bone.smart = Some(SmartJoint {
            target: [x, Value::Constant(60.0)],
            flip: false,
        });
        let branch = graph.add("Branch", NodeKind::Bone(Bone::default()));
        graph.connect(upper, branch, 0);
        assert!(!graph.can_make_smart(branch));
        let below = graph.add("Below", NodeKind::Bone(Bone::default()));
        graph.connect(lower, below, 0);
        assert!(!graph.can_make_smart(below));
        assert!(graph.has_key(lower, 3));

        let pose = graph.bone_pose(lower, 2).unwrap();
        let (x, y) = pose.tip();
        assert!((x - 120.0).abs() < 0.001 && (y - 60.0).abs() < 0.001);
        assert!((pose.posed.tx.hypot(pose.posed.ty) - 100.0).abs() < 0.001);
        assert!(((x - pose.posed.tx).hypot(y - pose.posed.ty) - 80.0).abs() < 0.001);
        let saved = serde_json::to_vec(&graph).unwrap();
        let loaded: Graph = serde_json::from_slice(&saved).unwrap();
        assert_eq!(loaded.bone_pose(lower, 2), Some(pose));
    }

    #[test]
    fn remove_and_restore_keeps_ids() {
        let (mut g, xs, display, body_peg) = scene();
        let (node, links) = g.remove(body_peg).unwrap();
        assert!(g.node(body_peg).is_none());
        g.restore(body_peg, node, &links);
        assert_eq!(g.evaluate(display, &xs, 2).unwrap()[0].transform.tx, 10.0);
    }
    /// A leg: hip -> knee -> ankle -> toe, three bones of 100.
    fn leg() -> (Graph, [NodeId; 3]) {
        let mut graph = Graph::default();
        let skeleton = graph.add("Skeleton", NodeKind::Skeleton(PegParams::default()));
        let mut bones = [NodeId(0); 3];
        let mut up = skeleton;
        for (i, b) in bones.iter_mut().enumerate() {
            *b = graph.add(
                format!("Bone {i}"),
                NodeKind::Bone(Bone {
                    length: 100.0,
                    ..Bone::default()
                }),
            );
            graph.connect(up, *b, 0);
            up = *b;
        }
        (graph, bones)
    }

    fn apply(graph: &mut Graph, changes: &[(NodeId, f32, f32)]) {
        for &(id, rotation, stretch) in changes {
            if let Some(NodeKind::Bone(b)) = graph.node_mut(id).map(|n| &mut n.kind) {
                b.rotation = Value::Constant(rotation);
                b.stretch = Value::Constant(stretch);
            }
        }
    }

    fn near(a: (f32, f32), b: [f32; 2], within: f32) -> bool {
        (a.0 - b[0]).hypot(a.1 - b[1]) <= within
    }

    #[test]
    fn spring_resists_rotation_with_an_anchored_rig() {
        let (mut graph, [hip, _, foot]) = leg();
        let NodeKind::Bone(bone) = &mut graph.node_mut(foot).unwrap().kind else {
            unreachable!()
        };
        bone.anchor = Some(Box::new(crate::rig::Anchor {
            kind: crate::rig::AnchorKind::Locked,
            target: [Value::Constant(230.0), Value::Constant(0.0)],
        }));
        let drag = [80.0, 60.0];
        let loose = graph.solve_rig(hip, drag, 1).unwrap();
        let NodeKind::Bone(bone) = &mut graph.node_mut(hip).unwrap().kind else {
            unreachable!()
        };
        bone.spring_stiffness = 1.0;
        let stiff = graph.solve_rig(hip, drag, 1).unwrap();
        apply(&mut graph, &stiff.changes);
        let stiff_tip = graph.bone_pose(hip, 1).unwrap().tip();
        assert!(stiff_tip.1.abs() < 15.0, "{stiff_tip:?}");
        assert!(near(
            graph.bone_pose(foot, 1).unwrap().tip(),
            [230.0, 0.0],
            0.04
        ));
        apply(&mut graph, &loose.changes);
        assert!(near(graph.bone_pose(hip, 1).unwrap().tip(), drag, 0.04));
    }

    #[test]
    fn smart_rigs_solve_around_locked_anchors() {
        let (mut graph, [hip, knee, foot]) = leg();
        // No anchors: posing stays bone by bone.
        assert!(graph.solve_rig(knee, [150.0, 80.0], 1).is_none());
        // The foot's tip locked a little in from where it is.
        if let Some(NodeKind::Bone(b)) = graph.node_mut(foot).map(|n| &mut n.kind) {
            b.anchor = Some(Box::new(crate::rig::Anchor {
                kind: crate::rig::AnchorKind::Locked,
                target: [Value::Constant(280.0), Value::Constant(0.0)],
            }));
        }
        // Drag the knee in (the leg bends): it gets there, the foot stays
        // planted (the foot bone is 100 long, as far as the anchor is from
        // the knee), the hip stays.
        let changes = graph.solve_rig(knee, [180.0, 0.0], 1).unwrap();
        apply(&mut graph, &changes.changes);
        let pose = |id| graph.bone_pose(id, 1).unwrap();
        assert!(
            near(pose(knee).tip(), [180.0, 0.0], 0.5),
            "{:?}",
            pose(knee).tip()
        );
        assert!(
            near(pose(foot).tip(), [280.0, 0.0], 0.5),
            "{:?}",
            pose(foot).tip()
        );
        assert!(near(pose(hip).posed.apply(0.0, 0.0), [0.0, 0.0], 1e-3));
        // Bones keep their length (rigid).
        let len = |id| {
            let p = pose(id);
            let (a, b) = (p.posed.apply(0.0, 0.0), p.tip());
            (b.0 - a.0).hypot(b.1 - a.1)
        };
        assert!((len(hip) - 100.0).abs() < 0.5 && (len(knee) - 100.0).abs() < 0.5);
    }

    #[test]
    fn translating_body_stops_at_reach_without_moving_the_pin() {
        let (mut graph, [hip, _, foot]) = leg();
        let node = graph.node_mut(foot).unwrap();
        let NodeKind::Bone(bone) = &mut node.kind else {
            unreachable!()
        };
        bone.anchor = Some(Box::new(crate::rig::Anchor {
            kind: crate::rig::AnchorKind::Locked,
            target: [Value::Constant(300.0), Value::Constant(0.0)],
        }));
        let root = graph.rig_root(hip);
        let stopped = graph.solve_rig_translation(root, [-80.0, 0.0], 1).unwrap();
        assert!(stopped.translation[0].abs() < 0.02);
        let allowed = graph.solve_rig_translation(root, [70.0, 0.0], 1).unwrap();
        assert_eq!(allowed.translation, [70.0, 0.0]);
        apply(&mut graph, &allowed.changes);
        let (x, y) = graph.bone_pose(foot, 1).unwrap().tip();
        assert!(near((x + allowed.translation[0], y), [300.0, 0.0], 0.04));
    }

    #[test]
    fn flipping_an_anchored_bend_keeps_its_tip_planted() {
        let (mut graph, [upper, lower, _]) = leg();
        let NodeKind::Bone(upper_bone) = &mut graph.node_mut(upper).unwrap().kind else {
            unreachable!()
        };
        upper_bone.rotation = Value::Constant(45.0);
        let NodeKind::Bone(lower_bone) = &mut graph.node_mut(lower).unwrap().kind else {
            unreachable!()
        };
        lower_bone.rotation = Value::Constant(-90.0);
        let tip = graph.bone_pose(lower, 1).unwrap().tip();
        let NodeKind::Bone(lower_bone) = &mut graph.node_mut(lower).unwrap().kind else {
            unreachable!()
        };
        lower_bone.anchor = Some(Box::new(crate::rig::Anchor {
            kind: crate::rig::AnchorKind::Locked,
            target: [Value::Constant(tip.0), Value::Constant(tip.1)],
        }));
        let result = graph.flip_anchored_bend(lower, 1).unwrap();
        assert!(result.feasible);
        apply(&mut graph, &result.changes);
        assert!(near(
            graph.bone_pose(lower, 1).unwrap().tip(),
            [tip.0, tip.1],
            0.04
        ));
        assert!(graph.bone_pose(upper, 1).unwrap().tip().1 < -60.0);
    }

    #[test]
    fn dragging_a_joint_respects_both_branches_of_a_rig() {
        let (mut graph, [_, knee, foot]) = leg();
        let branch = graph.add(
            "Second foot",
            NodeKind::Bone(Bone {
                length: 100.0,
                rest_angle: 90.0,
                anchor: Some(Box::new(crate::rig::Anchor {
                    kind: crate::rig::AnchorKind::Locked,
                    target: [Value::Constant(200.0), Value::Constant(100.0)],
                })),
                ..Bone::default()
            }),
        );
        graph.connect(knee, branch, 0);
        let NodeKind::Bone(bone) = &mut graph.node_mut(foot).unwrap().kind else {
            unreachable!()
        };
        bone.anchor = Some(Box::new(crate::rig::Anchor {
            kind: crate::rig::AnchorKind::Locked,
            target: [Value::Constant(300.0), Value::Constant(0.0)],
        }));
        let result = graph.solve_rig(knee, [275.0, 50.0], 1).unwrap();
        apply(&mut graph, &result.changes);
        assert!(near(
            graph.bone_pose(foot, 1).unwrap().tip(),
            [300.0, 0.0],
            0.04
        ));
        assert!(near(
            graph.bone_pose(branch, 1).unwrap().tip(),
            [200.0, 100.0],
            0.04
        ));
    }

    #[test]
    fn aim_target_moves_an_upstream_joint_when_it_can_reach() {
        let (mut graph, [hip, _, foot]) = leg();
        let NodeKind::Bone(bone) = &mut graph.node_mut(foot).unwrap().kind else {
            unreachable!()
        };
        bone.anchor = Some(Box::new(crate::rig::Anchor {
            kind: crate::rig::AnchorKind::Aim,
            target: [Value::Constant(300.0), Value::Constant(0.0)],
        }));
        let result = graph.solve_rig(foot, [150.0, 150.0], 1).unwrap();
        assert_eq!(result.target, Some([150.0, 150.0]));
        apply(&mut graph, &result.changes);
        assert!(near(
            graph.bone_pose(foot, 1).unwrap().tip(),
            [150.0, 150.0],
            0.06
        ));
        assert!(!near(
            graph.bone_pose(hip, 1).unwrap().tip(),
            [100.0, 0.0],
            0.5
        ));
    }

    #[test]
    fn stretchy_bones_reach_and_aim_anchors_aim() {
        let (mut graph, [hip, knee, foot]) = leg();
        for id in [hip, knee] {
            if let Some(NodeKind::Bone(b)) = graph.node_mut(id).map(|n| &mut n.kind) {
                b.stretch_mode = crate::rig::Stretch::Simple;
                b.stretch_limits = Some([0.5, 1.5]);
            }
        }
        // The foot aims straight down.
        if let Some(NodeKind::Bone(b)) = graph.node_mut(foot).map(|n| &mut n.kind) {
            b.anchor = Some(Box::new(crate::rig::Anchor {
                kind: crate::rig::AnchorKind::Aim,
                target: [Value::Constant(250.0), Value::Constant(1000.0)],
            }));
        }
        // Pull the knee out of rigid reach (250 > 200): the bones stretch.
        let changes = graph.solve_rig(knee, [250.0, 0.0], 1).unwrap();
        apply(&mut graph, &changes.changes);
        let pose = |id| graph.bone_pose(id, 1).unwrap();
        assert!(
            near(pose(knee).tip(), [250.0, 0.0], 0.5),
            "{:?}",
            pose(knee).tip()
        );
        let (a, b) = (pose(foot).posed.apply(0.0, 0.0), pose(foot).tip());
        assert!(
            (b.0 - a.0).abs() < 1.0 && b.1 > a.1 + 90.0,
            "the foot points down"
        );
    }
}
