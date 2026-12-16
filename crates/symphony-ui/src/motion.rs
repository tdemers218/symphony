//! Symphony's motion vocabulary (DESIGN §9): one named motion per kind of
//! action, used everywhere, so the same action always moves the same way.
//!
//! Things that move or change size ride springs, as on iOS: a spring keeps
//! its speed when its target changes mid-flight (drag a panel back across a
//! breakpoint and the layout turns round smoothly instead of stopping dead
//! and starting again), and it eases in to rest without a fixed end time.
//! Fades stay on short timed curves, since opacity has nothing to carry.
//!
//! | Motion    | For                                          | How                          |
//! |-----------|----------------------------------------------|------------------------------|
//! | `Appear`  | something opening (a fade): popups, hints    | 140 ms ease-out cubic        |
//! | `Dismiss` | something closing                            | 110 ms ease-in quad          |
//! | `Expand`  | something growing or shrinking: lists, sizes | spring, no bounce            |
//! | `Select`  | a selection or state changing: tabs, toggles | snappy spring, barely a bounce |
//! | `Settle`  | something landing in place: drops, snaps     | spring with a small overshoot |
//! | `Reflow`  | a layout rearranging for its room            | smooth spring, no bounce     |
//!
//! Each spring moves 90% of the way within about 240 ms (D9.1) and comes
//! to rest gently after. With interface animations off (or the OS "reduce
//! motion" setting) every motion finishes at once. Motion never delays
//! input (D9.2): values move towards where they're going, and input acts
//! on the final state.

use egui::{self, Id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Appear,
    Dismiss,
    Expand,
    Select,
    Settle,
    /// A layout rearranging for the room it has (a label moving above its
    /// control, columns stacking): a critically damped spring, quick to
    /// leave and gentle to arrive, as iOS moves layouts. No overshoot, so
    /// text never wobbles.
    Reflow,
}

/// A spring: how fast it swings (`omega`, radians per second) and how
/// much it's held back (`damping`: 1 never overshoots, lower bounces).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub omega: f32,
    pub damping: f32,
}

impl Spring {
    /// Offset from the target and velocity, `t` seconds after starting
    /// `x0` away moving at `v0` (a damped harmonic oscillator, solved
    /// exactly, so it's the same at any frame rate).
    pub fn step(self, x0: f32, v0: f32, t: f32) -> (f32, f32) {
        let (w, z) = (self.omega, self.damping);
        if z >= 1.0 {
            // Critically damped (over-damping is treated the same).
            let b = v0 + w * x0;
            let e = (-w * t).exp();
            let x = (x0 + b * t) * e;
            let v = (b - w * (x0 + b * t)) * e;
            (x, v)
        } else {
            let wd = w * (1.0 - z * z).sqrt();
            let b = (v0 + z * w * x0) / wd;
            let e = (-z * w * t).exp();
            let (s, c) = (wd * t).sin_cos();
            let x = e * (x0 * c + b * s);
            let v = e * ((b * wd - z * w * x0) * c - (x0 * wd + z * w * b) * s);
            (x, v)
        }
    }

    /// How long until it has all but stopped (within 0.2% of the way).
    pub fn settle_seconds(self) -> f64 {
        let decay = self.omega * self.damping.min(1.0);
        let k = if self.damping >= 1.0 { 7.4 } else { 6.2 };
        f64::from(k / decay.max(1e-3))
    }
}

impl Motion {
    /// The spring a moving motion rides, or `None` for a timed fade.
    pub fn spring(self) -> Option<Spring> {
        // 90% of the way in about 240 ms (D9.1), resting gently after.
        match self {
            Motion::Appear | Motion::Dismiss => None,
            Motion::Expand => Some(Spring {
                omega: 18.0,
                damping: 1.0,
            }),
            Motion::Select => Some(Spring {
                omega: 22.0,
                damping: 0.86,
            }),
            Motion::Settle => Some(Spring {
                omega: 17.0,
                damping: 0.7,
            }),
            Motion::Reflow => Some(Spring {
                omega: 16.5,
                damping: 1.0,
            }),
        }
    }

    /// How long the motion runs, start to rest.
    pub fn seconds(self) -> f64 {
        match self {
            Motion::Appear => 0.14,
            Motion::Dismiss => 0.11,
            _ => self.spring().map_or(0.2, Spring::settle_seconds),
        }
    }

