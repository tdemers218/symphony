//! Smart Charts: an animator's timing and spacing chart as live data
//! (docs/plans/smart-charts.md). Points are placed on key poses; a smooth
//! path runs through them; timing says how far along the path the chart
//! is on each frame. A chart describes motion only, so it never changes
//! artwork by itself: other nodes read it through [`ChartCurve::sample`].
//!
//! Space and time are kept apart. The path is one cubic Bézier per
//! segment between neighbouring points. Each segment's timing maps time
//! (0 to 1 between its two points' frames) to the fraction of that
//! segment's arc length covered (0 to 1). Reshaping the path keeps the
//! spacing, and respacing never moves the path. Scale and rotation are
//! their own keyed channels on the same timeline.

use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::anim::Value;
use crate::id::Id;
use crate::math::Affine;

/// A point's id within its chart: stable across edits and saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PointId(pub u32);

/// What a point stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    /// A key pose.
    #[default]
    Key,
    /// A refinement on an in-between frame: the path goes through it, but
    /// it belongs to no drawing.
    Breakdown,
}

/// How the path passes through a point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Tangent {
    /// Smooth, worked out from the neighbouring points (centripetal
    /// Catmull-Rom). Adding or moving a point only reshapes the two
    /// segments beside it.
    #[default]
    Auto,
    /// Handles set by the animator, as offsets from the point: `before`
    /// shapes the segment arriving, `after` the one leaving. Automatic
    /// updates never change them.
    Manual { before: [f32; 2], after: [f32; 2] },
    /// A sharp turn.
    Corner,
}

/// The shape of the segment from a point to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathKind {
    #[default]
    Curve,
    Line,
    /// Drawn by hand: the point's `drawn` stroke, smoothed.
    Drawn,
}

/// The timing of the segment from a point to the next.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    /// Stay on this point until the next point's frame, then jump.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
    /// 0 leaves at even speed, 1 starts from a stop (slow out).
    #[serde(default)]
    pub ease_out: f32,
    /// 0 arrives at even speed, 1 comes to a stop (slow in).
    #[serde(default)]
    pub ease_in: f32,
    /// Spacing set by the animator: `[time, distance]` pairs strictly
    /// inside the segment, both 0 to 1. Distance never goes back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spacing: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartPoint {
    pub id: PointId,
    /// Timeline frame, 1-based like keys. One point per frame.
    pub frame: u32,
    /// Stage coordinates.
    pub pos: [f32; 2],
    #[serde(default)]
    pub role: Role,
    #[serde(default)]
    pub tangent: Tangent,
    #[serde(default)]
    pub path: PathKind,
    #[serde(default)]
    pub timing: Timing,
    /// The segment to the next point as drawn by hand (`PathKind::Drawn`):
    /// a smoothed stroke, evenly spaced, stored relative to the line from
    /// this point (0, 0) to the next (1, 0). Moving either point stretches
    /// and turns it with them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawn: Vec<[f32; 2]>,
    /// The drawing exposed when the point was placed, so retiming can
    /// tell a point tied to a drawing from one tied to a frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<Id>,
}

fn unit_scale() -> [Value; 2] {
    [Value::Constant(1.0), Value::Constant(1.0)]
}

pub(crate) fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    /// Sorted by frame, one per frame.
    #[serde(default)]
    pub points: Vec<ChartPoint>,
    #[serde(default = "unit_scale")]
    pub scale: [Value; 2],
    /// Degrees. Past 360 is more turns, not the same angle.
    #[serde(default)]
    pub rotation: Value,
    /// 3D orientation: tilt about the X and Y axes in degrees, keyed like
    /// rotation (which is the Z axis). The same angles a peg's 3D rotation
    /// uses, so a following peg tilts exactly as keyed. None until keyed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<Box<[Value; 2]>>,
    /// Display colour; `None` uses the chart's place in the scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
    /// Hiding only hides the overlay; what the chart drives is unchanged.
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default)]
    next_point: u32,
}

impl Default for Chart {
    fn default() -> Self {
        Chart {
            points: Vec::new(),
            scale: unit_scale(),
            rotation: Value::Constant(0.0),
            tilt: None,
            colour: None,
            visible: true,
            locked: false,
            next_point: 0,
        }
    }
}

impl Chart {
    pub fn point(&self, id: PointId) -> Option<&ChartPoint> {
        self.points.iter().find(|p| p.id == id)
    }

    pub fn point_mut(&mut self, id: PointId) -> Option<&mut ChartPoint> {
        self.points.iter_mut().find(|p| p.id == id)
    }

    pub fn point_on(&self, frame: u32) -> Option<&ChartPoint> {
        self.points.iter().find(|p| p.frame == frame)
    }

    /// The frames the chart spans (first and last point).
    pub fn range(&self) -> Option<(u32, u32)> {
        Some((self.points.first()?.frame, self.points.last()?.frame))
    }

    fn fresh_id(&mut self) -> PointId {
        // Past ids may have come from a newer save; never reuse one.
        let used = self.points.iter().map(|p| p.id.0 + 1).max().unwrap_or(0);
        self.next_point = self.next_point.max(used);
        let id = PointId(self.next_point);
        self.next_point += 1;
        id
    }

    /// Place the chart at `pos` on `frame`. A point already on that frame
    /// moves there (keeping its tangent and timing); otherwise a new point
    /// is added, which extends the chart when past either end.
    pub fn set_point(&mut self, frame: u32, pos: [f32; 2], role: Role) -> PointId {
        let frame = frame.max(1);
        if let Some(p) = self.points.iter_mut().find(|p| p.frame == frame) {
            p.pos = pos;
            return p.id;
        }
        let id = self.fresh_id();
        let at = self.points.partition_point(|p| p.frame < frame);
        // A point added inside a held segment holds too, so the hold the
        // animator set keeps its meaning on both sides.
        let timing = match at.checked_sub(1).and_then(|i| self.points.get(i)) {
            Some(prev) if prev.timing.hold && at < self.points.len() => Timing {
                hold: true,
                ..Timing::default()
            },
            _ => Timing::default(),
        };
        self.points.insert(
            at,
            ChartPoint {
                id,
                frame,
                pos,
                role,
                tangent: Tangent::Auto,
                path: PathKind::Curve,
                timing,
                drawn: Vec::new(),
                drawing: None,
            },
        );
        id
    }

    pub fn remove_point(&mut self, id: PointId) -> Option<ChartPoint> {
        let i = self.points.iter().position(|p| p.id == id)?;
        Some(self.points.remove(i))
    }

