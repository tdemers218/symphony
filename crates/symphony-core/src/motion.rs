//! Motions on a peg: movement the peg makes by itself, on top of its keys
//! and any Smart Chart it follows. A peg holds a list of them; each has
//! settings that can be keyed like the peg's own (key an amplitude to 0 to
//! start or stop one). Shake (shake.rs) is the oldest of them and stays
//! where it was in the file, so older scenes load unchanged.
//!
//! Like Shake, motions are applied where the graph evaluates the peg, so
//! tools that edit the peg's keys never see them; **Bake** turns them into
//! plain keys.
//!
//! Each motion gives an [`Offset`]: a move and a turn in the peg's parent
//! space, around the peg's pivot, and a scale in the peg's own space, also
//! around its pivot. That is exactly what changing the peg's own X, Y,
//! Rotation and Scale would do, so a baked motion matches the live one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::anim::Value;
use crate::graph::{CodeNode, NodeId};
use crate::math::Affine;
use serde::{Deserialize, Serialize};

/// One motion on a peg.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    /// Off: kept with its settings, but still.
    #[serde(default = "crate::chart::yes")]
    pub on: bool,
    pub kind: MotionKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum MotionKind {
    /// Random motion: camera shake, impacts, jitter (Harmony's Shake and
    /// Quake, see shake.rs). Boxed: it has many settings.
    Shake(Box<crate::shake::Shake>),
    /// Goes round an ellipse centred on where the peg is.
    Orbit {
        /// Half the ellipse's width and height, in stage pixels.
        radius: [Value; 2],
        /// Frames for one turn; negative turns the other way.
        period: f32,
        /// Frames to shift the cycle by, so copies don't move together.
        offset: f32,
        /// Turn to face along the path.
        turn: bool,
    },
    /// Hops up and lands again, over and over, squashing as it lands.
    Bounce {
        /// How high each hop goes, in stage pixels.
        height: Value,
        /// Frames from one landing to the next.
        period: f32,
        offset: f32,
        /// How much it squashes on landing, 0 to 1.
        squash: Value,
    },
    /// Swings back and forth around the pivot.
    Pendulum {
        /// The widest swing either way, in degrees.
        angle: Value,
        /// Frames for a swing there and back.
        period: f32,
        offset: f32,
    },
    /// Turns steadily around the pivot.
    Spin {
        /// Degrees per frame; negative turns the other way.
        speed: Value,
    },
    /// Lags behind when it's moved (by its keys or what carries it), then
    /// catches up and overshoots: follow-through for hair, tails, antennae.
    Spring {
        /// How hard it pulls back, 0 to 1: low is loose and slow.
        stiffness: f32,
        /// How fast the wobble dies away, 0 to 1.
        damping: f32,
    },
    /// Moves along with another peg, as if carried by it too, keeping its
    /// distance from frame 1; optionally some frames behind it.
    Follow {
        target: Option<NodeId>,
        /// 0: stays put; 1: moves as far as the target does.
        amount: Value,
        /// Frames behind the target.
        delay: u32,
    },
    /// Movement written in code (symphony_code's motion functions), with
    /// settings set and keyed like a code node's.
    Code(Box<CodeNode>),
    /// Turns to face another peg's pivot.
    LookAt {
        target: Option<NodeId>,
        /// 0: its own angle; 1: faces the target exactly.
        amount: Value,
        /// Which way the artwork faces when not turned, in degrees: 0
        /// right, 90 down, -90 up, 180 left.
        facing: f32,
    },
}

/// What the motions add on one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    /// A move in the parent's space: x, y and depth.
    pub position: [f32; 3],
    /// A turn around the pivot, in degrees.
    pub angle: f32,
    /// A scale around the pivot, in the peg's own space.
    pub scale: [f32; 2],
}

impl Default for Offset {
    fn default() -> Self {
        Offset {
            position: [0.0; 3],
            angle: 0.0,
            scale: [1.0; 2],
        }
    }
}

