//! Shake on a peg: random motion added on top of the peg's own, for camera
//! shake, impacts and jitter. One section on the Peg covers both of
//! Harmony 27.1's shaking nodes, with their settings as their Layer
//! Properties pages name them:
//!
//! - **Shake**: smooth vibrations, `frequency` per frame, with finer
//!   `octaves` on top, held for `steps` frames.
//! - **Quake**: a new random position every `hold` frames, jumping or
//!   gliding (`interpolate`) between them.
//!
//! The shake is applied where the graph evaluates the peg, after its own
//! transform and any chart it follows, so tools that edit the peg's keys
//! never see it (a shake is never baked into a key).

use crate::anim::Value;
use crate::math::Affine;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShakeStyle {
    #[default]
    Shake,
    Quake,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shake {
    pub style: ShakeStyle,
    pub seed: u32,
    /// Shake: the most it moves left or right, up or down, and nearer or
    /// farther, in stage pixels; and the most it turns, in degrees. Keys
    /// on these start and stop the shake.
    pub position: [Value; 3],
    pub rotation: Value,
    /// Shake: vibrations per frame, 0 to 1 (1: a new one every frame).
    pub frequency: f32,
    /// Shake: layers of smaller vibrations on top.
    pub octaves: u32,
    /// Shake: how strong each smaller layer is next to the one above.
    pub multiplier: f32,
    /// Shake: frames each position holds (2 for animation on twos).
    pub steps: u32,
    /// Where it turns around, from the peg's pivot.
    pub pivot: [f32; 2],
    /// Quake: frames each position holds.
    pub hold: u32,
    /// Quake: glide to the next position instead of jumping.
    pub interpolate: bool,
    /// Quake: the most it moves, on the axes that are on.
    pub move_amplitude: Value,
    pub axes: [bool; 3],
    pub rotation_amplitude: Value,
}

impl Default for Shake {
    fn default() -> Self {
        Shake {
            style: ShakeStyle::Shake,
            seed: 0,
            position: [
                Value::Constant(12.0),
                Value::Constant(12.0),
                Value::Constant(0.0),
            ],
            rotation: Value::Constant(1.0),
            frequency: 0.5,
            octaves: 1,
            multiplier: 0.5,
            steps: 1,
            pivot: [0.0, 0.0],
            hold: 1,
            interpolate: false,
            move_amplitude: Value::Constant(12.0),
            axes: [true, true, false],
            rotation_amplitude: Value::Constant(0.0),
        }
    }
}

/// A stable value in -1..1 for integer time `i` on channel `ch`.
fn random(seed: u32, ch: u32, i: i64) -> f32 {
    let mut h = (i as u64 as u32)
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add((i >> 32) as u32)
        ^ seed.wrapping_mul(0x85eb_ca6b)
        ^ ch.wrapping_mul(0xc2b2_ae35);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    h as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// Smooth noise through a random value at each whole `t`.
fn smooth(seed: u32, ch: u32, t: f32) -> f32 {
    let i = t.floor();
    let f = t - i;
    let s = f * f * (3.0 - 2.0 * f);
    let i = i as i64;
    let (a, b) = (random(seed, ch, i), random(seed, ch, i + 1));
    a + (b - a) * s
}

impl Shake {
    /// How far it has moved (x, y, depth) and turned (degrees) on `frame`.
    pub fn offset(&self, frame: u32) -> ([f32; 3], f32) {
        // Channels 0-2 move, 3 turns.
        let wobble: [f32; 4] = match self.style {
            ShakeStyle::Shake => {
                let steps = self.steps.max(1);
                let t = (frame / steps * steps) as f32 * self.frequency.clamp(0.0, 1.0);
                std::array::from_fn(|ch| {
                    let (mut sum, mut amp, mut norm, mut freq) = (0.0, 1.0, 0.0, 1.0);
                    for octave in 0..=self.octaves.min(8) {
                        // Each octave reads other random values, so the
                        // layers don't line up.
                        sum += amp * smooth(self.seed, ch as u32 * 16 + octave, t * freq);
                        norm += amp;
                        amp *= self.multiplier.clamp(0.0, 1.0);
                        freq *= 2.0;
                    }
                    sum / norm.max(1e-6)
                })
            }
            ShakeStyle::Quake => {
                let hold = self.hold.max(1);
                let i = i64::from(frame / hold);
                let f = (frame % hold) as f32 / hold as f32;
                std::array::from_fn(|ch| {
                    let a = random(self.seed, ch as u32, i);
                    if self.interpolate {
                        let b = random(self.seed, ch as u32, i + 1);
                        let s = f * f * (3.0 - 2.0 * f);
                        a + (b - a) * s
                    } else {
                        a
                    }
                })
            }
        };
        match self.style {
            ShakeStyle::Shake => (
                std::array::from_fn(|k| wobble[k] * self.position[k].at(frame)),
                wobble[3] * self.rotation.at(frame),
            ),
            ShakeStyle::Quake => {
                let amp = self.move_amplitude.at(frame);
                (
                    std::array::from_fn(|k| if self.axes[k] { wobble[k] * amp } else { 0.0 }),
                    wobble[3] * self.rotation_amplitude.at(frame),
                )
            }
        }
    }

    /// The shake as a move in the peg's parent space: a turn around
    /// `pivot` (where the peg's pivot is, in that space), then a move.
    /// Also the depth change.
    pub fn transform(&self, frame: u32, pivot: (f32, f32)) -> (Affine, f32) {
        let ([dx, dy, dz], turn) = self.offset(frame);
        let (px, py) = (pivot.0 + self.pivot[0], pivot.1 + self.pivot[1]);
        let t = Affine::translate(dx, dy)
            .compose(Affine::translate(px, py))
            .compose(Affine::rotate_deg(turn))
            .compose(Affine::translate(-px, -py));
        (t, dz)
    }

    /// Does any animated setting have a key on `frame`?
    pub fn has_key(&self, frame: u32) -> bool {
        self.position
            .iter()
            .chain([
                &self.rotation,
                &self.move_amplitude,
                &self.rotation_amplitude,
            ])
            .any(|v| v.has_key(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shake_stays_within_its_amplitude_and_moves() {
        let s = Shake::default();
        let mut seen = std::collections::HashSet::new();
        for f in 0..48 {
            let ([x, y, _], r) = s.offset(f);
            assert!(x.abs() <= 12.0 && y.abs() <= 12.0 && r.abs() <= 1.0);
            seen.insert((x * 100.0) as i32);
        }
        assert!(seen.len() > 10);
    }

    #[test]
    fn steps_hold_each_position() {
        let s = Shake {
            steps: 2,
            ..Shake::default()
        };
        assert_eq!(s.offset(4), s.offset(5));
        assert_ne!(s.offset(5), s.offset(6));
    }

    #[test]
    fn quake_holds_and_respects_its_axes() {
        let s = Shake {
            style: ShakeStyle::Quake,
            hold: 3,
            ..Shake::default()
        };
        assert_eq!(s.offset(3), s.offset(5));
        let ([_, _, z], _) = s.offset(7);
        assert_eq!(z, 0.0);
    }

    #[test]
    fn zero_amplitude_is_still() {
        let s = Shake {
            position: std::array::from_fn(|_| Value::Constant(0.0)),
            rotation: Value::Constant(0.0),
            ..Shake::default()
        };
        assert_eq!(s.offset(9), ([0.0; 3], 0.0));
    }
}