    /// Eased progress for linear time `t` in 0..=1 of `seconds`: for a
    /// spring, its path from rest at 0 to rest at 1.
    pub fn ease(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match (self, self.spring()) {
            (_, Some(spring)) => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - spring.step(1.0, 0.0, t * self.seconds() as f32).0
                }
            }
            (Motion::Dismiss, None) => t * t,
            _ => 1.0 - (1.0 - t).powi(3),
        }
    }
}

/// Is motion on for this context?
pub fn enabled(ctx: &egui::Context) -> bool {
    ctx.global_style().animation_time > 0.0
}

#[derive(Clone, Copy)]
struct Track {
    from: f32,
    to: f32,
    start: f64,
    motion: Motion,
    /// Speed at `start` (springs carry it into a new target).
    velocity: f32,
}

impl Track {
    fn at_rest(at: f32, now: f64, motion: Motion) -> Track {
        Track {
            from: at,
            to: at,
            start: now,
            motion,
            velocity: 0.0,
        }
    }

    /// Where it is and how fast it moves at `now`.
    fn state(&self, now: f64) -> (f32, f32) {
        let t = (now - self.start).max(0.0);
        match self.motion.spring() {
            Some(spring) => {
                if t >= self.motion.seconds() {
                    return (self.to, 0.0);
                }
                let (x, v) = spring.step(self.from - self.to, self.velocity, t as f32);
                (self.to + x, v)
            }
            None => {
                let p = (t / self.motion.seconds()) as f32;
                (self.from + (self.to - self.from) * self.motion.ease(p), 0.0)
            }
        }
    }

    fn moving(&self, now: f64) -> bool {
        now - self.start < self.motion.seconds()
    }
}

/// Move a value towards `target` with `motion`, starting a new move from
/// wherever it is whenever the target changes. Returns the current value.
pub fn value(ctx: &egui::Context, id: Id, target: f32, motion: Motion) -> f32 {
    if !enabled(ctx) {
        ctx.data_mut(|d| d.remove::<Track>(id));
        return target;
    }
    let now = ctx.input(|i| i.time);
    let track = ctx.data_mut(|d| {
        let old = d.get_temp::<Track>(id);
        let track = match old {
            Some(t) if t.to == target => t,
            // A new target: carry on from where it is, at the speed it
            // has (springs), so turning round mid-way is smooth.
            Some(t) => {
                let (at, velocity) = t.state(now);
                Track {
                    from: at,
                    to: target,
                    start: now,
                    motion,
                    velocity,
                }
            }
            // First sight: start at the target (nothing to animate from).
            None => Track::at_rest(target, now, motion),
        };
        d.insert_temp(id, track);
        track
    });
    if track.moving(now) {
        ctx.request_repaint();
        track.state(now).0
    } else {
        track.to
    }
}

/// A rectangle that slides to `target` when it moves (Select motion): a
/// selection highlight glides from the old choice to the new one instead
/// of jumping. Returns where to draw it this frame.
pub fn slide(ctx: &egui::Context, id: Id, target: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2(
            value(ctx, id.with("x0"), target.min.x, Motion::Select),
            value(ctx, id.with("y0"), target.min.y, Motion::Select),
        ),
        egui::pos2(
            value(ctx, id.with("x1"), target.max.x, Motion::Select),
            value(ctx, id.with("y1"), target.max.y, Motion::Select),
        ),
    )
}

/// Put a value at `to` with no movement, so a later `value` moves on from
/// there (something the pointer is carrying: when it's let go, it must
/// not glide in from where it was before).
pub fn jump(ctx: &egui::Context, id: Id, to: f32) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(id, Track::at_rest(to, now, Motion::Select)));
}

/// Start a value at `from` and move it to `to`, e.g. for something that
/// appears: `start(ctx, id, 0.0)` the frame it opens.
pub fn start(ctx: &egui::Context, id: Id, from: f32) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(id, Track::at_rest(from, now, Motion::Appear)));
}

/// Presence of something that opens and closes: 0 hidden .. 1 shown,
/// appearing with `Appear` and leaving with `Dismiss`. Draw it while the
/// result is above zero.
pub fn presence(ctx: &egui::Context, id: Id, shown: bool) -> f32 {
    let target = if shown { 1.0 } else { 0.0 };
    let motion = if shown {
        Motion::Appear
    } else {
        Motion::Dismiss
    };
    // Something seen for the first time while shown should still appear.
    if shown && ctx.data(|d| d.get_temp::<Track>(id).is_none()) {
        start(ctx, id, 0.0);
    }
    value(ctx, id, target, motion)
}