impl Offset {
    pub fn add(&mut self, other: Offset) {
        for (a, b) in self.position.iter_mut().zip(other.position) {
            *a += b;
        }
        self.angle += other.angle;
        self.scale[0] *= other.scale[0];
        self.scale[1] *= other.scale[1];
    }

    /// The offset around a peg placed by `placed` with its pivot at
    /// `pivot` (in its own space): what goes before the placement (a move
    /// and a turn in the parent's space), what goes after it (a scale in
    /// the peg's space), and the depth change.
    pub fn around(&self, placed: Affine, pivot: (f32, f32)) -> (Affine, Affine, f32) {
        let (px, py) = placed.apply(pivot.0, pivot.1);
        let before = Affine::translate(self.position[0], self.position[1])
            .compose(Affine::translate(px, py))
            .compose(Affine::rotate_deg(self.angle))
            .compose(Affine::translate(-px, -py));
        let after = Affine::translate(pivot.0, pivot.1)
            .compose(Affine::scale(self.scale[0], self.scale[1]))
            .compose(Affine::translate(-pivot.0, -pivot.1));
        (before, after, self.position[2])
    }
}

/// Where in a cycle of `period` frames `frame` falls, 0 to 1. A period of
/// 0 stands still at the start.
fn cycle(frame: u32, period: f32, offset: f32) -> f32 {
    if period.abs() < 1e-3 || !period.is_finite() {
        return 0.0;
    }
    ((frame as f32 + offset) / period).rem_euclid(1.0)
}

impl Motion {
    pub fn new(kind: MotionKind) -> Self {
        Motion { on: true, kind }
    }

    /// The built-in motions with settings that show off what each does.
    pub fn defaults() -> [Motion; 5] {
        [
            Motion::new(MotionKind::Shake(Box::default())),
            Motion::new(MotionKind::Orbit {
                radius: [Value::Constant(40.0), Value::Constant(20.0)],
                period: 48.0,
                offset: 0.0,
                turn: false,
            }),
            Motion::new(MotionKind::Bounce {
                height: Value::Constant(60.0),
                period: 16.0,
                offset: 0.0,
                squash: Value::Constant(0.3),
            }),
            Motion::new(MotionKind::Pendulum {
                angle: Value::Constant(20.0),
                period: 36.0,
                offset: 0.0,
            }),
            Motion::new(MotionKind::Spin {
                speed: Value::Constant(5.0),
            }),
        ]
    }

    /// The motions that react to the scene, for **Add motion**: they
    /// need the graph (see `Graph::linked_motion`).
    pub fn linked_defaults() -> [Motion; 3] {
        [
            Motion::new(MotionKind::Spring {
                stiffness: 0.2,
                damping: 0.25,
            }),
            Motion::new(MotionKind::Follow {
                target: None,
                amount: Value::Constant(1.0),
                delay: 0,
            }),
            Motion::new(MotionKind::LookAt {
                target: None,
                amount: Value::Constant(1.0),
                facing: 0.0,
            }),
        ]
    }

    /// A Code motion that starts from the template.
    pub fn code() -> Motion {
        Motion::new(MotionKind::Code(Box::new(CodeNode {
            source: symphony_code::MOTION_TEMPLATE.to_owned(),
            ..CodeNode::default()
        })))
    }