    /// Add a point on `frame`, between two points, exactly where the chart
    /// already is, without changing the path or the timing: the path is
    /// split where it is on that frame (its neighbours' handles are kept
    /// as they were), and each half's timing follows the old one.
    pub fn insert_on_curve(&mut self, frame: u32, role: Role) -> Option<PointId> {
        let curve = ChartCurve::new(self);
        let seg = curve
            .segments
            .iter()
            .position(|s| s.from < frame && frame < s.to)?;
        let s = &curve.segments[seg];
        let t = (frame - s.from) as f32 / (s.to - s.from) as f32;
        let d = s.timing.at(t);
        let u = s.param_at(d);
        let [c0, c1, c2, c3] = s.c;
        let lerp = |a: [f32; 2], b: [f32; 2]| [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
        let (a, b, c) = (lerp(c0, c1), lerp(c1, c2), lerp(c2, c3));
        let (ab, bc) = (lerp(a, b), lerp(b, c));
        // On a drawn segment the point goes on the stroke itself.
        let mid = if s.drawn.is_some() {
            s.point(u)
        } else {
            lerp(ab, bc)
        };
        let sub = |p: [f32; 2], q: [f32; 2]| [p[0] - q[0], p[1] - q[1]];
        // Keep every other segment as it is: the handles the neighbours
        // had become theirs to keep.
        let handles = curve.handles.clone();
        let (left, right) = (seg, seg + 1);
        let old = self.points[left].timing.clone();
        let line = self.points[left].path == PathKind::Line;
        for (i, (before, after)) in [(left, handles[left]), (right, handles[right])] {
            if self.points[i].tangent != Tangent::Corner {
                self.points[i].tangent = Tangent::Manual { before, after };
            }
        }
        if let Tangent::Manual { after, .. } = &mut self.points[left].tangent {
            *after = sub(a, c0);
        }
        if let Tangent::Manual { before, .. } = &mut self.points[right].tangent {
            *before = sub(c, c3);
        }
        let id = self.fresh_id();
        let timing = |from: f32, to: f32| split_timing(&s.timing, &old, from, to);
        let (first, second) = if old.hold {
            let held = Timing {
                hold: true,
                ..Timing::default()
            };
            (held.clone(), held)
        } else {
            (timing(0.0, t), timing(t, 1.0))
        };
        self.points[left].timing = first;
        // A drawn segment splits along its stroke: each half keeps its
        // part of the shape.
        let drawn_halves = (self.points[left].path == PathKind::Drawn)
            .then_some(s.drawn.as_ref())
            .flatten()
            .map(|line| split_polyline(line, u));
        if let Some((a_half, _)) = &drawn_halves {
            self.points[left].drawn = normalise(&chain(&fit_beziers(a_half))).unwrap_or_default();
        }
        self.points.insert(
            right,
            ChartPoint {
                id,
                frame,
                pos: mid,
                role,
                tangent: if line {
                    Tangent::Corner
                } else {
                    Tangent::Manual {
                        before: sub(ab, mid),
                        after: sub(bc, mid),
                    }
                },
                path: self.points[left].path,
                timing: second,
                drawn: Vec::new(),
                drawing: None,
            },
        );
        if let Some((_, b_half)) = drawn_halves {
            if let Some(p) = self.points.get_mut(right) {
                p.drawn = normalise(&chain(&fit_beziers(&b_half))).unwrap_or_default();
            }
        }
        Some(id)
    }

    /// Key the rotation on `frame`, taking the short way round from the
    /// angle it had there (so 350 then 10 is a 20 degree turn). For more
    /// turns on purpose, use [`Chart::set_rotation_turns`].
    pub fn set_rotation(&mut self, frame: u32, degrees: f32) {
        // The first key is what was asked; later ones turn the short way
        // from the angle the keys already give that frame.
        if self.rotation.keys().is_empty() {
            self.rotation.set_key(frame, degrees);
            return;
        }
        let current = self.rotation.at(frame);
        let turn = ((degrees - current) / 360.0).round() * 360.0;
        self.rotation.set_key(frame, degrees - turn);
    }

    /// Key the rotation on `frame` exactly: 720 is two full turns.
    pub fn set_rotation_turns(&mut self, frame: u32, degrees: f32) {
        self.rotation.set_key(frame, degrees);
    }

    pub fn set_scale(&mut self, frame: u32, scale: [f32; 2]) {
        self.scale[0].set_key(frame, scale[0]);
        self.scale[1].set_key(frame, scale[1]);
    }

    /// The point that starts the segment `frame` is strictly inside.
    fn segment_index(&self, frame: u32) -> Option<usize> {
        let i = self
            .points
            .partition_point(|p| p.frame <= frame)
            .checked_sub(1)?;
        (i + 1 < self.points.len() && self.points[i].frame < frame).then_some(i)
    }

    /// Put the chart `distance` (0 to 1 of its segment's length) along its
    /// path on `frame`: a spacing mark set by the animator, as when sliding
    /// a frame's tick along the path. It stays between the marks before and
    /// after it, so the chart never goes back. False on a point's frame,
    /// outside the chart, or in a held segment.
    pub fn set_spacing(&mut self, frame: u32, distance: f32) -> bool {
        let Some(i) = self.segment_index(frame) else {
            return false;
        };
        let (a, b) = (self.points[i].frame, self.points[i + 1].frame);
        let t = (frame - a) as f32 / (b - a) as f32;
        let timing = &mut self.points[i].timing;
        if timing.hold || !distance.is_finite() {
            return false;
        }
        timing.spacing.retain(|k| (k[0] - t).abs() > 1e-4);
        let lo = timing
            .spacing
            .iter()
            .filter(|k| k[0] < t)
            .map(|k| k[1])
            .fold(0.0, f32::max);
        let hi = timing
            .spacing
            .iter()
            .filter(|k| k[0] > t)
            .map(|k| k[1])
            .fold(1.0, f32::min);
        let at = timing.spacing.partition_point(|k| k[0] < t);
        timing.spacing.insert(at, [t, distance.clamp(lo, hi)]);
        true
    }

    /// Even spacing on both sides of point `id`: its marks and eases go.
    pub fn even_spacing(&mut self, id: PointId) {
        let Some(i) = self.points.iter().position(|p| p.id == id) else {
            return;
        };
        for j in [i.checked_sub(1), Some(i)].into_iter().flatten() {
            let t = &mut self.points[j].timing;
            t.spacing.clear();
            t.ease_in = 0.0;
            t.ease_out = 0.0;
        }
    }

    /// Fix point `id`'s handles where they are now (automatic ones as
    /// computed), so they can be dragged without the curve jumping.
    pub fn freeze_handles(&mut self, id: PointId) {
        let curve = ChartCurve::new(self);
        let Some(i) = self.points.iter().position(|p| p.id == id) else {
            return;
        };
        if let Some(&(before, after)) = curve.handles.get(i) {
            self.points[i].tangent = Tangent::Manual { before, after };
        }
    }

    /// Shape the segment from point `id` to the next with a stroke drawn
    /// from one to the other (chart coordinates, in drawing order). The
    /// stroke is smoothed and evenly spaced, and its ends land exactly on
    /// the two points. False when there's no next point or the stroke is
    /// too short to use.
    pub fn set_drawn(&mut self, id: PointId, stroke: &[[f32; 2]]) -> bool {
        self.set_drawn_timed(id, stroke, None)
    }

    /// `set_drawn`, and with `times` (seconds, one per stroke point) the
    /// speed it was drawn at becomes the segment's timing: on each frame
    /// between the two points, the chart is where the pen was at that
    /// moment of the stroke.
    pub fn set_drawn_timed(
        &mut self,
        id: PointId,
        stroke: &[[f32; 2]],
        times: Option<&[f64]>,
    ) -> bool {
        let Some(i) = self.points.iter().position(|p| p.id == id) else {
            return false;
        };
        let Some(next) = self.points.get(i + 1).map(|p| p.frame) else {
            return false;
        };
        let Some(shape) = normalise(&chain(&fit_beziers(&smooth_stroke(stroke)))) else {
            return false;
        };
        let frames = next.saturating_sub(self.points[i].frame);
        let p = &mut self.points[i];
        p.drawn = shape;
        p.path = PathKind::Drawn;
        if let Some(times) = times {
            p.timing = Timing {
                spacing: stroke_spacing(stroke, times, frames),
                ..Timing::default()
            };
        }
        true
    }

    /// Every frame the chart has something on (a point, or a scale or
    /// rotation key), for the Timeline.
    pub fn key_frames(&self) -> impl Iterator<Item = u32> + '_ {
        self.points.iter().map(|p| p.frame).chain(
            self.channels()
                .flat_map(|v| v.keys().iter().map(|k| k.frame)),
        )
    }

    /// The keyed channels: scale X and Y, rotation, and tilt if any.
    fn channels(&self) -> impl Iterator<Item = &Value> + '_ {
        self.scale
            .iter()
            .chain([&self.rotation])
            .chain(self.tilt.iter().flat_map(|t| t.iter()))
    }

    fn channels_mut(&mut self) -> impl Iterator<Item = &mut Value> + '_ {
        self.scale
            .iter_mut()
            .chain([&mut self.rotation])
            .chain(self.tilt.iter_mut().flat_map(|t| t.iter_mut()))
    }

    /// Key the 3D tilt (X and Y degrees) on `frame`.
    pub fn set_tilt(&mut self, frame: u32, degrees: [f32; 2]) {
        let tilt = self
            .tilt
            .get_or_insert_with(|| Box::new([Value::Constant(0.0), Value::Constant(0.0)]));
        tilt[0].set_key(frame, degrees[0]);
        tilt[1].set_key(frame, degrees[1]);
    }

    /// The tilt on `frame` (zero when there's none).
    pub fn tilt_at(&self, frame: u32) -> [f32; 2] {
        self.tilt
            .as_ref()
            .map_or([0.0; 2], |t| [t[0].at(frame), t[1].at(frame)])
    }

    /// Move the whole chart `delta` frames later (negative: earlier),
    /// points and channel keys together, never before frame 1. Returns
    /// how far it actually moved.
    pub fn shift_frames(&mut self, delta: i64) -> i64 {
        let Some(first) = self.key_frames().min() else {
            return 0;
        };
        let delta = delta.max(1 - i64::from(first));
        if delta == 0 {
            return 0;
        }
        let shift = |f: &mut u32| *f = (i64::from(*f) + delta).clamp(1, i64::from(u32::MAX)) as u32;
        for p in &mut self.points {
            shift(&mut p.frame);
        }
        for v in self.channels_mut() {
            if let Value::Keys(keys) = v {
                for k in keys.iter_mut() {
                    shift(&mut k.frame);
                }
            }
        }
        delta
    }

    /// Take out `count` frames starting at `from`: points and keys on
    /// them go, and those after them move `count` frames earlier.
    pub fn remove_frames(&mut self, from: u32, count: u32) {
        let gone = |f: u32| f >= from && f < from.saturating_add(count);
        let earlier = |f: &mut u32| {
            if *f >= from.saturating_add(count) {
                *f -= count;
            }
        };
        self.points.retain(|p| !gone(p.frame));
        for p in &mut self.points {
            earlier(&mut p.frame);
        }
        for v in self.channels_mut() {
            if let Value::Keys(keys) = v {
                keys.retain(|k| !gone(k.frame));
                for k in keys.iter_mut() {
                    earlier(&mut k.frame);
                }
            }
        }
    }

    /// Make room for `count` new frames starting at `from`: points and
    /// keys on or after it move later. A segment that spans the gap gets
    /// longer and keeps its shape and spacing (timing is a fraction of
    /// the segment, so it stretches with it).
    pub fn insert_frames(&mut self, from: u32, count: u32) {
        let later = |f: &mut u32| {
            if *f >= from {
                *f = f.saturating_add(count);
            }
        };
        for p in &mut self.points {
            later(&mut p.frame);
        }
        for v in self.channels_mut() {
            if let Value::Keys(keys) = v {
                for k in keys.iter_mut() {
                    later(&mut k.frame);
                }
            }
        }
    }
}

/// The left or right part (time `from` to `to`) of a segment's timing,
/// rescaled to a whole segment of its own.
fn split_timing(map: &TimingMap, old: &Timing, from: f32, to: f32) -> Timing {
    let (d0, d1) = (map.at(from), map.at(to));
    let span = (d1 - d0).max(1e-6);
    const N: usize = 6;
    let spacing = (1..N)
        .map(|i| {
            let t = i as f32 / N as f32;
            [
                t,
                ((map.at(from + (to - from) * t) - d0) / span).clamp(0.0, 1.0),
            ]
        })
        .collect();
    // End slopes, in this part's own units, give its eases.
    let secant = (to - from) / span;
    let ease = |slope: f32| (1.0 - slope * secant).clamp(0.0, 1.0);
    Timing {
        hold: false,
        ease_out: if from == 0.0 {
            old.ease_out
        } else {
            ease(map.slope(from))
        },
        ease_in: if to == 1.0 {
            old.ease_in
        } else {
            ease(map.slope(to))
        },
        spacing,
    }
}

/// A segment's timing, ready to evaluate: time to distance, monotone.
#[derive(Clone, Debug)]
struct TimingMap {
    hold: bool,
    /// (time, distance, slope).
    knots: Vec<[f32; 3]>,
}