/// How a present thing looks at presence `p`. Things that open and close
/// only fade (Tristan's call): full size, in place, at every moment.
pub struct Look {
    pub opacity: f32,
    pub scale: f32,
    pub drop: f32,
}

pub fn look(p: f32) -> Look {
    Look {
        opacity: p.clamp(0.0, 1.0),
        scale: 1.0,
        drop: 0.0,
    }
}

/// Mix two colours for a `Select` change (`t` 0 = `a`, 1 = `b`).
pub fn mix(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let (a, b) = (a.to_srgba_unmultiplied(), b.to_srgba_unmultiplied());
    let c = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
    egui::Color32::from_rgba_unmultiplied(c(0), c(1), c(2), c(3))
}

#[cfg(test)]
mod tests {
    /// Something carried by the pointer and let go where it is doesn't
    /// glide in from where it started (a dropped node used to swoop).
    #[test]
    fn a_jumped_value_lands_without_moving() {
        let ctx = egui::Context::default();
        let id = Id::unique("carried");
        let mut out = ctx.run_ui(Default::default(), |_| {
            assert_eq!(value(&ctx, id, 0.0, Motion::Select), 0.0);
        });
        out.textures_delta.clear();
        let mut out = ctx.run_ui(Default::default(), |_| {
            // Carried to 100, then let go there.
            jump(&ctx, id, 100.0);
            assert_eq!(value(&ctx, id, 100.0, Motion::Select), 100.0);
        });
        out.textures_delta.clear();
    }

    use super::*;

    #[test]
    fn every_motion_starts_at_zero_and_ends_at_one() {
        for m in [
            Motion::Appear,
            Motion::Dismiss,
            Motion::Expand,
            Motion::Select,
            Motion::Settle,
            Motion::Reflow,
        ] {
            assert!(m.ease(0.0).abs() < 1e-5, "{m:?}");
            assert!((m.ease(1.0) - 1.0).abs() < 1e-5, "{m:?}");
            // D9.1: most of the way within 240 ms; a spring rests after.
            let at = |s: f64| m.ease((s / m.seconds()) as f32);
            assert!(
                at(0.24) >= 0.9 || m.seconds() <= 0.24,
                "{m:?}: {}",
                at(0.24)
            );
            assert!(m.seconds() <= 0.6, "{m:?} rests soon");
        }
        // Settle overshoots a little before landing; Reflow never does.
        assert!((0..100).any(|i| Motion::Settle.ease(i as f32 / 100.0) > 1.0));
        assert!((0..100).all(|i| Motion::Reflow.ease(i as f32 / 100.0) <= 1.0));
    }

    /// A spring sent back mid-way turns round without stopping: its speed
    /// changes smoothly, where a timed curve would restart from zero.
    #[test]
    fn a_spring_keeps_its_speed_when_its_target_changes() {
        let ctx = egui::Context::default();
        let id = Id::unique("turning");
        let frame = |time: f64, target: f32| {
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut v = 0.0;
            let mut out = ctx.run_ui(input, |_| {
                v = value(&ctx, id, target, Motion::Reflow);
            });
            out.textures_delta.clear();
            v
        };
        frame(0.0, 0.0);
        let mut path = vec![frame(0.0, 100.0)];
        for i in 1..=6 {
            path.push(frame(i as f64 / 60.0, 100.0));
        }
        // Sent back to 0 while moving fast towards 100.
        for i in 7..=12 {
            path.push(frame(i as f64 / 60.0, 0.0));
        }
        let speeds: Vec<f32> = path.windows(2).map(|w| w[1] - w[0]).collect();
        // No frame stands still where it turns: it keeps going up a little
        // before coming back (momentum), and the change in speed between
        // frames stays modest.
        assert!(speeds[6] > 0.0, "carried on a little: {speeds:?}");
        for w in speeds.windows(2) {
            assert!((w[1] - w[0]).abs() < 12.0, "a jolt: {speeds:?}");
        }
    }

    #[test]
    fn springs_are_the_same_at_any_frame_rate() {
        let s = Motion::Reflow.spring().unwrap();
        let (a, _) = s.step(100.0, 0.0, 0.1);
        // Two half steps, carrying position and speed.
        let (x, v) = s.step(100.0, 0.0, 0.05);
        let (b, _) = s.step(x, v, 0.05);
        assert!((a - b).abs() < 1e-3, "{a} {b}");
    }
}