    /// The motion's name, as menus show it.
    pub fn name(&self) -> &'static str {
        match self.kind {
            MotionKind::Shake(_) => "Shake",
            MotionKind::Orbit { .. } => "Orbit",
            MotionKind::Bounce { .. } => "Bounce",
            MotionKind::Pendulum { .. } => "Pendulum",
            MotionKind::Spin { .. } => "Spin",
            MotionKind::Spring { .. } => "Spring",
            MotionKind::Follow { .. } => "Follow",
            MotionKind::LookAt { .. } => "Look at",
            MotionKind::Code(_) => "Code",
        }
    }

    /// Does it depend on the rest of the scene (computed by the graph)?
    pub fn is_linked(&self) -> bool {
        matches!(
            self.kind,
            MotionKind::Spring { .. } | MotionKind::Follow { .. } | MotionKind::LookAt { .. }
        )
    }

    /// What it adds on `frame`, for the motions that need nothing else
    /// (linked ones give nothing here).
    pub fn offset(&self, frame: u32) -> Offset {
        let mut out = Offset::default();
        if !self.on {
            return out;
        }
        match &self.kind {
            MotionKind::Shake(shake) => {
                let ([dx, dy, dz], turn) = shake.offset(frame);
                // It turns around its own pivot offset `o` from the peg's:
                // the same as turning around the peg's pivot and moving by
                // o - R·o.
                let [ox, oy] = shake.pivot;
                let (sin, cos) = turn.to_radians().sin_cos();
                out.position = [
                    dx + ox - (cos * ox - sin * oy),
                    dy + oy - (sin * ox + cos * oy),
                    dz,
                ];
                out.angle = turn;
            }
            MotionKind::Orbit {
                radius,
                period,
                offset,
                turn,
            } => {
                let a = cycle(frame, *period, *offset) * std::f32::consts::TAU;
                let (rx, ry) = (radius[0].at(frame), radius[1].at(frame));
                out.position[0] = rx * a.cos();
                out.position[1] = ry * a.sin();
                if *turn {
                    // Along the path: the direction it's moving in.
                    let sign = period.signum();
                    let (dx, dy) = (-rx * a.sin() * sign, ry * a.cos() * sign);
                    if dx != 0.0 || dy != 0.0 {
                        out.angle = dy.atan2(dx).to_degrees();
                    }
                }
            }
            MotionKind::Bounce {
                height,
                period,
                offset,
                squash,
            } => {
                let u = cycle(frame, *period, *offset);
                // A thrown ball's arc: 0 on landing, 1 at the top.
                let up = 4.0 * u * (1.0 - u);
                out.position[1] = -height.at(frame) * up;
                // Flattens only around the landing, keeping its volume.
                let contact = (1.0 - up).powi(8);
                let q = squash.at(frame).clamp(0.0, 0.9) * contact;
                out.scale = [1.0 + q * 0.5, 1.0 - q];
            }
            MotionKind::Pendulum {
                angle,
                period,
                offset,
            } => {
                let a = cycle(frame, *period, *offset) * std::f32::consts::TAU;
                out.angle = angle.at(frame) * a.sin();
            }
            MotionKind::Spin { speed } => {
                out.angle = match speed {
                    Value::Constant(v) => v * frame as f32,
                    // Each frame turns by that frame's speed, so easing
                    // the speed eases the spin instead of jumping.
                    keys => (0..frame).map(|f| keys.at(f)).sum(),
                } % 360.0;
            }
            MotionKind::Code(code) => {
                if let Ok(p) = compiled(&code.source) {
                    let values = p.uniform_values(&|name| code.value_at(name, frame));
                    // The graph doesn't know the scene's frame rate:
                    // `time` counts at 24 (the guide says so).
                    let m = p.run_motion(&values, frame as f32, 24.0);
                    out.position = [m.position[0], m.position[1], m.depth];
                    out.angle = m.angle;
                    out.scale = m.scale;
                }
            }
            MotionKind::Spring { .. } | MotionKind::Follow { .. } | MotionKind::LookAt { .. } => {}
        }
        out
    }

    /// Does any animated setting have a key on `frame`?
    pub fn has_key(&self, frame: u32) -> bool {
        self.values().iter().any(|v| v.has_key(frame))
    }

    /// The settings that can be keyed.
    pub fn values(&self) -> Vec<&Value> {
        match &self.kind {
            MotionKind::Shake(s) => s
                .position
                .iter()
                .chain([&s.rotation, &s.move_amplitude, &s.rotation_amplitude])
                .collect(),
            MotionKind::Orbit { radius, .. } => radius.iter().collect(),
            MotionKind::Bounce { height, squash, .. } => vec![height, squash],
            MotionKind::Pendulum { angle, .. } => vec![angle],
            MotionKind::Spin { speed } => vec![speed],
            MotionKind::Spring { .. } => Vec::new(),
            MotionKind::Follow { amount, .. } | MotionKind::LookAt { amount, .. } => vec![amount],
            MotionKind::Code(code) => code.keys.values().flatten().collect(),
        }
    }
}