impl TimingMap {
    fn new(t: &Timing) -> Self {
        let mut knots: Vec<[f32; 3]> = vec![[0.0, 0.0, 0.0]];
        let mut spacing: Vec<[f32; 2]> = t
            .spacing
            .iter()
            .copied()
            .filter(|[a, b]| a.is_finite() && b.is_finite() && *a > 0.0 && *a < 1.0)
            .collect();
        spacing.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for [time, dist] in spacing {
            let last = *knots.last().unwrap_or(&[0.0; 3]);
            if time - last[0] > 1e-4 {
                knots.push([time, dist.clamp(last[1], 1.0), 0.0]);
            }
        }
        if 1.0 - knots.last().map_or(0.0, |k| k[0]) < 1e-4 && knots.len() > 1 {
            knots.pop();
        }
        knots.push([1.0, 1.0, 0.0]);
        // Fritsch-Carlson: slopes that keep the curve from going back.
        let n = knots.len();
        let delta: Vec<f32> = knots
            .windows(2)
            .map(|w| (w[1][1] - w[0][1]) / (w[1][0] - w[0][0]))
            .collect();
        for k in 1..n - 1 {
            knots[k][2] = if delta[k - 1] * delta[k] <= 0.0 {
                0.0
            } else {
                (delta[k - 1] + delta[k]) * 0.5
            };
        }
        knots[0][2] = delta[0] * (1.0 - t.ease_out.clamp(0.0, 1.0));
        knots[n - 1][2] = delta[n - 2] * (1.0 - t.ease_in.clamp(0.0, 1.0));
        for k in 0..n - 1 {
            if delta[k] == 0.0 {
                knots[k][2] = 0.0;
                knots[k + 1][2] = 0.0;
                continue;
            }
            let (a, b) = (knots[k][2] / delta[k], knots[k + 1][2] / delta[k]);
            let r = a * a + b * b;
            if r > 9.0 {
                let tau = 3.0 / r.sqrt();
                knots[k][2] = tau * a * delta[k];
                knots[k + 1][2] = tau * b * delta[k];
            }
        }
        TimingMap {
            hold: t.hold,
            knots,
        }
    }

    /// Distance (0 to 1) at time `t` (0 to 1).
    fn at(&self, t: f32) -> f32 {
        if self.hold {
            return if t >= 1.0 { 1.0 } else { 0.0 };
        }
        let t = t.clamp(0.0, 1.0);
        let k = self
            .knots
            .windows(2)
            .position(|w| t <= w[1][0])
            .unwrap_or(self.knots.len() - 2);
        let ([t0, s0, m0], [t1, s1, m1]) = (self.knots[k], self.knots[k + 1]);
        let h = t1 - t0;
        let x = (t - t0) / h;
        let (x2, x3) = (x * x, x * x * x);
        let s = (2.0 * x3 - 3.0 * x2 + 1.0) * s0
            + (x3 - 2.0 * x2 + x) * h * m0
            + (-2.0 * x3 + 3.0 * x2) * s1
            + (x3 - x2) * h * m1;
        s.clamp(0.0, 1.0)
    }

    fn slope(&self, t: f32) -> f32 {
        let h = 1e-3;
        (self.at((t + h).min(1.0)) - self.at((t - h).max(0.0)))
            / ((t + h).min(1.0) - (t - h).max(0.0))
    }
}

/// Samples per segment in the arc-length table.
const LUT: usize = 64;

#[derive(Clone, Debug)]
struct Segment {
    from: u32,
    to: u32,
    c: [[f32; 2]; 4],
    /// A drawn segment's stroke in chart coordinates, evenly spaced:
    /// used instead of `c` for its shape.
    drawn: Option<Vec<[f32; 2]>>,
    /// Arc length from the start at `i / LUT` of the curve parameter.
    lengths: [f32; LUT + 1],
    timing: TimingMap,
}

fn bezier(c: &[[f32; 2]; 4], u: f32) -> [f32; 2] {
    let v = 1.0 - u;
    let (a, b, cc, d) = (v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u);
    [
        a * c[0][0] + b * c[1][0] + cc * c[2][0] + d * c[3][0],
        a * c[0][1] + b * c[1][1] + cc * c[2][1] + d * c[3][1],
    ]
}

impl Segment {
    /// The point at curve parameter `u` (0 to 1).
    fn point(&self, u: f32) -> [f32; 2] {
        match &self.drawn {
            Some(line) => along_polyline(line, u),
            None => bezier(&self.c, u),
        }
    }

    fn length(&self) -> f32 {
        self.lengths[LUT]
    }

    /// The curve parameter at `d` (0 to 1) of the arc length, so even
    /// timing is even speed, however the curve is parameterised.
    fn param_at(&self, d: f32) -> f32 {
        let total = self.length();
        if total <= 1e-6 {
            return d.clamp(0.0, 1.0);
        }
        let want = d.clamp(0.0, 1.0) * total;
        let i = self.lengths.partition_point(|&l| l < want).clamp(1, LUT);
        let (a, b) = (self.lengths[i - 1], self.lengths[i]);
        let f = if b > a { (want - a) / (b - a) } else { 0.0 };
        ((i - 1) as f32 + f) / LUT as f32
    }

    fn at(&self, d: f32) -> [f32; 2] {
        self.point(self.param_at(d))
    }
}

/// What a chart says about one moment: everything a consumer may need.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionSample {
    pub position: [f32; 2],
    /// Stage units per frame.
    pub velocity: [f32; 2],
    pub speed: f32,
    /// Unit direction of travel; the last known one while still.
    pub direction: [f32; 2],
    pub scale: [f32; 2],
    /// Degrees, turns included.
    pub rotation: f32,
    /// Degrees per frame.
    pub angular_velocity: f32,
    /// 3D tilt about X and Y, degrees (zero when the chart has none).
    pub tilt: [f32; 2],
    /// 0 to 1 through the chart's frames.
    pub progress: f32,
    /// Stage units travelled along the path since the first point.
    pub distance: f32,
    /// Position, rotation and scale as one transform (scale, then
    /// rotate, then move).
    pub transform: Affine,
}

/// The built curve for `chart`, shared by everything that samples it.
/// Keyed by the chart's content, so an unchanged chart is never rebuilt
/// and an edited one gets a fresh curve; the oldest entries are dropped.
pub fn shared_curve(chart: &Chart) -> Arc<ChartCurve> {
    const KEEP: usize = 32;
    static CACHE: Mutex<Vec<(Chart, Arc<ChartCurve>)>> = Mutex::new(Vec::new());
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = cache.iter().rposition(|(c, _)| c == chart) {
        let curve = cache[i].1.clone();
        // Most recent last, so eviction takes the oldest.
        let hit = cache.remove(i);
        cache.push(hit);
        return curve;
    }
    let curve = Arc::new(ChartCurve::new(chart));
    if cache.len() >= KEEP {
        cache.remove(0);
    }
    cache.push((chart.clone(), curve.clone()));
    curve
}

/// A chart made ready to evaluate. Cheap to build (a few hundred curve
/// evaluations for a long chart); callers that sample often keep one per
/// chart and scene version.
#[derive(Clone, Debug)]
pub struct ChartCurve {
    first: Option<(u32, [f32; 2])>,
    last: u32,
    segments: Vec<Segment>,
    /// Each point's handles as used (before, after), auto ones included.
    handles: Vec<([f32; 2], [f32; 2])>,
    scale: [Value; 2],
    rotation: Value,
    tilt: Option<Box<[Value; 2]>>,
}

impl ChartCurve {
    pub fn new(chart: &Chart) -> Self {
        // Defend against hand-edited files: sorted, one point per frame.
        let mut pts: Vec<&ChartPoint> = chart.points.iter().collect();
        pts.sort_by_key(|p| p.frame);
        pts.dedup_by_key(|p| p.frame);
        let mut handles = auto_handles(&pts);
        // Drawn segments, in chart coordinates (Bézier controls, or an old
        // evenly spaced line).
        let drawn: Vec<Option<Vec<[f32; 2]>>> = pts
            .windows(2)
            .map(|w| {
                (w[0].path == PathKind::Drawn)
                    .then(|| denormalise(&w[0].drawn, w[0].pos, w[1].pos))
                    .flatten()
            })
            .collect();
        // A curve meeting a drawn segment leaves in the drawn direction, so
        // the joint is smooth.
        for i in 0..pts.len() {
            if pts[i].tangent != Tangent::Auto {
                continue;
            }
            let p = pts[i].pos;
            let span = |q: [f32; 2]| (q[0] - p[0]).hypot(q[1] - p[1]) / 3.0;
            let incoming = i
                .checked_sub(1)
                .and_then(|j| drawn[j].as_ref())
                .and_then(|c| end_direction(c));
            let outgoing = drawn
                .get(i)
                .and_then(|c| c.as_ref())
                .and_then(|c| start_direction(c));
            if let (Some(dir), true) = (
                incoming,
                i + 1 < pts.len() && pts[i].path == PathKind::Curve,
            ) {
                let len = span(pts[i + 1].pos);
                handles[i].1 = [dir[0] * len, dir[1] * len];
            }
            if let (Some(dir), true) = (outgoing, i > 0 && pts[i - 1].path == PathKind::Curve) {
                let len = span(pts[i - 1].pos);
                handles[i].0 = [-dir[0] * len, -dir[1] * len];
            }
        }
        let segments = pts
            .windows(2)
            .enumerate()
            .map(|(i, w)| {
                let (a, b) = (w[0], w[1]);
                let c = if a.path == PathKind::Line {
                    let third = |k: f32| {
                        [
                            a.pos[0] + (b.pos[0] - a.pos[0]) * k,
                            a.pos[1] + (b.pos[1] - a.pos[1]) * k,
                        ]
                    };
                    [a.pos, third(1.0 / 3.0), third(2.0 / 3.0), b.pos]
                } else {
                    let (out, inn) = (handles[i].1, handles[i + 1].0);
                    [
                        a.pos,
                        [a.pos[0] + out[0], a.pos[1] + out[1]],
                        [b.pos[0] + inn[0], b.pos[1] + inn[1]],
                        b.pos,
                    ]
                };
                let drawn = drawn[i].as_deref().map(tessellate);
                let mut segment = Segment {
                    from: a.frame,
                    to: b.frame,
                    c,
                    drawn,
                    lengths: [0.0; LUT + 1],
                    timing: TimingMap::new(&a.timing),
                };
                let mut prev = segment.point(0.0);
                for k in 1..=LUT {
                    let p = segment.point(k as f32 / LUT as f32);
                    segment.lengths[k] =
                        segment.lengths[k - 1] + (p[0] - prev[0]).hypot(p[1] - prev[1]);
                    prev = p;
                }
                segment
            })
            .collect();
        ChartCurve {
            first: pts.first().map(|p| (p.frame, p.pos)),
            last: pts.last().map_or(0, |p| p.frame),
            segments,
            handles,
            scale: chart.scale.clone(),
            rotation: chart.rotation.clone(),
            tilt: chart.tilt.clone(),
        }
    }