/// A motion's code, compiled once and kept: motions run every frame.
pub type Compiled = Result<Arc<symphony_code::Program>, symphony_code::Error>;

pub fn compiled(source: &str) -> Compiled {
    static CACHE: OnceLock<Mutex<HashMap<String, Compiled>>> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(found) = cache.get(source) {
        return found.clone();
    }
    if cache.len() > 64 {
        cache.clear();
    }
    let result = symphony_code::compile_motion(source).map(Arc::new);
    cache.insert(source.to_owned(), result.clone());
    result
}

/// Frames a spring replays to know where it is, from rest: each frame is
/// worked out on its own, so it looks the same however it's reached.
pub const SPRING_FRAMES: u32 = 72;

/// One step of a spring chasing `target`: where it is and how fast it's
/// going, a frame later. Semi-implicit, so it stays stable for any
/// setting in range.
pub fn spring_step(
    at: [f32; 2],
    speed: [f32; 2],
    target: [f32; 2],
    stiffness: f32,
    damping: f32,
) -> ([f32; 2], [f32; 2]) {
    let k = stiffness.clamp(0.01, 1.0);
    // Full damping would stop it dead: keep a little give.
    let c = damping.clamp(0.0, 0.95);
    let mut v = speed;
    let mut p = at;
    for i in 0..2 {
        v[i] = (v[i] + k * (target[i] - p[i])) * (1.0 - c);
        p[i] += v[i];
    }
    (p, v)
}