    pub fn range(&self) -> Option<(u32, u32)> {
        self.first.map(|(f, _)| (f, self.last))
    }

    /// Where the chart is at `frame` (fractional frames work), holding
    /// before its first point and after its last.
    pub fn position(&self, frame: f32) -> Option<[f32; 2]> {
        let (first, start) = self.first?;
        if frame <= first as f32 || self.segments.is_empty() {
            return Some(start);
        }
        let i = self
            .segments
            .partition_point(|s| (s.to as f32) < frame)
            .min(self.segments.len() - 1);
        let s = &self.segments[i];
        let t = ((frame - s.from as f32) / (s.to - s.from) as f32).clamp(0.0, 1.0);
        Some(s.at(s.timing.at(t)))
    }

    fn distance(&self, frame: f32) -> f32 {
        let mut total = 0.0;
        for s in &self.segments {
            if frame >= s.to as f32 {
                total += s.length();
            } else if frame > s.from as f32 {
                let t = (frame - s.from as f32) / (s.to - s.from) as f32;
                // Arc length is the table's, by parameter.
                let u = s.param_at(s.timing.at(t));
                let x = u * LUT as f32;
                let i = (x.floor() as usize).min(LUT - 1);
                total += s.lengths[i] + (s.lengths[i + 1] - s.lengths[i]) * (x - i as f32);
                break;
            } else {
                break;
            }
        }
        total
    }

    /// Everything about `frame` (fractional frames work).
    pub fn sample(&self, frame: f32) -> Option<MotionSample> {
        let position = self.position(frame)?;
        let h = 0.01;
        let (a, b) = (self.position(frame - h)?, self.position(frame + h)?);
        let velocity = [(b[0] - a[0]) / (2.0 * h), (b[1] - a[1]) / (2.0 * h)];
        let speed = velocity[0].hypot(velocity[1]);
        let direction = if speed > 1e-4 {
            [velocity[0] / speed, velocity[1] / speed]
        } else {
            self.last_direction(frame)
        };
        let scale = [self.scale[0].at_f(frame), self.scale[1].at_f(frame)];
        let rotation = self.rotation.at_f(frame);
        let angular_velocity =
            (self.rotation.at_f(frame + h) - self.rotation.at_f(frame - h)) / (2.0 * h);
        let (first, last) = self.range()?;
        let progress = if last > first {
            ((frame - first as f32) / (last - first) as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let transform = Affine::translate(position[0], position[1])
            .compose(Affine::rotate_deg(rotation))
            .compose(Affine::scale(scale[0], scale[1]));
        Some(MotionSample {
            position,
            velocity,
            speed,
            direction,
            scale,
            rotation,
            angular_velocity,
            tilt: self
                .tilt
                .as_ref()
                .map_or([0.0; 2], |t| [t[0].at_f(frame), t[1].at_f(frame)]),
            progress,
            distance: self.distance(frame),
            transform,
        })
    }

    /// The way the chart was last going at or before `frame`.
    fn last_direction(&self, frame: f32) -> [f32; 2] {
        for s in self.segments.iter().rev() {
            if (s.from as f32) < frame || s.from == self.first.map_or(0, |f| f.0) {
                let (a, b) = (s.at(0.98), s.at(1.0));
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let len = dx.hypot(dy);
                if len > 1e-6 {
                    return [dx / len, dy / len];
                }
            }
        }
        [1.0, 0.0]
    }

    /// The whole path as a polyline (for drawing), `per_segment` points a
    /// segment.
    pub fn path(&self, per_segment: usize) -> Vec<[f32; 2]> {
        let n = per_segment.max(2);
        let mut out = Vec::with_capacity(self.segments.len() * n + 1);
        if let Some((_, p)) = self.first {
            out.push(p);
        }
        for s in &self.segments {
            // A drawn segment keeps its detail: as many points as it has.
            let n = s.drawn.as_ref().map_or(n, |line| line.len().max(n));
            out.extend((1..=n).map(|i| s.point(i as f32 / n as f32)));
        }
        out
    }

    /// How far along its segment (0 to 1 of the segment's length) the
    /// path comes nearest to `p`, for the segment `frame` is in. For
    /// turning a tick dragged on the canvas into spacing.
    pub fn segment_distance(&self, frame: u32, p: [f32; 2]) -> Option<f32> {
        let s = self
            .segments
            .iter()
            .find(|s| s.from < frame && frame < s.to)?;
        let total = s.length();
        if total <= 1e-6 {
            return Some(0.0);
        }
        let mut best = (f32::INFINITY, 0.0);
        let mut a = s.point(0.0);
        for k in 0..LUT {
            let b = s.point((k + 1) as f32 / LUT as f32);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dy * dy;
            let u = if len2 > 1e-12 {
                (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = [a[0] + dx * u, a[1] + dy * u];
            let d = (p[0] - q[0]).hypot(p[1] - q[1]);
            if d < best.0 {
                let along = s.lengths[k] + (s.lengths[k + 1] - s.lengths[k]) * u;
                best = (d, along / total);
            }
            a = b;
        }
        Some(best.1)
    }

    /// Each point's Bézier handles as offsets (before, after), automatic
    /// ones as computed. For drawing handles and for freezing a shape.
    pub fn handles(&self) -> &[([f32; 2], [f32; 2])] {
        &self.handles
    }
}

/// Every point's handles: manual ones as set, corners flat, automatic
/// ones from centripetal Catmull-Rom over the neighbours on curved
/// segments (a straight segment or a corner ends the smooth run).
/// Points drawn in a stroke this many times over, evenly spaced, then
/// smoothed: enough for any hand-drawn arc, light to store.
const DRAWN_POINTS: usize = 96;

/// `line` evenly spaced: `n` points the same distance apart along it,
/// first and last kept.
fn resample(line: &[[f32; 2]], n: usize) -> Vec<[f32; 2]> {
    let mut total = vec![0.0f32];
    for w in line.windows(2) {
        let d = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        total.push(total.last().copied().unwrap_or(0.0) + d);
    }
    let length = total.last().copied().unwrap_or(0.0);
    if line.len() < 2 || length <= 1e-6 || n < 2 {
        return line.to_vec();
    }
    (0..n)
        .map(|k| {
            let want = length * k as f32 / (n - 1) as f32;
            let i = total
                .partition_point(|&t| t < want)
                .clamp(1, line.len() - 1);
            let (a, b) = (total[i - 1], total[i]);
            let f = if b > a { (want - a) / (b - a) } else { 0.0 };
            let (p, q) = (line[i - 1], line[i]);
            [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f]
        })
        .collect()
}

/// A hand-drawn stroke made calm: evenly spaced, then softened a few
/// times (each point eased towards its neighbours; the ends stay), then
/// evenly spaced again so speed along it is even.
pub fn smooth_stroke(stroke: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut line = resample(stroke, DRAWN_POINTS + 16);
    for _ in 0..2 {
        let copy = line.clone();
        for i in 1..line.len().saturating_sub(1) {
            for k in 0..2 {
                line[i][k] = (copy[i - 1][k] + 2.0 * copy[i][k] + copy[i + 1][k]) / 4.0;
            }
        }
    }
    resample(&line, DRAWN_POINTS)
}

/// The fewest cubic Béziers that stay close to `points` (a smoothed,
/// evenly spaced stroke): Schneider's curve fitting ("An Algorithm for
/// Automatically Fitting Digitized Curves", Graphics Gems, 1990). One
/// cubic is fitted by least squares with the end directions fixed; if
/// it strays too far, its parameters are refined a few times (Newton),
/// and failing that the stroke is split at its worst point and each half
/// fitted, sharing that point's direction so the join is smooth.
fn fit_beziers(points: &[[f32; 2]]) -> Vec<[[f32; 2]; 4]> {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    let (a, b) = (points[0], points[n - 1]);
    let chord = (b[0] - a[0]).hypot(b[1] - a[1]);
    let length: f32 = points
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum();
    // Within 1.5% of the stroke's size (squared, as the fit measures).
    let tolerance = (0.015 * chord.max(length * 0.5)).powi(2).max(1e-8);
    let ahead = points[(n - 1).min(2)];
    let behind = points[n.saturating_sub(3)];
    let mut out = Vec::new();
    fit_cubic(
        points,
        unit(sub2(ahead, a)),
        unit(sub2(behind, b)),
        tolerance,
        0,
        &mut out,
    );
    out
}

/// The tightest bend along a polyline: turning per unit of length.
fn sharpest_bend(line: &[[f32; 2]]) -> f32 {
    line.windows(3)
        .map(|w| {
            let (a, b) = (sub2(w[1], w[0]), sub2(w[2], w[1]));
            let length = (a[0].hypot(a[1]) + b[0].hypot(b[1])) / 2.0;
            let turn = (a[0] * b[1] - a[1] * b[0]).atan2(dot2(a, b)).abs();
            if length > 1e-6 {
                turn / length
            } else {
                0.0
            }
        })
        .fold(0.0, f32::max)
}

/// `n` points along a cubic, evenly in its parameter.
fn sample_cubic(b: &[[f32; 2]; 4], n: usize) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| bezier(b, i as f32 / (n - 1) as f32))
        .collect()
}

fn sub2(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn unit(v: [f32; 2]) -> [f32; 2] {
    let l = v[0].hypot(v[1]);
    if l > 1e-9 {
        [v[0] / l, v[1] / l]
    } else {
        [1.0, 0.0]
    }
}

fn fit_cubic(
    pts: &[[f32; 2]],
    t1: [f32; 2],
    t2: [f32; 2],
    tolerance: f32,
    depth: usize,
    out: &mut Vec<[[f32; 2]; 4]>,
) {
    let n = pts.len();
    let (p0, p3) = (pts[0], pts[n - 1]);
    let simple = |out: &mut Vec<[[f32; 2]; 4]>| {
        let d = (p3[0] - p0[0]).hypot(p3[1] - p0[1]) / 3.0;
        out.push([
            p0,
            [p0[0] + t1[0] * d, p0[1] + t1[1] * d],
            [p3[0] + t2[0] * d, p3[1] + t2[1] * d],
            p3,
        ]);
    };
    if n <= 2 {
        simple(out);
        return;
    }
    // One cubic bends through half a turn at most: asked for more, as in
    // a loop drawn in one go, it pinches into a point. Split where the
    // stroke has turned halfway.
    if depth <= 12 && n >= 5 {
        let turns: Vec<f32> = pts
            .windows(3)
            .map(|w| {
                let (a, b) = (sub2(w[1], w[0]), sub2(w[2], w[1]));
                (a[0] * b[1] - a[1] * b[0]).atan2(dot2(a, b)).abs()
            })
            .collect();
        let total: f32 = turns.iter().sum();
        if total > std::f32::consts::PI {
            let mut so_far = 0.0;
            let half = turns
                .iter()
                .position(|t| {
                    so_far += t;
                    so_far >= total / 2.0
                })
                .map_or(n / 2, |i| i + 1)
                .clamp(2, n - 3);
            let centre = unit(sub2(pts[half - 1], pts[half + 1]));
            fit_cubic(&pts[..=half], t1, centre, tolerance, depth + 1, out);
            fit_cubic(
                &pts[half..],
                [-centre[0], -centre[1]],
                t2,
                tolerance,
                depth + 1,
                out,
            );
            return;
        }
    }
    // Chord-length parameters.
    let mut u = vec![0.0f32; n];
    for i in 1..n {
        u[i] = u[i - 1] + (pts[i][0] - pts[i - 1][0]).hypot(pts[i][1] - pts[i - 1][1]);
    }
    let total = u[n - 1].max(1e-9);
    u.iter_mut().for_each(|v| *v /= total);
    let mut bez = least_squares(pts, &u, t1, t2);
    let (mut worst, mut split) = max_error(pts, &bez, &u);
    // Close isn't enough: a cubic can stay near the stroke yet bend far
    // tighter somewhere, a pinch the eye sees at once.
    let sharpest = sharpest_bend(pts);
    let fits = |bez: &[[f32; 2]; 4], worst: f32| {
        worst < tolerance && sharpest_bend(&sample_cubic(bez, 48)) <= sharpest * 1.3 + 1e-4
    };
    if fits(&bez, worst) {
        out.push(bez);
        return;
    }
    if worst < tolerance * 4.0 {
        for _ in 0..4 {
            for (i, v) in u.iter_mut().enumerate() {
                *v = newton(&bez, pts[i], *v);
            }
            bez = least_squares(pts, &u, t1, t2);
            (worst, split) = max_error(pts, &bez, &u);
            if fits(&bez, worst) {
                out.push(bez);
                return;
            }
        }
    }
    if depth > 12 || n < 4 {
        out.push(bez);
        return;
    }
    let split = split.clamp(1, n - 2);
    let centre = unit(sub2(pts[split - 1], pts[split + 1]));
    fit_cubic(&pts[..=split], t1, centre, tolerance, depth + 1, out);
    fit_cubic(
        &pts[split..],
        [-centre[0], -centre[1]],
        t2,
        tolerance,
        depth + 1,
        out,
    );
}

/// The cubic from the first to the last point, leaving along `t1` and
/// arriving along `t2`, with handle lengths that fit `pts` best.
fn least_squares(pts: &[[f32; 2]], u: &[f32], t1: [f32; 2], t2: [f32; 2]) -> [[f32; 2]; 4] {
    let (p0, p3) = (pts[0], pts[pts.len() - 1]);
    let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (p, &t) in pts.iter().zip(u) {
        let v = 1.0 - t;
        let (b0, b1, b2, b3) = (v * v * v, 3.0 * v * v * t, 3.0 * v * t * t, t * t * t);
        let a0 = [t1[0] * b1, t1[1] * b1];
        let a1 = [t2[0] * b2, t2[1] * b2];
        c00 += dot2(a0, a0);
        c01 += dot2(a0, a1);
        c11 += dot2(a1, a1);
        let base = [
            p0[0] * (b0 + b1) + p3[0] * (b2 + b3),
            p0[1] * (b0 + b1) + p3[1] * (b2 + b3),
        ];
        let rest = sub2(*p, base);
        x0 += dot2(a0, rest);
        x1 += dot2(a1, rest);
    }
    let det = c00 * c11 - c01 * c01;
    let (mut left, mut right) = if det.abs() > 1e-12 {
        ((x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det)
    } else {
        (0.0, 0.0)
    };
    let span = (p3[0] - p0[0]).hypot(p3[1] - p0[1]);
    if left < 1e-6 * span || right < 1e-6 * span {
        left = span / 3.0;
        right = span / 3.0;
    }
    [
        p0,
        [p0[0] + t1[0] * left, p0[1] + t1[1] * left],
        [p3[0] + t2[0] * right, p3[1] + t2[1] * right],
        p3,
    ]
}

/// The worst (squared) distance from `pts` to the fitted cubic, and where.
fn max_error(pts: &[[f32; 2]], bez: &[[f32; 2]; 4], u: &[f32]) -> (f32, usize) {
    let mut worst = (0.0f32, pts.len() / 2);
    for i in 1..pts.len() - 1 {
        let q = bezier(bez, u[i]);
        let d = sub2(q, pts[i]);
        let e = dot2(d, d);
        if e >= worst.0 {
            worst = (e, i);
        }
    }
    worst
}

/// One Newton step towards the parameter of `bez` nearest `p`.
fn newton(bez: &[[f32; 2]; 4], p: [f32; 2], u: f32) -> f32 {
    let q = bezier(bez, u);
    let d1: Vec<[f32; 2]> = (0..3)
        .map(|i| {
            [
                3.0 * (bez[i + 1][0] - bez[i][0]),
                3.0 * (bez[i + 1][1] - bez[i][1]),
            ]
        })
        .collect();
    let d2: Vec<[f32; 2]> = (0..2)
        .map(|i| {
            [
                2.0 * (d1[i + 1][0] - d1[i][0]),
                2.0 * (d1[i + 1][1] - d1[i][1]),
            ]
        })
        .collect();
    let v = 1.0 - u;
    let q1 = [
        v * v * d1[0][0] + 2.0 * v * u * d1[1][0] + u * u * d1[2][0],
        v * v * d1[0][1] + 2.0 * v * u * d1[1][1] + u * u * d1[2][1],
    ];
    let q2 = [v * d2[0][0] + u * d2[1][0], v * d2[0][1] + u * d2[1][1]];
    let diff = sub2(q, p);
    let den = dot2(q1, q1) + dot2(diff, q2);
    if den.abs() < 1e-12 {
        u
    } else {
        (u - dot2(diff, q1) / den).clamp(0.0, 1.0)
    }
}

/// Béziers as one list of controls: the first point, then three per curve.
fn chain(curves: &[[[f32; 2]; 4]]) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(curves.len() * 3 + 1);
    for (i, c) in curves.iter().enumerate() {
        if i == 0 {
            out.push(c[0]);
        }
        out.extend_from_slice(&c[1..]);
    }
    out
}

/// A drawn segment's controls (or an old evenly spaced line) as an evenly
/// spaced line to evaluate.
fn tessellate(controls: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if controls.len() < 4 || controls.len() % 3 != 1 {
        return controls.to_vec();
    }
    let mut line = vec![controls[0]];
    for c in controls.windows(4).step_by(3) {
        let c = [c[0], c[1], c[2], c[3]];
        line.extend((1..=24).map(|k| bezier(&c, k as f32 / 24.0)));
    }
    resample(&line, 96)
}

/// The direction a drawn segment leaves its first point / arrives at its
/// last, from its controls.
fn start_direction(controls: &[[f32; 2]]) -> Option<[f32; 2]> {
    let a = *controls.first()?;
    let b = controls
        .iter()
        .skip(1)
        .find(|q| (q[0] - a[0]).hypot(q[1] - a[1]) > 1e-4)?;
    Some(unit(sub2(*b, a)))
}

fn end_direction(controls: &[[f32; 2]]) -> Option<[f32; 2]> {
    let b = *controls.last()?;
    let a = controls
        .iter()
        .rev()
        .skip(1)
        .find(|q| (q[0] - b[0]).hypot(q[1] - b[1]) > 1e-4)?;
    Some(unit(sub2(b, *a)))
}

/// Spacing recorded from how a stroke was drawn: for each frame strictly
/// between the segment's two points (`frames` apart), how far along the
/// stroke the pen had got at that share of the stroke's time.
fn stroke_spacing(stroke: &[[f32; 2]], times: &[f64], frames: u32) -> Vec<[f32; 2]> {
    let n = stroke.len().min(times.len());
    if n < 2 || frames < 2 {
        return Vec::new();
    }
    let mut along = vec![0.0f32; n];
    for i in 1..n {
        along[i] =
            along[i - 1] + (stroke[i][0] - stroke[i - 1][0]).hypot(stroke[i][1] - stroke[i - 1][1]);
    }
    let (length, start, duration) = (along[n - 1], times[0], times[n - 1] - times[0]);
    if length <= 1e-6 || duration <= 1e-6 {
        return Vec::new();
    }
    let mut last = 0.0f32;
    (1..frames)
        .map(|f| {
            let t = f as f32 / frames as f32;
            let want = start + duration * f64::from(t);
            let i = times[..n].partition_point(|&x| x < want).clamp(1, n - 1);
            let (ta, tb) = (times[i - 1], times[i]);
            let k = if tb > ta {
                ((want - ta) / (tb - ta)) as f32
            } else {
                0.0
            };
            let d = ((along[i - 1] + (along[i] - along[i - 1]) * k) / length).clamp(last, 1.0);
            last = d;
            [t, d]
        })
        .collect()
}

/// `line` relative to the line from its first point (0, 0) to its last
/// (1, 0). None when its ends are on top of each other.
fn normalise(line: &[[f32; 2]]) -> Option<Vec<[f32; 2]>> {
    let (a, b) = (*line.first()?, *line.last()?);
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    if line.len() < 2 || len2 <= 1e-6 {
        return None;
    }
    Some(
        line.iter()
            .map(|p| {
                let q = [p[0] - a[0], p[1] - a[1]];
                [
                    (q[0] * d[0] + q[1] * d[1]) / len2,
                    (d[0] * q[1] - d[1] * q[0]) / len2,
                ]
            })
            .collect(),
    )
}

/// A normalised stroke placed between `a` and `b`.
fn denormalise(shape: &[[f32; 2]], a: [f32; 2], b: [f32; 2]) -> Option<Vec<[f32; 2]>> {
    if shape.len() < 2 {
        return None;
    }
    let d = [b[0] - a[0], b[1] - a[1]];
    Some(
        shape
            .iter()
            .map(|&[u, v]| [a[0] + u * d[0] - v * d[1], a[1] + u * d[1] + v * d[0]])
            .collect(),
    )
}

/// The point `u` (0 to 1) of the way along an evenly spaced `line`.
fn along_polyline(line: &[[f32; 2]], u: f32) -> [f32; 2] {
    let x = u.clamp(0.0, 1.0) * (line.len() - 1) as f32;
    let i = (x.floor() as usize).min(line.len() - 2);
    let f = x - i as f32;
    let (p, q) = (line[i], line[i + 1]);
    [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f]
}

/// An evenly spaced `line` cut at `u` (0 to 1): both halves, each evenly
/// spaced again.
fn split_polyline(line: &[[f32; 2]], u: f32) -> (Vec<[f32; 2]>, Vec<[f32; 2]>) {
    let cut = along_polyline(line, u);
    let i = ((u.clamp(0.0, 1.0) * (line.len() - 1) as f32).floor() as usize).min(line.len() - 2);
    let mut first: Vec<[f32; 2]> = line[..=i].to_vec();
    first.push(cut);
    let mut second = vec![cut];
    second.extend_from_slice(&line[i + 1..]);
    (
        resample(&first, DRAWN_POINTS),
        resample(&second, DRAWN_POINTS),
    )
}

fn auto_handles(pts: &[&ChartPoint]) -> Vec<([f32; 2], [f32; 2])> {
    let n = pts.len();
    let dist = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
    // Centripetal knot spacing; never zero, so coincident points are safe.
    let knot = |a: [f32; 2], b: [f32; 2]| dist(a, b).sqrt().max(1e-3);
    (0..n)
        .map(|i| {
            let p = pts[i].pos;
            match pts[i].tangent {
                Tangent::Manual { before, after } => (before, after),
                Tangent::Corner => ([0.0; 2], [0.0; 2]),
                Tangent::Auto => {
                    let prev =
                        (i > 0 && pts[i - 1].path == PathKind::Curve).then(|| pts[i - 1].pos);
                    let next =
                        (i + 1 < n && pts[i].path == PathKind::Curve).then(|| pts[i + 1].pos);
                    // An open end mirrors its one neighbour, so the path
                    // leaves straight toward it.
                    let (a, b) = match (prev, next) {
                        (Some(a), Some(b)) => (a, b),
                        (Some(a), None) => (a, [2.0 * p[0] - a[0], 2.0 * p[1] - a[1]]),
                        (None, Some(b)) => ([2.0 * p[0] - b[0], 2.0 * p[1] - b[1]], b),
                        (None, None) => return ([0.0; 2], [0.0; 2]),
                    };
                    let (d0, d1) = (knot(a, p), knot(p, b));
                    // Barry-Goldman tangent at p, per unit of knot.
                    let m = |k: usize| {
                        (p[k] - a[k]) / d0 - (b[k] - a[k]) / (d0 + d1) + (b[k] - p[k]) / d1
                    };
                    let m = [m(0), m(1)];
                    // A Bézier handle is a third of the tangent times the
                    // segment's knot span.
                    let before = [-m[0] * d0 / 3.0, -m[1] * d0 / 3.0];
                    let after = [m[0] * d1 / 3.0, m[1] * d1 / 3.0];
                    (before, after)
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2], tol: f32) -> bool {
        (a[0] - b[0]).abs() <= tol && (a[1] - b[1]).abs() <= tol
    }

    fn three() -> Chart {
        let mut c = Chart::default();
        c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(12, [100.0, -60.0], Role::Key);
        c.set_point(24, [200.0, 0.0], Role::Key);
        c
    }

    #[test]
    fn the_chart_is_on_each_point_at_its_frame_and_holds_outside() {
        let c = three();
        let curve = ChartCurve::new(&c);
        for p in &c.points {
            assert!(close(curve.position(p.frame as f32).unwrap(), p.pos, 1e-3));
        }
        assert_eq!(curve.position(-5.0), Some([0.0, 0.0]));
        assert!(close(curve.position(90.0).unwrap(), [200.0, 0.0], 1e-3));
        assert_eq!(ChartCurve::new(&Chart::default()).position(3.0), None);
    }

    #[test]
    fn the_path_is_smooth_through_a_middle_point() {
        let c = three();
        let curve = ChartCurve::new(&c);
        let (before, after) = curve.handles()[1];
        // Handles on one line through the point, pointing apart.
        let cross = before[0] * after[1] - before[1] * after[0];
        let dot = before[0] * after[0] + before[1] * after[1];
        assert!(cross.abs() < 1e-3 && dot < 0.0, "{before:?} {after:?}");
        // At the top of an arc the path runs level.
        assert!(before[1].abs() < 1e-3);
        // And it arcs: halfway between the first two keys, it's above
        // the straight line between them.
        let mid = curve.position(6.5).unwrap();
        assert!(mid[1] < -30.0 - 1.0, "{mid:?}");
    }

    #[test]
    fn even_timing_is_even_speed_along_the_arc() {
        let mut c = Chart::default();
        c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(11, [100.0, 0.0], Role::Key);
        c.points[0].tangent = Tangent::Manual {
            before: [0.0; 2],
            after: [90.0, 80.0],
        };
        let curve = ChartCurve::new(&c);
        let steps: Vec<f32> = (1..11)
            .map(|f| curve.sample(f as f32 + 0.5).unwrap().speed)
            .collect();
        let (lo, hi) = steps
            .iter()
            .fold((f32::MAX, 0.0f32), |(a, b), &s| (a.min(s), b.max(s)));
        assert!(hi - lo < hi * 0.05, "uneven: {steps:?}");
    }

    #[test]
    fn uneven_frame_gaps_keep_each_segment_on_its_own_schedule() {
        let mut c = Chart::default();
        c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(3, [10.0, 0.0], Role::Key);
        c.set_point(43, [20.0, 0.0], Role::Key);
        c.points[1].tangent = Tangent::Corner;
        let curve = ChartCurve::new(&c);
        assert!((curve.position(2.0).unwrap()[0] - 5.0).abs() < 0.1);
        assert!((curve.position(23.0).unwrap()[0] - 15.0).abs() < 0.1);
    }

    #[test]
    fn adding_a_point_extends_the_chart_and_only_reshapes_its_neighbours() {
        let mut c = Chart::default();
        for (f, x, y) in [
            (1, 0.0, 0.0),
            (10, 100.0, -50.0),
            (20, 200.0, 0.0),
            (30, 300.0, -50.0),
        ] {
            c.set_point(f, [x, y], Role::Key);
        }
        let before = ChartCurve::new(&c);
        c.set_point(40, [400.0, 80.0], Role::Key);
        let after = ChartCurve::new(&c);
        assert_eq!(after.range(), Some((1, 40)));
        // Far from the new point: the same path.
        for f in [2.0, 5.0, 9.0, 12.0, 18.0] {
            assert!(close(
                before.position(f).unwrap(),
                after.position(f).unwrap(),
                1e-3
            ));
        }
        // Next to it: the last old segment now bends toward it.
        assert!(!close(
            before.position(25.0).unwrap(),
            after.position(25.0).unwrap(),
            0.5
        ));
    }

    #[test]
    fn manual_handles_survive_automatic_updates() {
        let mut c = three();
        let id = c.points[1].id;
        let set = Tangent::Manual {
            before: [-5.0, 20.0],
            after: [30.0, 0.0],
        };
        c.point_mut(id).unwrap().tangent = set;
        c.set_point(36, [300.0, 50.0], Role::Key);
        c.set_point(12, [110.0, -60.0], Role::Key);
        assert_eq!(c.point(id).unwrap().tangent, set);
        let curve = ChartCurve::new(&c);
        assert_eq!(curve.handles()[1], ([-5.0, 20.0], [30.0, 0.0]));
    }

    #[test]
    fn inserting_on_the_curve_keeps_path_and_timing() {
        let mut c = three();
        c.points[0].timing.ease_out = 0.8;
        c.points[1].timing.ease_in = 0.5;
        let before = ChartCurve::new(&c);
        let id = c.insert_on_curve(5, Role::Breakdown).unwrap();
        let p = c.point(id).unwrap();
        assert_eq!((p.frame, p.role), (5, Role::Breakdown));
        let after = ChartCurve::new(&c);
        for f in 1..=24 {
            let (a, b) = (
                before.position(f as f32).unwrap(),
                after.position(f as f32).unwrap(),
            );
            assert!(close(a, b, 0.6), "frame {f}: {a:?} vs {b:?}");
        }
        // Not on a point's frame or outside the chart.
        assert_eq!(c.insert_on_curve(12, Role::Key), None);
        assert_eq!(c.insert_on_curve(30, Role::Key), None);
    }

    #[test]
    fn coincident_points_stay_finite() {
        let mut c = Chart::default();
        c.set_point(1, [5.0, 5.0], Role::Key);
        c.set_point(6, [5.0, 5.0], Role::Key);
        c.set_point(12, [5.0, 5.0], Role::Key);
        c.set_point(18, [50.0, 5.0], Role::Key);
        let curve = ChartCurve::new(&c);
        for f in 0..=40 {
            let s = curve.sample(f as f32 * 0.5).unwrap();
            assert!(s
                .position
                .iter()
                .chain(&s.velocity)
                .chain(&s.direction)
                .all(|v| v.is_finite()));
        }
        assert!(close(curve.position(9.0).unwrap(), [5.0, 5.0], 1e-3));
    }

    #[test]
    fn one_point_per_frame() {
        let mut c = three();
        let id = c.points[1].id;
        assert_eq!(
            c.set_point(12, [1.0, 2.0], Role::Key),
            id,
            "it moves the point there"
        );
        assert_eq!(c.points.len(), 3);
        // A broken file with two points on a frame still evaluates.
        let mut broken = three();
        broken.points.push(broken.points[1].clone());
        assert!(ChartCurve::new(&broken).position(12.0).is_some());
        // Ids are never reused, even after a delete.
        let gone = c.points[2].id;
        c.remove_point(gone);
        assert_ne!(c.set_point(30, [0.0, 0.0], Role::Key), gone);
    }

    #[test]
    fn a_hold_stays_then_jumps() {
        let mut c = three();
        c.points[0].timing.hold = true;
        let curve = ChartCurve::new(&c);
        assert_eq!(curve.position(11.9), Some([0.0, 0.0]));
        assert_eq!(curve.sample(6.0).unwrap().speed, 0.0);
        assert!(close(curve.position(12.0).unwrap(), [100.0, -60.0], 1e-3));
        // A point added inside the hold holds too.
        c.set_point(6, [0.0, 0.0], Role::Breakdown);
        assert!(c.point_on(6).unwrap().timing.hold);
    }

    #[test]
    fn timing_and_path_edit_independently() {
        let c = three();
        let even = ChartCurve::new(&c);
        // Easing: same path, different spacing.
        let mut eased = c.clone();
        eased.points[0].timing.ease_out = 1.0;
        eased.points[0].timing.spacing = vec![[0.5, 0.2]];
        let e = ChartCurve::new(&eased);
        assert_eq!(e.path(16), even.path(16), "timing never moves the path");
        assert!(e.sample(2.0).unwrap().distance < even.sample(2.0).unwrap().distance);
        // The spacing knot is met: halfway in time, a fifth of the way.
        let seg_len = e.segments[0].length();
        assert!((e.sample(6.5).unwrap().distance / seg_len - 0.2).abs() < 1e-3);
        // Reshaping: different path, same fractions of the way.
        let mut bent = eased.clone();
        bent.points[1].pos = [100.0, -90.0];
        let b = ChartCurve::new(&bent);
        assert_ne!(b.path(16), e.path(16));
        let fraction =
            |curve: &ChartCurve, f| curve.sample(f).unwrap().distance / curve.segments[0].length();
        assert!((fraction(&b, 4.0) - fraction(&e, 4.0)).abs() < 1e-3);
    }

    #[test]
    fn spacing_never_goes_back() {
        let t = Timing {
            spacing: vec![[0.3, 0.6], [0.5, 0.4], [0.7, 0.9], [2.0, 0.1], [0.7, 0.2]],
            ..Timing::default()
        };
        let map = TimingMap::new(&t);
        let mut last = 0.0;
        for i in 0..=100 {
            let d = map.at(i as f32 / 100.0);
            assert!(d + 1e-6 >= last, "went back at {i}: {d} < {last}");
            last = d;
        }
        assert_eq!(map.at(1.0), 1.0);
    }

    #[test]
    fn scale_and_rotation_are_their_own_channels() {
        let mut c = three();
        c.set_scale(1, [1.0, 1.0]);
        c.set_scale(24, [2.0, 0.5]);
        c.set_rotation(1, 0.0);
        c.set_rotation(24, 90.0);
        let curve = ChartCurve::new(&c);
        let s = curve.sample(12.5).unwrap();
        assert!((s.scale[0] - 1.5).abs() < 1e-3 && (s.scale[1] - 0.75).abs() < 1e-3);
        assert!((s.rotation - 45.0).abs() < 1e-3);
        assert!((s.angular_velocity - 90.0 / 23.0).abs() < 1e-2);
        // The path is untouched by them.
        assert_eq!(curve.path(8), ChartCurve::new(&three()).path(8));
        let (x, y) = s.transform.apply(0.0, 0.0);
        assert!(close([x, y], s.position, 1e-3));
    }

    #[test]
    fn rotation_takes_the_short_way_unless_told_to_turn() {
        let mut c = three();
        c.set_rotation(1, 350.0);
        c.set_rotation(12, 10.0);
        assert_eq!(c.rotation.at(12), 370.0, "20 degrees on, not 340 back");
        c.set_rotation_turns(24, 370.0 + 720.0);
        let curve = ChartCurve::new(&c);
        assert_eq!(curve.sample(24.0).unwrap().rotation, 1090.0);
    }

    #[test]
    fn fractional_frames_sit_between_whole_ones() {
        let c = three();
        let curve = ChartCurve::new(&c);
        let (a, m, b) = (
            curve.position(5.0).unwrap(),
            curve.position(5.5).unwrap(),
            curve.position(6.0).unwrap(),
        );
        assert!(m[0] > a[0] && m[0] < b[0]);
        let s = curve.sample(5.5).unwrap();
        assert!((s.progress - 4.5 / 23.0).abs() < 1e-5);
        assert!(s.distance > 0.0);
    }

    #[test]
    fn charts_save_and_load_unchanged() {
        let mut c = three();
        c.points[0].timing.ease_out = 0.4;
        c.points[0].timing.spacing = vec![[0.25, 0.1]];
        c.points[1].tangent = Tangent::Corner;
        c.points[2].role = Role::Breakdown;
        c.set_rotation(12, 400.0);
        c.colour = Some([200, 90, 40]);
        let json = serde_json::to_string(&c).unwrap();
        let back: Chart = serde_json::from_str(&json).unwrap();
        assert_eq!(back, c);
        let (a, b) = (ChartCurve::new(&c), ChartCurve::new(&back));
        for f in 0..50 {
            assert_eq!(a.sample(f as f32 * 0.5), b.sample(f as f32 * 0.5));
        }
        // A minimal chart (as a future or older file might hold) loads
        // with defaults.
        let bare: Chart =
            serde_json::from_str(r#"{"points":[{"id":0,"frame":1,"pos":[1,2]}]}"#).unwrap();
        assert!(bare.visible && bare.scale[0] == Value::Constant(1.0));
    }

    /// Inserting frames inside the chart moves the later points and keys
    /// and stretches the segment that spans the gap, keeping its path.
    #[test]
    fn shifting_moves_the_whole_chart_in_time_but_not_before_frame_one() {
        let mut c = Chart::default();
        c.set_point(3, [0.0, 0.0], Role::Key);
        c.set_point(9, [60.0, 0.0], Role::Key);
        c.set_rotation(9, 45.0);
        let before = ChartCurve::new(&c).position(6.0);
        assert_eq!(c.shift_frames(4), 4);
        assert_eq!(
            c.points.iter().map(|p| p.frame).collect::<Vec<_>>(),
            vec![7, 13]
        );
        assert_eq!(ChartCurve::new(&c).position(10.0), before);
        assert!(c.rotation.has_key(13));
        assert_eq!(c.shift_frames(-100), -6);
        assert_eq!(
            c.points.iter().map(|p| p.frame).collect::<Vec<_>>(),
            vec![1, 7]
        );
        assert_eq!(c.shift_frames(-1), 0);
    }

    #[test]
    fn inserted_frames_stretch_the_chart_in_time() {
        let mut c = Chart::default();
        c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(9, [80.0, 40.0], Role::Key);
        c.set_point(17, [160.0, 0.0], Role::Key);
        c.set_rotation(9, 90.0);
        c.set_scale(17, [2.0, 2.0]);
        let path = ChartCurve::new(&c).path(8);
        c.insert_frames(5, 4);
        let frames: Vec<u32> = c.points.iter().map(|p| p.frame).collect();
        assert_eq!(frames, vec![1, 13, 21]);
        assert_eq!(c.rotation.keys()[0].frame, 13);
        assert_eq!(c.scale[0].keys()[0].frame, 21);
        assert_eq!(ChartCurve::new(&c).path(8), path, "same path");
        let mut seen: Vec<u32> = c.key_frames().collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen, vec![1, 13, 21]);
    }

    #[test]
    fn removed_frames_pull_the_chart_earlier() {
        let mut c = Chart::default();
        c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(6, [40.0, 0.0], Role::Key);
        c.set_point(13, [80.0, 40.0], Role::Key);
        c.set_rotation(13, 90.0);
        c.remove_frames(5, 4);
        let frames: Vec<u32> = c.points.iter().map(|p| p.frame).collect();
        assert_eq!(frames, vec![1, 9]);
        assert_eq!(c.rotation.keys()[0].frame, 9);
    }

    /// A tick slid along the path sets that frame's spacing: the chart is
    /// then exactly there on that frame, and the path doesn't move.
    #[test]
    fn sliding_a_tick_sets_that_frames_spacing() {
        let mut c = Chart::default();
        c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(11, [100.0, 0.0], Role::Key);
        let path = ChartCurve::new(&c).path(8);
        assert!(c.set_spacing(6, 0.2));
        let curve = ChartCurve::new(&c);
        assert_eq!(curve.path(8), path);
        let on = curve.position(6.0).unwrap();
        assert!((on[0] - 20.0).abs() < 0.5, "at {on:?}");
        let d = curve.segment_distance(6, on).unwrap();
        assert!((d - 0.2).abs() < 1e-3);
        // Never back past an earlier mark.
        assert!(c.set_spacing(8, 0.1));
        let k = &c.points[0].timing.spacing;
        assert_eq!(k.len(), 2);
        assert!(k[1][1] >= k[0][1]);
        // Not on a point, nor outside the chart.
        assert!(!c.set_spacing(1, 0.5));
        assert!(!c.set_spacing(30, 0.5));
        c.even_spacing(c.points[1].id);
        assert!(c.points[0].timing.spacing.is_empty());
    }

    /// A drawn stroke between two keys becomes that segment's path:
    /// smoothed, its ends exactly on the points, timing still even along
    /// it. Moving a point stretches the drawn shape with it, and a point
    /// added on it splits the stroke without moving the path.
    #[test]
    fn a_drawn_stroke_shapes_its_segment() {
        let mut c = Chart::default();
        let a = c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(11, [100.0, 0.0], Role::Key);
        // A wobbly hump from one key to the other, drawn a bit off them.
        let stroke: Vec<[f32; 2]> = (0..=40)
            .map(|i| {
                let t = i as f32 / 40.0;
                let wobble = if i % 2 == 0 { 1.5 } else { -1.5 };
                [
                    2.0 + t * 96.0,
                    (t * std::f32::consts::PI).sin() * 50.0 + wobble,
                ]
            })
            .collect();
        assert!(c.set_drawn(a, &stroke));
        assert_eq!(c.points[0].path, PathKind::Drawn);
        let curve = ChartCurve::new(&c);
        assert_eq!(curve.position(1.0), Some([0.0, 0.0]));
        let end = curve.position(11.0).unwrap();
        assert!(
            end[0].abs() - 100.0 < 1e-3 && end[1].abs() < 1e-3,
            "{end:?}"
        );
        let mid = curve.position(6.0).unwrap();
        assert!(
            (mid[0] - 50.0).abs() < 3.0 && (mid[1] - 50.0).abs() < 5.0,
            "{mid:?}"
        );
        // Smoothed: no wobble left between neighbouring frames' heights.
        let ys: Vec<f32> = (2..=10)
            .map(|f| curve.position(f as f32).unwrap()[1])
            .collect();
        assert!(
            ys.windows(3).all(|w| (w[0] + w[2]) / 2.0 - w[1] < 1.0),
            "{ys:?}"
        );
        // Twice as far apart: the hump is twice as big.
        c.points[1].pos = [200.0, 0.0];
        let wide = ChartCurve::new(&c).position(6.0).unwrap();
        assert!(
            (wide[0] - 100.0).abs() < 6.0 && (wide[1] - 100.0).abs() < 10.0,
            "{wide:?}"
        );
        // A point added on the drawn path keeps the path where it was, as
        // closely as a fit is allowed to stray from what was drawn
        // (fit_beziers: 1.5% of the 200-point chord). Each side is refitted,
        // so the two can differ by that much; Linux's maths library lands
        // at 1.8 where macOS lands under 1.5.
        let fit = 0.015 * 200.0;
        let before = ChartCurve::new(&c);
        c.insert_on_curve(4, Role::Breakdown).unwrap();
        let after = ChartCurve::new(&c);
        for f in 1..=11 {
            let (p, q) = (
                before.position(f as f32).unwrap(),
                after.position(f as f32).unwrap(),
            );
            assert!(
                (p[0] - q[0]).abs() < fit && (p[1] - q[1]).abs() < fit,
                "frame {f}: {p:?} {q:?}"
            );
        }
        assert_eq!(c.points[1].path, PathKind::Drawn);
    }

    /// A drawn stroke is stored as the fewest Béziers that stay close to
    /// it: one smooth arc takes one or two, an S a few, each within 2%
    /// of the stroke's size of what was drawn.
    #[test]
    fn drawn_strokes_fit_few_close_beziers() {
        let pi = std::f32::consts::PI;
        let fit = |stroke: Vec<[f32; 2]>, most: usize| {
            let mut c = Chart::default();
            let a = c.set_point(1, stroke[0], Role::Key);
            c.set_point(21, *stroke.last().unwrap(), Role::Key);
            assert!(c.set_drawn(a, &stroke));
            let curves = (c.points[0].drawn.len() - 1) / 3;
            assert!(curves >= 1 && curves <= most, "{curves} Béziers");
            assert_eq!(c.points[0].drawn.len() % 3, 1);
            let path = ChartCurve::new(&c).path(64);
            let worst = stroke
                .iter()
                .map(|p| {
                    path.iter()
                        .map(|q| (p[0] - q[0]).hypot(p[1] - q[1]))
                        .fold(f32::INFINITY, f32::min)
                })
                .fold(0.0f32, f32::max);
            assert!(worst < 4.0, "strays {worst} from the stroke");
        };
        // A half circle, radius 100.
        fit(
            (0..=80)
                .map(|i| {
                    let t = i as f32 / 80.0 * pi;
                    [100.0 - t.cos() * 100.0, -t.sin() * 100.0]
                })
                .collect(),
            2,
        );
        // An S.
        fit(
            (0..=80)
                .map(|i| {
                    let t = i as f32 / 80.0;
                    [t * 200.0, (t * 2.0 * pi).sin() * 60.0]
                })
                .collect(),
            4,
        );
    }

    /// Where a drawn segment meets a curve, the curve leaves in the drawn
    /// direction: no corner at the point.
    #[test]
    fn a_drawn_segment_joins_its_neighbour_smoothly() {
        let mut c = Chart::default();
        let a = c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(11, [100.0, 0.0], Role::Key);
        c.set_point(21, [160.0, 80.0], Role::Key);
        // Arrives at the middle point heading steeply down-right.
        let stroke: Vec<[f32; 2]> = (0..=40)
            .map(|i| {
                let t = i as f32 / 40.0;
                [t * 100.0, -(t * std::f32::consts::PI).sin() * 40.0]
            })
            .collect();
        assert!(c.set_drawn(a, &stroke));
        let curve = ChartCurve::new(&c);
        let dir = |f: f32| curve.sample(f).unwrap().direction;
        let (before, after) = (dir(10.98), dir(11.02));
        let angle = (before[0] * after[1] - before[1] * after[0])
            .atan2(before[0] * after[0] + before[1] * after[1])
            .to_degrees();
        assert!(angle.abs() < 4.0, "a {angle}° corner");
    }

    /// A stroke with a loop in it stays a smooth loop: no fitted curve
    /// folds back on itself into a point.
    #[test]
    fn a_drawn_loop_stays_smooth() {
        let mut c = Chart::default();
        let a = c.set_point(1, [-720.0, -200.0], Role::Key);
        c.set_point(8, [-470.0, 250.0], Role::Key);
        let stroke: Vec<[f32; 2]> = (0..=80)
            .map(|i| {
                let t = i as f32 / 80.0;
                let a = t * std::f32::consts::TAU;
                [
                    -720.0 + t * 250.0 + 150.0 * a.sin(),
                    -200.0 + t * 450.0 - 150.0 * (1.0 - a.cos()),
                ]
            })
            .collect();
        assert!(c.set_drawn(a, &stroke));
        let controls = denormalise(&c.points[0].drawn, c.points[0].pos, c.points[1].pos).unwrap();
        let line = tessellate(&controls);
        // No tighter than the hand drew it (a little slack for smoothing).
        let drawn = sharpest_bend(&resample(&stroke, 200));
        let fitted = sharpest_bend(&line);
        assert!(
            fitted <= drawn * 1.3,
            "the loop pinches: bends {fitted} per unit where the stroke bends {drawn}"
        );
    }

    /// Recording timing from the stroke: drawn slowly then faster, the
    /// chart is a quarter of the way along at the middle frame.
    #[test]
    fn a_stroke_records_its_timing() {
        let mut c = Chart::default();
        let a = c.set_point(1, [0.0, 0.0], Role::Key);
        c.set_point(11, [100.0, 0.0], Role::Key);
        // The pen covers distance t² over time t: slow out of the key.
        let n = 60;
        let stroke: Vec<[f32; 2]> = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                [t * t * 100.0, 0.0]
            })
            .collect();
        let times: Vec<f64> = (0..=n).map(|i| i as f64 / n as f64).collect();
        assert!(c.set_drawn_timed(a, &stroke, Some(&times)));
        assert_eq!(c.points[0].timing.spacing.len(), 9);
        let mid = ChartCurve::new(&c).position(6.0).unwrap();
        assert!((mid[0] - 25.0).abs() < 2.0, "{mid:?}");
        let late = ChartCurve::new(&c).position(9.0).unwrap();
        assert!((late[0] - 64.0).abs() < 2.0, "{late:?}");
    }

    /// Freezing a point's handles keeps the curve exactly as it was.
    #[test]
    fn frozen_handles_keep_the_curve() {
        let mut c = Chart::default();
        c.set_point(1, [0.0, 0.0], Role::Key);
        let mid = c.set_point(7, [50.0, -60.0], Role::Key);
        c.set_point(13, [120.0, 0.0], Role::Key);
        let path = ChartCurve::new(&c).path(8);
        c.freeze_handles(mid);
        assert!(matches!(
            c.point(mid).unwrap().tangent,
            Tangent::Manual { .. }
        ));
        let after = ChartCurve::new(&c).path(8);
        for (a, b) in path.iter().zip(&after) {
            assert!((a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4);
        }
    }
}