/// All of a peg's motions on `frame`, added up.
pub fn total(motions: &[Motion], frame: u32) -> Offset {
    let mut out = Offset::default();
    for m in motions {
        out.add(m.offset(frame));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The built-in motions after Shake: 0 Orbit, 1 Bounce, 2 Pendulum,
    /// 3 Spin.
    fn kind(i: usize) -> Motion {
        Motion::defaults()[i + 1].clone()
    }

    #[test]
    fn a_shake_turns_around_its_own_pivot_offset() {
        let mut shake = crate::shake::Shake {
            position: std::array::from_fn(|_| Value::Constant(0.0)),
            rotation: Value::Constant(30.0),
            pivot: [50.0, 0.0],
            ..crate::shake::Shake::default()
        };
        shake.seed = 7;
        let m = Motion::new(MotionKind::Shake(Box::new(shake.clone())));
        let placed = Affine::translate(10.0, 20.0);
        for f in 0..12 {
            let (before, after, _) = m.offset(f).around(placed, (0.0, 0.0));
            let (want, _) = shake.transform(f, (10.0, 20.0));
            let got = before.compose(placed).compose(after);
            let want = want.compose(placed);
            for (x, y) in [(0.0, 0.0), (80.0, -30.0)] {
                let (a, b) = (got.apply(x, y), want.apply(x, y));
                assert!(
                    (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3,
                    "frame {f}"
                );
            }
        }
    }

    #[test]
    fn orbit_goes_round_and_comes_back() {
        let m = kind(0);
        let start = m.offset(0).position;
        assert!((start[0] - 40.0).abs() < 1e-3 && start[1].abs() < 1e-3);
        let quarter = m.offset(12).position;
        assert!(quarter[0].abs() < 1e-3 && (quarter[1] - 20.0).abs() < 1e-3);
        assert_eq!(m.offset(48), m.offset(0));
    }

    #[test]
    fn orbit_can_face_along_its_path() {
        let mut m = kind(0);
        if let MotionKind::Orbit { turn, radius, .. } = &mut m.kind {
            *turn = true;
            *radius = [Value::Constant(10.0), Value::Constant(10.0)];
        }
        // At the start it's on the right, moving down (y down): 90°.
        assert!((m.offset(0).angle - 90.0).abs() < 1e-3);
    }

    #[test]
    fn bounce_lands_squashed_and_peaks_round() {
        let m = kind(1);
        let land = m.offset(0);
        assert_eq!(land.position[1], 0.0);
        assert!(land.scale[1] < 0.8 && land.scale[0] > 1.1);
        let top = m.offset(8);
        assert!((top.position[1] + 60.0).abs() < 1e-3, "up is -y");
        assert_eq!(top.scale, [1.0, 1.0]);
        assert_eq!(m.offset(16), land);
    }

    #[test]
    fn pendulum_swings_both_ways_within_its_angle() {
        let m = kind(2);
        let angles: Vec<f32> = (0..36).map(|f| m.offset(f).angle).collect();
        let (lo, hi) = angles
            .iter()
            .fold((0.0f32, 0.0f32), |(lo, hi), a| (lo.min(*a), hi.max(*a)));
        assert!((hi - 20.0).abs() < 0.1 && (lo + 20.0).abs() < 0.1);
    }

    #[test]
    fn spin_eases_with_keyed_speed() {
        let steady = kind(3);
        assert_eq!(steady.offset(10).angle, 50.0);
        let mut speed = Value::Constant(0.0);
        speed.set_key(0, 0.0);
        speed.set_key(10, 10.0);
        let eased = Motion::new(MotionKind::Spin { speed });
        // 0 + 1 + … + 9 degrees by frame 10, then 10 a frame.
        assert_eq!(eased.offset(10).angle, 45.0);
        assert_eq!(eased.offset(11).angle, 55.0);
    }

    #[test]
    fn a_spring_lags_overshoots_and_settles() {
        let (mut p, mut v) = ([0.0, 0.0], [0.0, 0.0]);
        let mut past = false;
        let mut lagged = false;
        for f in 0..120 {
            (p, v) = spring_step(p, v, [100.0, 0.0], 0.2, 0.25);
            lagged |= f == 0 && p[0] < 100.0;
            past |= p[0] > 100.0;
        }
        assert!(lagged && past, "lags, then overshoots");
        assert!((p[0] - 100.0).abs() < 0.01, "settles: {p:?}");
    }

    #[test]
    fn a_code_motion_matches_its_built_in_twin() {
        let pendulum = kind(2);
        let code = Motion::new(MotionKind::Code(Box::new(CodeNode {
            source: "uniform float swing = 20.0; // 0..90
                     uniform float period = 36.0; // 4..240
                     float angle() { return swing * sin(frame / period * 6.2831853); }"
                .into(),
            ..CodeNode::default()
        })));
        for f in 0..40 {
            let (a, b) = (pendulum.offset(f).angle, code.offset(f).angle);
            assert!((a - b).abs() < 1e-3, "frame {f}: {a} vs {b}");
        }
        // A keyed setting animates it.
        let mut keyed = code.clone();
        if let MotionKind::Code(c) = &mut keyed.kind {
            c.set("swing", [0.0; 4], 9, true);
        }
        assert!(keyed.has_key(9));
        assert_eq!(keyed.offset(9).angle, 0.0);
        // Code with a mistake stands still.
        let broken = Motion::new(MotionKind::Code(Box::new(CodeNode {
            source: "float angle() { return nope; }".into(),
            ..CodeNode::default()
        })));
        assert_eq!(broken.offset(5), Offset::default());
    }

    #[test]
    fn an_off_motion_is_still() {
        let mut m = kind(1);
        m.on = false;
        assert_eq!(m.offset(5), Offset::default());
    }

    #[test]
    fn offsets_sit_around_the_pivot() {
        let o = Offset {
            angle: 90.0,
            scale: [2.0, 1.0],
            ..Offset::default()
        };
        let placed = Affine::translate(100.0, 0.0);
        let (before, after, _) = o.around(placed, (10.0, 0.0));
        let m = before.compose(placed).compose(after);
        // The pivot stays put.
        let (x, y) = m.apply(10.0, 0.0);
        assert!((x - 110.0).abs() < 1e-3 && y.abs() < 1e-3);
        // A point 1 to the right of it doubles, then turns to below it.
        let (x, y) = m.apply(11.0, 0.0);
        assert!((x - 110.0).abs() < 1e-3 && (y - 2.0).abs() < 1e-3);
    }
}
