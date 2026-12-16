//! In-betweens drawn by Symphony between two key drawings (see
//! docs/plans/inbetweening.md): which line in one key becomes which in the
//! other, and the drawings between them. Deterministic maths only.

mod chain;
use crate::id::{Id, IdGen};
use crate::stroke::{Drawing, Fill, Point, Stroke};
use serde::{Deserialize, Serialize};

/// In-betweens between two keys of a column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tween {
    pub id: Id,
    pub column: Id,
    /// The key drawings.
    pub from: Id,
    pub to: Id,
    /// Where each key starts in the column.
    pub from_frame: u32,
    pub to_frame: u32,
    /// On ones, twos or threes.
    pub step: u32,
    /// Slow out of the first key and slow into the second, 0 to 1 each.
    #[serde(default)]
    pub ease: [f32; 2],
    pub pairs: Vec<Pair>,
    pub made: Vec<Made>,
}

/// Which line (or paint zone) in the first key becomes which in the
/// second. One side empty: it draws off or on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pair {
    /// Ordered stroke ids and direction on each key, when several marks trace one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parts: Option<Box<[chain::Parts; 2]>>,
    pub a: Option<Id>,
    pub b: Option<Id>,
    #[serde(default)]
    pub fill: bool,
    /// B's line runs the other way round.
    #[serde(default)]
    pub reversed: bool,
    /// Set by the animator: kept when matching again.
    #[serde(default)]
    pub pinned: bool,
}

/// One in-between Symphony drew, and a fingerprint of what it drew: a
/// drawing that no longer matches it was changed by hand, so updating
/// leaves it alone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    pub frame: u32,
    pub drawing: Id,
    pub print: u64,
    /// Additional brush and layer details absent from the original geometry print.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_print: Option<u64>,
}

/// Points along each line, for comparing lines.
const SAMPLES: usize = 16;
/// Points around each paint zone's outline when blending.
const OUTLINE: usize = 64;
/// Past this cost, two lines aren't the same line (in key-box units).
const UNMATCHED: f32 = 0.3;

impl Tween {
    /// Where frame `frame` lies between the keys, 0 to 1, eased.
    pub fn progress(&self, frame: u32) -> f32 {
        let span = self.to_frame.saturating_sub(self.from_frame).max(1) as f32;
        let t = (frame.saturating_sub(self.from_frame) as f32 / span).clamp(0.0, 1.0);
        ease(t, self.ease[0], self.ease[1])
    }

    /// The frames that get an in-between.
    pub fn frames(&self) -> impl Iterator<Item = u32> + '_ {
        let step = self.step.max(1) as usize;
        (self.from_frame + self.step.max(1)..self.to_frame).step_by(step)
    }

    /// Is `drawing` one of these in-betweens?
    pub fn made_drawing(&self, drawing: Id) -> bool {
        self.made.iter().any(|m| m.drawing == drawing)
    }
}

/// Spacing: `out` slows the start, `into` the end (a cubic ease, which is
/// linear when both are 0).
fn ease(t: f32, out: f32, into: f32) -> f32 {
    let (out, into) = (out.clamp(0.0, 1.0), into.clamp(0.0, 1.0));
    // A cubic Bézier in time from (0,0) to (1,1), its handles pulled flat
    // at the slow end.
    let (p1, p2) = (1.0 / 3.0 * (1.0 - out), 1.0 - 1.0 / 3.0 * (1.0 - into));
    let u = 1.0 - t;
    3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
}

/// A fingerprint of a drawing's lines and paint, to tell whether it was
/// changed by hand since Symphony drew it.
pub fn print(d: &Drawing) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for s in &d.strokes {
        s.swatch.hash(&mut h);
        for p in &s.points {
            p.x.to_bits().hash(&mut h);
            p.y.to_bits().hash(&mut h);
            p.pressure.to_bits().hash(&mut h);
        }
    }
    for f in &d.fills {
        f.swatch.hash(&mut h);
        for c in &f.contours {
            for p in c {
                p[0].to_bits().hash(&mut h);
                p[1].to_bits().hash(&mut h);
            }
        }
    }
    h.finish()
}

// ---- Matching ------------------------------------------------------------

/// The box around a drawing's lines and paint: its centre and its size.
fn frame_of(d: &Drawing) -> ([f32; 2], f32) {
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    let points = d
        .strokes
        .iter()
        .flat_map(|s| s.points.iter().map(|p| [p.x, p.y]))
        .chain(
            d.fills
                .iter()
                .flat_map(|f| f.contours.iter().flatten().copied()),
        );
    for [x, y] in points {
        lo = [lo[0].min(x), lo[1].min(y)];
        hi = [hi[0].max(x), hi[1].max(y)];
    }
    if lo[0].is_infinite() || lo[0] > hi[0] {
        return ([0.0, 0.0], 1.0);
    }
    let size = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1e-3);
    ([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0], size)
}

/// Positions `n` evenly spaced along a polyline (by length).
fn along(points: &[[f32; 2]], n: usize, closed: bool) -> Vec<[f32; 2]> {
    let mut path = points.to_vec();
    if closed && points.len() > 1 {
        path.push(points[0]);
    }
    if path.is_empty() {
        return vec![[0.0, 0.0]; n];
    }
    if path.len() == 1 || n == 1 {
        return vec![path[0]; n];
    }
    let mut lengths = vec![0.0f32];
    for w in path.windows(2) {
        let d = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        lengths.push(lengths.last().unwrap_or(&0.0) + d);
    }
    let total = *lengths.last().unwrap_or(&0.0);
    // A closed outline doesn't repeat its start at the end.
    let count = if closed { n } else { n - 1 };
    (0..n)
        .map(|i| {
            let target = total * i as f32 / count.max(1) as f32;
            let k = lengths
                .partition_point(|&l| l < target)
                .clamp(1, path.len() - 1);
            let span = (lengths[k] - lengths[k - 1]).max(1e-9);
            let t = ((target - lengths[k - 1]) / span).clamp(0.0, 1.0);
            let (a, b) = (path[k - 1], path[k]);
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        })
        .collect()
}

fn length(points: &[[f32; 2]]) -> f32 {
    points
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

/// A line, ready to compare: its samples in its key's box, and length.
struct Shape {
    id: Id,
    swatch: Id,
    kind: u8,
    samples: Vec<[f32; 2]>,
    length: f32,
}

fn shapes(d: &Drawing, fills: bool) -> Vec<Shape> {
    let (centre, size) = frame_of(d);
    let norm = |p: [f32; 2]| [(p[0] - centre[0]) / size, (p[1] - centre[1]) / size];
    if fills {
        d.fills
            .iter()
            .filter_map(|f| {
                let outline: Vec<[f32; 2]> = f.contours.first()?.iter().map(|&p| norm(p)).collect();
                Some(Shape {
                    id: f.id,
                    swatch: f.swatch,
                    kind: 0,
                    length: length(&outline),
                    samples: along(&outline, SAMPLES, true),
                })
            })
            .collect()
    } else {
        d.strokes
            .iter()
            .map(|s| {
                let line: Vec<[f32; 2]> = s.points.iter().map(|p| norm([p.x, p.y])).collect();
                Shape {
                    id: s.id,
                    swatch: s.swatch,
                    kind: s.kind as u8,
                    length: length(&line),
                    samples: along(&line, SAMPLES, false),
                }
            })
            .collect()
    }
}

/// How unlike two lines are, and whether B's runs the other way.
fn cost(a: &Shape, b: &Shape, closed: bool) -> (f32, bool) {
    let mean = |reverse: bool| {
        if closed {
            // An outline can start anywhere: try every starting point.
            (0..SAMPLES)
                .map(|shift| {
                    (0..SAMPLES)
                        .map(|i| {
                            let j = if reverse {
                                (SAMPLES + shift - i) % SAMPLES
                            } else {
                                (i + shift) % SAMPLES
                            };
                            let (p, q) = (a.samples[i], b.samples[j]);
                            (p[0] - q[0]).hypot(p[1] - q[1])
                        })
                        .sum::<f32>()
                })
                .fold(f32::INFINITY, f32::min)
                / SAMPLES as f32
        } else {
            (0..SAMPLES)
                .map(|i| {
                    let j = if reverse { SAMPLES - 1 - i } else { i };
                    let (p, q) = (a.samples[i], b.samples[j]);
                    (p[0] - q[0]).hypot(p[1] - q[1])
                })
                .sum::<f32>()
                / SAMPLES as f32
        }
    };
    let (forward, backward) = (mean(false), mean(true));
    let reversed = backward < forward;
    let mut c = forward.min(backward);
    c += 0.1 * ((a.length.max(1e-4)) / (b.length.max(1e-4))).ln().abs();
    if a.swatch != b.swatch {
        c += 0.2;
    }
    if a.kind != b.kind {
        c += 0.2;
    }
    (c, reversed)
}

/// The cheapest one-to-one assignment of rows to columns (Hungarian
/// method on a square matrix). `assign[row] = column`.
fn hungarian(cost: &[Vec<f32>]) -> Vec<usize> {
    let n = cost.len();
    if n == 0 {
        return Vec::new();
    }
    // Potentials and the matching, 1-based as in the classic version.
    let mut u = vec![0.0f64; n + 1];
    let mut v = vec![0.0f64; n + 1];
    let mut p = vec![0usize; n + 1];
    let mut way = vec![0usize; n + 1];
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0;
        let mut minv = vec![f64::INFINITY; n + 1];
        let mut used = vec![false; n + 1];
        loop {
            used[j0] = true;
            let i0 = p[j0];
            let mut delta = f64::INFINITY;
            let mut j1 = 0;
            for j in 1..=n {
                if !used[j] {
                    let cur = f64::from(cost[i0 - 1][j - 1]) - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=n {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut assign = vec![0; n];
    for j in 1..=n {
        if p[j] > 0 {
            assign[p[j] - 1] = j - 1;
        }
    }
    assign
}

/// Match the lines and paint zones of `a` and `b`. Pinned pairs in
/// `keep` stay; everything else is matched afresh.
pub fn match_keys(a: &Drawing, b: &Drawing, keep: &[Pair]) -> Vec<Pair> {
    let mut pairs: Vec<Pair> = keep.iter().filter(|p| p.pinned).cloned().collect();
    pairs.extend(chain::infer(a, b, &pairs));
    for fill in [false, true] {
        let taken_a = |id: Id| {
            pairs
                .iter()
                .any(|p| p.fill == fill && p.members(false).any(|x| x == id))
        };
        let taken_b = |id: Id| {
            pairs
                .iter()
                .any(|p| p.fill == fill && p.members(true).any(|x| x == id))
        };
        let left: Vec<Shape> = shapes(a, fill)
            .into_iter()
            .filter(|s| !taken_a(s.id))
            .collect();
        let right: Vec<Shape> = shapes(b, fill)
            .into_iter()
            .filter(|s| !taken_b(s.id))
            .collect();
        // Square, padded with "unmatched" on both sides.
        let n = left.len() + right.len();
        let mut costs = vec![vec![UNMATCHED; n]; n];
        let mut reversed = vec![vec![false; right.len()]; left.len()];
        for (i, l) in left.iter().enumerate() {
            for (j, r) in right.iter().enumerate() {
                let (c, rev) = cost(l, r, fill);
                costs[i][j] = c;
                reversed[i][j] = rev;
            }
        }
        // A large rotation can fail the ordinary point-distance test. Rescue
        // only a unique same-swatch pair on the same art layer, and only if
        // the entire shape verifies. Pinned regions are absent from both lists.
        if fill {
            for (i, l) in left.iter().enumerate() {
                if costs[i][..right.len()].iter().any(|&c| c < UNMATCHED)
                    || left.iter().any(|s| s.id != l.id && s.swatch == l.swatch)
                {
                    continue;
                }
                let mut choices = right
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.swatch == l.swatch);
                let Some((j, r)) = choices.next() else {
                    continue;
                };
                if choices.next().is_some()
                    || costs[..left.len()].iter().any(|row| row[j] < UNMATCHED)
                {
                    continue;
                }
                let Some(fa) = a.fills.iter().find(|f| f.id == l.id) else {
                    continue;
                };
                let Some(fb) = b.fills.iter().find(|f| f.id == r.id) else {
                    continue;
                };
                if fa.art == fb.art && turning_fill(fa, fb, 1.).is_some() {
                    costs[i][j] = 0.;
                }
            }
        }
        // Two padding cells pairing with each other cost nothing.
        for row in costs.iter_mut().skip(left.len()) {
            for cell in row.iter_mut().skip(right.len()) {
                *cell = 0.0;
            }
        }
        let assign = hungarian(&costs);
        let mut matched_b = vec![false; right.len()];
        for (i, l) in left.iter().enumerate() {
            let j = assign[i];
            if j < right.len() && costs[i][j] < UNMATCHED {
                matched_b[j] = true;
                pairs.push(Pair {
                    parts: None,
                    a: Some(l.id),
                    b: Some(right[j].id),
                    fill,
                    reversed: reversed[i][j],
                    pinned: false,
                });
            } else {
                pairs.push(Pair {
                    parts: None,
                    a: Some(l.id),
                    b: None,
                    fill,
                    reversed: false,
                    pinned: false,
                });
            }
        }
        for (j, r) in right.iter().enumerate() {
            if !matched_b[j] {
                pairs.push(Pair {
                    parts: None,
                    a: None,
                    b: Some(r.id),
                    fill,
                    reversed: false,
                    pinned: false,
                });
            }
        }
    }
    pairs
}

// ---- Fixing matches by hand ------------------------------------------------
//
// Each returns the whole set matched again: the animator's pins stay, and
// every line they freed finds its best partner among what's left.

/// The pins in `pairs`, without the one at `skip` and without any pin on
/// line `a` of the first key or `b` of the second (of kind `fill`).
fn pins_without(
    pairs: &[Pair],
    skip: Option<usize>,
    fill: bool,
    a: Option<Id>,
    b: Option<Id>,
) -> Vec<Pair> {
    pairs
        .iter()
        .enumerate()
        .filter(|&(i, p)| {
            p.pinned
                && Some(i) != skip
                && !(p.fill == fill
                    && (p.members(false).any(|id| Some(id) == a)
                        || p.members(true).any(|id| Some(id) == b)))
        })
        .map(|(_, p)| p.clone())
        .collect()
}

/// Pair line (or paint zone) `ia` of key `a` with `ib` of key `b`, pinned
/// so matching again keeps it. Their old partners are matched afresh.
pub fn pin_pair(a: &Drawing, b: &Drawing, pairs: &[Pair], fill: bool, ia: Id, ib: Id) -> Vec<Pair> {
    let mut keep = pins_without(pairs, None, fill, Some(ia), Some(ib));
    let group = if fill {
        None
    } else {
        chain::pin(a, b, pairs, ia, ib)
    };
    if let Some(p) = group {
        keep.push(p);
    } else {
        let find = |d: &Drawing, id: Id| shapes(d, fill).into_iter().find(|s| s.id == id);
        let reversed = match (find(a, ia), find(b, ib)) {
            (Some(l), Some(r)) => cost(&l, &r, fill).1,
            _ => false,
        };
        keep.push(Pair {
            parts: None,
            a: Some(ia),
            b: Some(ib),
            fill,
            reversed,
            pinned: true,
        });
    }
    match_keys(a, b, &keep)
}

/// Part pair `i`: each of its lines draws off or on by itself, pinned so
/// matching again doesn't put them back together.
pub fn unpair(a: &Drawing, b: &Drawing, pairs: &[Pair], i: usize) -> Vec<Pair> {
    let Some(p) = pairs.get(i) else {
        return pairs.to_vec();
    };
    let mut keep = pins_without(pairs, Some(i), p.fill, p.a, p.b);
    for (side_a, side_b) in p
        .members(false)
        .map(|id| (Some(id), None))
        .chain(p.members(true).map(|id| (None, Some(id))))
    {
        if side_a.is_some() || side_b.is_some() {
            keep.push(Pair {
                parts: None,
                a: side_a,
                b: side_b,
                fill: p.fill,
                reversed: false,
                pinned: true,
            });
        }
    }
    match_keys(a, b, &keep)
}

/// Run pair `i`'s second line the other way round (pinned).
pub fn flip(a: &Drawing, b: &Drawing, pairs: &[Pair], i: usize) -> Vec<Pair> {
    let Some(p) = pairs.get(i) else {
        return pairs.to_vec();
    };
    let mut keep = pins_without(pairs, Some(i), p.fill, p.a, p.b);
    keep.push(Pair {
        reversed: !p.reversed,
        pinned: true,
        ..p.clone()
    });
    match_keys(a, b, &keep)
}

/// Forget the animator's choice for pair `i`: Symphony matches its lines
/// again like any other.
pub fn release(a: &Drawing, b: &Drawing, pairs: &[Pair], i: usize) -> Vec<Pair> {
    let Some(p) = pairs.get(i) else {
        return pairs.to_vec();
    };
    match_keys(a, b, &pins_without(pairs, Some(i), p.fill, p.a, p.b))
}

// ---- Blending --------------------------------------------------------------

/// A line's points resampled to `n` by length, every field blended.
fn resample(points: &[Point], n: usize) -> Vec<Point> {
    let xy: Vec<[f32; 2]> = points.iter().map(|p| [p.x, p.y]).collect();
    if points.is_empty() {
        return Vec::new();
    }
    let mut lengths = vec![0.0f32];
    for w in xy.windows(2) {
        lengths.push(lengths.last().unwrap_or(&0.0) + (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
    }
    let total = *lengths.last().unwrap_or(&0.0);
    (0..n)
        .map(|i| {
            if points.len() == 1 {
                return points[0];
            }
            let target = total * i as f32 / (n - 1).max(1) as f32;
            let k = lengths
                .partition_point(|&l| l < target)
                .clamp(1, points.len() - 1);
            let span = (lengths[k] - lengths[k - 1]).max(1e-9);
            let t = ((target - lengths[k - 1]) / span).clamp(0.0, 1.0);
            mix(&points[k - 1], &points[k], t)
        })
        .collect()
}

fn mix(a: &Point, b: &Point, t: f32) -> Point {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Point {
        x: l(a.x, b.x),
        y: l(a.y, b.y),
        pressure: l(a.pressure, b.pressure),
        width_offset: l(a.width_offset, b.width_offset),
        pen: if t < 0.5 { a.pen } else { b.pen },
    }
}

/// The middle `keep` share of a line (0: nothing, 1: all of it).
fn middle(points: &[Point], keep: f32) -> Vec<Point> {
    let keep = keep.clamp(0.0, 1.0);
    if keep <= 0.0 || points.len() < 2 {
        return Vec::new();
    }
    let n = points.len().max(8);
    let all = resample(points, n * 4);
    let cut = ((1.0 - keep) / 2.0 * (all.len() - 1) as f32).round() as usize;
    all[cut..all.len() - cut].to_vec()
}

#[derive(Clone, Copy)]
struct Bounds {
    min: [f32; 2],
    size: [f32; 2],
}

impl Bounds {
    fn of(points: &[[f32; 2]]) -> Option<Self> {
        let mut min = *points.first()?;
        let mut max = min;
        for p in points {
            for axis in 0..2 {
                if !p[axis].is_finite() {
                    return None;
                }
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        let size = [max[0] - min[0], max[1] - min[1]];
        size.iter()
            .all(|x| x.is_finite() && *x > 0.)
            .then_some(Self { min, size })
    }

    fn relative(self, p: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| (p[i] - self.min[i]) / self.size[i])
    }

    fn at(self, p: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| self.min[i] + p[i] * self.size[i])
    }
}

/// Preserve every corner on a moving shadow, including cutouts. Starting
/// vertex and winding may differ. Verify every edge before taking this path.
fn scaled_ring(a: &[[f32; 2]], b: &[[f32; 2]], t: f32) -> Option<Vec<[f32; 2]>> {
    let n = a.len();
    if n != b.len() || n == 0 {
        return None;
    }
    let anchor = |ring: &[[f32; 2]]| {
        (0..n)
            .min_by(|&i, &j| {
                ring[i][0]
                    .total_cmp(&ring[j][0])
                    .then_with(|| ring[i][1].total_cmp(&ring[j][1]))
            })
            .unwrap()
    };
    let (i, j) = (anchor(a), anchor(b));
    let (ba, bb) = (Bounds::of(a)?, Bounds::of(b)?);
    let map = |p| bb.at(ba.relative(p));
    for reverse in [false, true] {
        if (0..n).all(|k| {
            let p = map(a[(i + k) % n]);
            let q = b[if reverse {
                (j + n - k) % n
            } else {
                (j + k) % n
            }];
            (q[0] - p[0]).abs() < 0.0001 && (q[1] - p[1]).abs() < 0.0001
        }) {
            return Some(
                a.iter()
                    .map(|&p| {
                        let q = map(p);
                        [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]
                    })
                    .collect(),
            );
        }
    }
    None
}

fn blend_ring(a: &[[f32; 2]], b: &[[f32; 2]], t: f32) -> Vec<[f32; 2]> {
    if let Some(points) = scaled_ring(a, b, t) {
        return points;
    }
    // Resample each ring once, then compare circular offsets by index.
    let ra = along(a, OUTLINE, true);
    let rb = along(b, OUTLINE, true);
    let point = |i: usize, shift: usize, reverse: bool| {
        rb[if reverse {
            (OUTLINE + shift - i) % OUTLINE
        } else {
            (i + shift) % OUTLINE
        }]
    };
    let mut best = (f32::INFINITY, 0, false);
    for reverse in [false, true] {
        for shift in 0..OUTLINE {
            let d: f32 = ra
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let q = point(i, shift, reverse);
                    (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)
                })
                .sum();
            if d < best.0 {
                best = (d, shift, reverse);
            }
        }
    }
    ra.iter()
        .enumerate()
        .map(|(i, p)| {
            let q = point(i, best.1, best.2);
            [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]
        })
        .collect()
}

struct Cutout<'a> {
    ring: &'a [[f32; 2]],
    centre: [f32; 2],
    size: [f32; 2],
}

fn cutouts(fill: &Fill, parent: Bounds) -> Vec<Cutout<'_>> {
    let mut holes: Vec<_> = fill
        .contours
        .iter()
        .skip(1)
        .filter_map(|ring| {
            let bounds = Bounds::of(ring)?;
            let centre = parent.relative(bounds.at([0.5; 2]));
            let size = std::array::from_fn(|i| bounds.size[i] / parent.size[i]);
            (ring.len() >= 3 && centre.iter().chain(&size).all(|v| v.is_finite()))
                .then_some(Cutout { ring, centre, size })
        })
        .collect();
    holes.sort_by(|a, b| {
        a.centre[0]
            .total_cmp(&b.centre[0])
            .then_with(|| a.centre[1].total_cmp(&b.centre[1]))
    });
    holes
}

fn cutout_cost(a: &Cutout<'_>, b: &Cutout<'_>) -> f32 {
    let distance = (a.centre[0] - b.centre[0]).hypot(a.centre[1] - b.centre[1]);
    let size = (a.size[0] - b.size[0]).abs() + (a.size[1] - b.size[1]).abs();
    (distance + 0.35 * size).min(1.)
}

/// A common rotation is strong evidence only when it accounts for every
/// vertex, including the cutouts. Never infer a spin from the bounding box.
fn turning_fill(a: &Fill, b: &Fill, t: f32) -> Option<crate::math::Affine> {
    use crate::math::Affine;
    let (left, right) = (a.contours.first()?, b.contours.first()?);
    if left.len() < 3
        || left.len() != right.len()
        || a.contours.len() != b.contours.len()
        || a.contours.len() > 65
    {
        return None;
    }
    fn centre(ring: &[[f32; 2]]) -> [f32; 2] {
        std::array::from_fn(|i| {
            (ring.iter().map(|p| f64::from(p[i])).sum::<f64>() / ring.len() as f64) as f32
        })
    }
    let (ca, cb) = (centre(left), centre(right));
    let radius = |p: [f32; 2], c: [f32; 2]| (p[0] - c[0]).hypot(p[1] - c[1]);
    let (&p, ra) = left
        .iter()
        .map(|p| (p, radius(*p, ca)))
        .max_by(|x, y| x.1.total_cmp(&y.1))?;
    let rb = right.iter().map(|&p| radius(p, cb)).fold(0., f32::max);
    if ra < 1e-5 || rb < 1e-5 || !ra.is_finite() || !rb.is_finite() {
        return None;
    }
    let eps = (rb * 1e-5).max(0.0001);
    // Bound the number of possible correspondences on near-circular rings.
    let candidates = || right.iter().filter(|&&q| (radius(q, cb) - rb).abs() <= eps);
    if candidates().take(13).count() > 12 {
        return None;
    }
    let transform = |angle: f32, u: f32| {
        let scale = 1. + (rb / ra - 1.) * u;
        Affine::translate(ca[0] + (cb[0] - ca[0]) * u, ca[1] + (cb[1] - ca[1]) * u)
            .compose(Affine::rotate_deg(angle.to_degrees() * u))
            .compose(Affine::scale(scale, scale))
            .compose(Affine::translate(-ca[0], -ca[1]))
    };
    let apply = |m: Affine, [x, y]: [f32; 2]| <[f32; 2]>::from(m.apply(x, y));
    let fits = |m: Affine, src: &[[f32; 2]], dst: &[[f32; 2]]| {
        let n = src.len();
        if n < 3 || n != dst.len() {
            return false;
        }
        let start = apply(m, src[0]);
        let Some(j) = dst.iter().position(|&q| radius(start, q) <= eps) else {
            return false;
        };
        [false, true].into_iter().any(|reverse| {
            (1..n).all(|k| {
                let index = if reverse {
                    (j + n - k) % n
                } else {
                    (j + k) % n
                };
                radius(apply(m, src[k]), dst[index]) <= eps
            })
        })
    };
    let mut best: Option<f32> = None;
    let mut tied = false;
    for &q in candidates() {
        let (x, y) = (p[0] - ca[0], p[1] - ca[1]);
        let (u, v) = (q[0] - cb[0], q[1] - cb[1]);
        let angle = (x * v - y * u).atan2(x * u + y * v);
        let m = transform(angle, 1.);
        if !fits(m, left, right) {
            continue;
        }
        let mut taken = 0u64;
        if !a.contours[1..].iter().all(|hole| {
            let Some(j) = b.contours[1..]
                .iter()
                .enumerate()
                .position(|(j, r)| taken & (1 << j) == 0 && fits(m, hole, r))
            else {
                return false;
            };
            taken |= 1 << j;
            true
        }) {
            continue;
        }
        // A symmetric shape can imply more than one turn. Prefer the
        // shortest, but never choose clockwise vs anticlockwise on a tie.
        if angle.abs() < 1e-5 {
            return None;
        }
        match best {
            Some(old) if (old.abs() - angle.abs()).abs() < 1e-5 => {
                tied |= old.signum() != angle.signum();
            }
            Some(old) if old.abs() < angle.abs() => {}
            _ => {
                best = Some(angle);
                tied = false;
            }
        }
    }
    let angle = best?;
    if tied || (angle.abs() - std::f32::consts::PI).abs() < 1e-5 {
        return None;
    }
    Some(transform(angle, t))
}

/// Pair holes in the coordinate system of their parent shadow. A dummy
/// partner lets a hole close locally instead of sliding across the artwork.
fn blend_contours(a: &Fill, b: &Fill, t: f32) -> Option<Vec<Vec<[f32; 2]>>> {
    let (oa, ob) = (a.contours.first()?, b.contours.first()?);
    if let Some(m) = turning_fill(a, b, t) {
        return Some(
            a.contours
                .iter()
                .map(|ring| ring.iter().map(|p| m.apply(p[0], p[1]).into()).collect())
                .collect(),
        );
    }
    let mut out = vec![blend_ring(oa, ob, t)];
    if a.contours.len() == 1 && b.contours.len() == 1 {
        return Some(out);
    }
    let (Some(pa), Some(pb)) = (Bounds::of(oa), Bounds::of(ob)) else {
        return Some(out);
    };
    let left = cutouts(a, pa);
    let right = cutouts(b, pb);
    let n = left.len() + right.len();
    const LIMIT: f32 = 0.4;
    // Bound cubic assignment for heavily perforated artwork. The fallback
    // visits only the nearest neighbours in sorted horizontal order.
    let mut used = vec![false; right.len()];
    let assignment = if n <= 96 {
        let mut cost = vec![vec![0.; n]; n];
        for (i, row) in cost.iter_mut().enumerate() {
            for (j, c) in row.iter_mut().enumerate() {
                *c = match (left.get(i), right.get(j)) {
                    (Some(l), Some(r)) => cutout_cost(l, r),
                    (None, None) => 0.,
                    _ => LIMIT / 2.,
                };
            }
        }
        Some(hungarian(&cost))
    } else {
        None
    };
    fn close(out: &mut Vec<Vec<[f32; 2]>>, hole: &Cutout<'_>, other: Bounds, amount: f32) {
        if amount < 1. {
            let end = other.at(hole.centre);
            out.push(
                hole.ring
                    .iter()
                    .map(|p| {
                        [
                            p[0] + (end[0] - p[0]) * amount,
                            p[1] + (end[1] - p[1]) * amount,
                        ]
                    })
                    .collect(),
            );
        }
    }
    for (i, l) in left.iter().enumerate() {
        let candidate = if let Some(ref indices) = assignment {
            Some(indices[i])
        } else {
            let mid = right.partition_point(|r| r.centre < l.centre);
            (mid.saturating_sub(12)..(mid + 12).min(right.len()))
                .filter(|&j| !used[j])
                .min_by(|&j, &k| cutout_cost(l, &right[j]).total_cmp(&cutout_cost(l, &right[k])))
        };
        if let Some(j) = candidate.filter(|&j| j < right.len() && cutout_cost(l, &right[j]) < LIMIT)
        {
            used[j] = true;
            out.push(blend_ring(l.ring, right[j].ring, t));
        } else {
            close(&mut out, l, pb, t);
        }
    }
    for (j, r) in right.iter().enumerate() {
        if !used[j] {
            close(&mut out, r, pa, 1. - t);
        }
    }
    Some(out)
}

/// The in-between at `t` (0: `a`, 1: `b`) as lines and paint, with fresh
/// ids from `ids`.
pub fn blend(
    a: &Drawing,
    b: &Drawing,
    pairs: &[Pair],
    t: f32,
    ids: &mut IdGen,
) -> (Vec<Stroke>, Vec<Fill>) {
    let t = t.clamp(0.0, 1.0);
    fn stroke(d: &Drawing, id: Option<Id>) -> Option<&Stroke> {
        id.and_then(|id| d.strokes.iter().find(|s| s.id == id))
    }
    fn fill(d: &Drawing, id: Option<Id>) -> Option<&Fill> {
        id.and_then(|id| d.fills.iter().find(|f| f.id == id))
    }
    let mut strokes = Vec::new();
    let mut fills = Vec::new();
    // Lines in the first key's order, then those only in the second.
    let mut order: Vec<&Pair> = pairs.iter().filter(|p| !p.fill && p.a.is_some()).collect();
    order.sort_by_key(|p| a.strokes.iter().position(|s| Some(s.id) == p.a));
    order.extend(pairs.iter().filter(|p| !p.fill && p.a.is_none()));
    for pair in order {
        let made = match (stroke(a, pair.a), stroke(b, pair.b)) {
            (Some(sa), Some(sb)) => {
                let chain_a = pair.path(a, false);
                let chain_b = pair.path(b, true);
                let left = chain_a.as_deref().unwrap_or(&sa.points);
                let right = chain_b.as_deref().unwrap_or(&sb.points);
                let n = left.len().max(right.len()).max(8);
                let pa = resample(left, n);
                let mut pb = resample(right, n);
                if pair.reversed {
                    pb.reverse();
                }
                let l = |x: f32, y: f32| x + (y - x) * t;
                Stroke {
                    id: ids.fresh(),
                    min_width: l(sa.min_width, sb.min_width),
                    max_width: l(sa.max_width, sb.max_width),
                    points: pa.iter().zip(&pb).map(|(p, q)| mix(p, q, t)).collect(),
                    shape: Vec::new(),
                    ..sa.clone()
                }
            }
            (Some(sa), None) => Stroke {
                id: ids.fresh(),
                points: middle(&sa.points, 1.0 - t),
                shape: Vec::new(),
                ..sa.clone()
            },
            (None, Some(sb)) => Stroke {
                id: ids.fresh(),
                points: middle(&sb.points, t),
                shape: Vec::new(),
                ..sb.clone()
            },
            (None, None) => continue,
        };
        if made.points.len() >= 2 {
            strokes.push(made);
        }
    }
    for pair in pairs.iter().filter(|p| p.fill) {
        let (fa, fb) = (fill(a, pair.a), fill(b, pair.b));
        let made = match (fa, fb) {
            (Some(fa), Some(fb)) => {
                let Some(contours) = blend_contours(fa, fb, t) else {
                    continue;
                };
                Fill {
                    id: ids.fresh(),
                    linked: None,
                    contours,
                    ..fa.clone()
                }
            }
            // Paint only in one key shows in the half nearer it.
            (Some(only), None) if t < 0.5 => Fill {
                id: ids.fresh(),
                linked: None,
                ..only.clone()
            },
            (None, Some(only)) if t >= 0.5 => Fill {
                id: ids.fresh(),
                linked: None,
                ..only.clone()
            },
            _ => continue,
        };
        fills.push(made);
    }
    (strokes, fills)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stroke::{ArtLayer, StrokeKind, Tips};

    fn line(id: u64, points: &[[f32; 2]]) -> Stroke {
        Stroke {
            id: Id(id),
            kind: StrokeKind::Brush,
            art: ArtLayer::default(),
            swatch: Id(1),
            min_width: 2.0,
            max_width: 4.0,
            points: points
                .iter()
                .map(|&[x, y]| Point {
                    x,
                    y,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                })
                .collect(),
            tips: Tips::default(),
            texture: None,
            shape: Vec::new(),
        }
    }

    fn drawing(id: u64, strokes: Vec<Stroke>) -> Drawing {
        Drawing {
            id: Id(id),
            column: Id(0),
            name: id.to_string(),
            strokes,
            fills: Vec::new(),
            image: None,
            paint: Vec::new(),
            text: Vec::new(),
        }
    }

    #[test]
    fn short_marks_match_one_line_in_both_directions_without_changing_keys() {
        let a = drawing(
            1,
            vec![
                line(13, &[[19., 0.], [30., 0.]]),
                line(11, &[[0., 0.], [9., 0.]]),
                line(12, &[[20., 0.], [10., 0.]]),
            ],
        );
        let b = drawing(2, vec![line(21, &[[30., 20.], [0., 20.]])]);
        for (from, to) in [(&a, &b), (&b, &a)] {
            let before = (from.clone(), to.clone());
            let pairs = match_keys(from, to, &[]);
            assert_eq!(pairs.len(), 1);
            assert!(pairs[0].is_chain());
            let json = serde_json::to_string(&pairs).unwrap();
            let saved: Vec<Pair> = serde_json::from_str(&json).unwrap();
            assert_eq!(saved, pairs);
            let (lines, _) = blend(from, to, &saved, 0.5, &mut IdGen::default());
            assert_eq!(lines.len(), 1);
            let p = &lines[0].points;
            assert!((p[0].x - p.last().unwrap().x).abs() > 29.99);
            assert!(p.iter().all(|q| (q.y - 10.).abs() < 0.001));
            assert_eq!((&before.0, &before.1), (from, to));
            let pinned = pin_pair(
                from,
                to,
                &pairs,
                false,
                pairs[0].a.unwrap(),
                pairs[0].b.unwrap(),
            );
            assert_eq!(pinned.len(), 1);
            assert!(pinned[0].is_chain() && pinned[0].pinned);
            let flipped = flip(from, to, &pairs, 0);
            assert_eq!(flipped.len(), 1);
            assert!(flipped[0].pinned && flipped[0].is_chain());
            let parted = unpair(from, to, &pairs, 0);
            assert_eq!(parted.len(), 4);
            assert!(parted.iter().all(|p| p.pinned && !p.is_chain()));
        }
    }

    #[test]
    fn different_fragment_counts_follow_a_curve_and_manual_pins_win() {
        let a = drawing(
            1,
            vec![
                line(1, &[[0., 0.], [10., 1.]]),
                line(2, &[[10., 1.], [20., 4.]]),
                line(3, &[[20., 4.], [30., 9.]]),
            ],
        );
        let b = drawing(
            2,
            vec![
                line(4, &[[0., 10.], [15., 12.]]),
                line(5, &[[15., 12.], [30., 19.]]),
            ],
        );
        let pairs = match_keys(&a, &b, &[]);
        assert_eq!(pairs.len(), 1);
        assert!(pairs[0].is_chain());
        let pinned = pin_pair(&a, &b, &pairs, false, Id(2), Id(4));
        assert!(pinned
            .iter()
            .any(|p| p.pinned && p.a == Some(Id(2)) && p.b == Some(Id(4))));
        assert_eq!(
            pinned
                .iter()
                .flat_map(|p| p.members(false))
                .filter(|&x| x == Id(2))
                .count(),
            1
        );
    }

    #[test]
    fn separate_marks_stay_separate_at_forks_gaps_corners_and_style_changes() {
        let whole = drawing(2, vec![line(21, &[[0., 10.], [20., 10.]])]);
        let first = line(1, &[[0., 0.], [10., 0.]]);
        let second = line(2, &[[10., 0.], [20., 0.]]);
        let mut coloured = second.clone();
        coloured.swatch = Id(9);
        let mut other_art = second.clone();
        other_art.art = ArtLayer::Overlay;
        let mut erased = second.clone();
        erased.shape.push(block(1., 1., 2.));
        for others in [
            vec![second, line(3, &[[10., 0.], [20., 1.]])],
            vec![coloured],
            vec![other_art],
            vec![erased],
            vec![line(2, &[[15., 0.], [20., 0.]])],
            vec![line(2, &[[10., 0.], [10., 10.]])],
        ] {
            let mut lines = vec![first.clone()];
            lines.extend(others);
            assert!(!match_keys(&drawing(1, lines), &whole, &[])
                .iter()
                .any(Pair::is_chain));
        }
    }

    /// A face: a head outline and two eyes, moved by `dx`.
    fn face(id: u64, dx: f32, order: [u64; 3]) -> Drawing {
        let head = line(
            order[0],
            &[
                [-50.0 + dx, 0.0],
                [0.0 + dx, -50.0],
                [50.0 + dx, 0.0],
                [0.0 + dx, 50.0],
            ],
        );
        let left = line(order[1], &[[-20.0 + dx, -10.0], [-10.0 + dx, -10.0]]);
        let right = line(order[2], &[[10.0 + dx, -10.0], [20.0 + dx, -10.0]]);
        drawing(id, vec![head, left, right])
    }

    fn partner(pairs: &[Pair], a: u64) -> Option<Id> {
        pairs.iter().find(|p| p.a == Some(Id(a))).and_then(|p| p.b)
    }

    #[test]
    fn lines_find_their_partners_whatever_order_they_were_drawn_in() {
        let a = face(1, 0.0, [10, 11, 12]);
        // In B the eyes were drawn first, and the head last.
        let mut b = face(2, 30.0, [20, 21, 22]);
        b.strokes.rotate_left(1);
        let pairs = match_keys(&a, &b, &[]);
        assert_eq!(partner(&pairs, 10), Some(Id(20)));
        assert_eq!(partner(&pairs, 11), Some(Id(21)));
        assert_eq!(partner(&pairs, 12), Some(Id(22)));
    }

    #[test]
    fn a_line_drawn_backwards_matches_reversed_and_doesnt_flip() {
        let a = drawing(1, vec![line(10, &[[0.0, 0.0], [100.0, 0.0]])]);
        let b = drawing(2, vec![line(20, &[[100.0, 20.0], [0.0, 20.0]])]);
        let pairs = match_keys(&a, &b, &[]);
        assert!(pairs[0].reversed);
        let (strokes, _) = blend(&a, &b, &pairs, 0.5, &mut IdGen::default());
        let first = strokes[0].points.first().unwrap();
        assert!((first.x - 0.0).abs() < 1e-3 && (first.y - 10.0).abs() < 1e-3);
    }

    #[test]
    fn the_middle_in_between_lies_halfway() {
        let a = face(1, 0.0, [10, 11, 12]);
        let b = face(2, 40.0, [20, 21, 22]);
        let pairs = match_keys(&a, &b, &[]);
        let (strokes, _) = blend(&a, &b, &pairs, 0.5, &mut IdGen::default());
        assert_eq!(strokes.len(), 3);
        // The left eye starts at x -20 in A and 20 in B.
        let eye = &strokes[1];
        assert!((eye.points[0].x - 0.0).abs() < 1e-3, "{}", eye.points[0].x);
    }

    #[test]
    fn a_line_only_in_one_key_draws_on_or_off() {
        let a = face(1, 0.0, [10, 11, 12]);
        let mut b = face(2, 0.0, [20, 21, 22]);
        // A mouth, only in B, far from everything else.
        b.strokes.push(line(23, &[[-15.0, 30.0], [15.0, 30.0]]));
        let pairs = match_keys(&a, &b, &[]);
        assert!(pairs.iter().any(|p| p.a.is_none() && p.b == Some(Id(23))));
        let mouth_at = |t: f32| {
            let (strokes, _) = blend(&a, &b, &pairs, t, &mut IdGen::default());
            strokes
                .iter()
                .find(|s| s.points.iter().all(|p| (p.y - 30.0).abs() < 1e-3))
                .map(|s| (s.points.last().unwrap().x - s.points[0].x).abs())
        };
        assert_eq!(mouth_at(0.0), None);
        let half = mouth_at(0.5).expect("half drawn on");
        assert!((half - 15.0).abs() < 1.5, "{half}");
    }

    #[test]
    fn a_pinned_pair_stays_even_when_another_would_be_cheaper() {
        let a = face(1, 0.0, [10, 11, 12]);
        let b = face(2, 0.0, [20, 21, 22]);
        let pin = Pair {
            parts: None,
            a: Some(Id(11)),
            b: Some(Id(22)),
            fill: false,
            reversed: false,
            pinned: true,
        };
        let pairs = match_keys(&a, &b, &[pin]);
        assert_eq!(partner(&pairs, 11), Some(Id(22)));
        // Nothing else takes the pinned line.
        assert_eq!(pairs.iter().filter(|p| p.b == Some(Id(22))).count(), 1);
    }

    #[test]
    fn fixing_a_match_by_hand_pins_it_and_rematches_the_rest() {
        let a = face(1, 0.0, [10, 11, 12]);
        let b = face(2, 0.0, [20, 21, 22]);
        let pairs = match_keys(&a, &b, &[]);
        // Pair the left eye with the right one by hand. The right eye in
        // A is too far from the left one in B to pair by itself, so it
        // draws off, and the left eye in B draws on.
        let fixed = pin_pair(&a, &b, &pairs, false, Id(11), Id(22));
        assert_eq!(partner(&fixed, 11), Some(Id(22)));
        assert!(fixed.iter().any(|p| p.a == Some(Id(11)) && p.pinned));
        assert_eq!(partner(&fixed, 12), None);
        assert!(fixed.iter().any(|p| p.a.is_none() && p.b == Some(Id(21))));
        assert_eq!(fixed.iter().filter(|p| p.b == Some(Id(22))).count(), 1);
        // Parting them keeps them apart when matching again.
        let i = fixed.iter().position(|p| p.a == Some(Id(11))).unwrap();
        let parted = unpair(&a, &b, &fixed, i);
        assert_eq!(partner(&parted, 11), None);
        assert!(parted
            .iter()
            .any(|p| p.a.is_none() && p.b == Some(Id(22)) && p.pinned));
        let again = match_keys(&a, &b, &parted);
        assert_eq!(partner(&again, 11), None);
        // Letting Symphony choose puts the natural pair back.
        let i = again.iter().position(|p| p.a == Some(Id(11))).unwrap();
        let chosen = release(&a, &b, &again, i);
        let j = chosen
            .iter()
            .position(|p| p.b == Some(Id(22)) && p.a.is_none());
        let chosen = match j {
            Some(j) => release(&a, &b, &chosen, j),
            None => chosen,
        };
        assert_eq!(partner(&chosen, 11), Some(Id(21)));
    }

    #[test]
    fn flipping_a_pair_turns_its_second_line_round() {
        let a = drawing(1, vec![line(10, &[[0.0, 0.0], [100.0, 0.0]])]);
        let b = drawing(2, vec![line(20, &[[0.0, 20.0], [100.0, 20.0]])]);
        let pairs = match_keys(&a, &b, &[]);
        assert!(!pairs[0].reversed);
        let flipped = flip(&a, &b, &pairs, 0);
        assert!(flipped[0].reversed && flipped[0].pinned);
        let (strokes, _) = blend(&a, &b, &flipped, 0.5, &mut IdGen::default());
        // Halfway, the line's start has come halfway to B's far end.
        assert!((strokes[0].points[0].x - 50.0).abs() < 1e-3);
    }

    fn block(x: f32, y: f32, size: f32) -> Vec<[f32; 2]> {
        vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size]]
    }

    fn shadow(holes: Vec<Vec<[f32; 2]>>) -> Fill {
        let mut contours = vec![block(0., 0., 100.)];
        contours.extend(holes);
        Fill {
            id: Id(1),
            swatch: Id(2),
            art: ArtLayer::default(),
            linked: None,
            contours,
        }
    }

    fn turned(a: &Fill, degrees: f32, scale: f32, dx: f32) -> Fill {
        let mut b = a.clone();
        let (s, c) = degrees.to_radians().sin_cos();
        for ring in &mut b.contours {
            for p in ring.iter_mut() {
                let [x, y] = p.map(|v| (v - 50.) * scale);
                *p = [50. + dx + c * x - s * y, 50. + s * x + c * y];
            }
            ring.reverse();
            ring.rotate_left(1);
        }
        b.contours[1..].reverse();
        b.id = Id(42);
        b
    }

    #[test]
    fn cutouts_disambiguate_a_turn_and_travel_on_the_same_arc() {
        let a = shadow(vec![block(17., 28., 8.), block(65., 65., 12.)]);
        for angle in [90., -90., 127.] {
            let b = turned(&a, angle, 1.5, 200.);
            for step in 1..10 {
                let t = step as f32 / 10.;
                let actual = blend_contours(&a, &b, t).unwrap();
                let expected = turned(&a, angle * t, 1. + 0.5 * t, 200. * t);
                assert_eq!(actual.len(), 3);
                for (ring, reference) in actual.iter().zip([0, 2, 1].map(|i| &expected.contours[i]))
                {
                    assert_eq!(ring.len(), 4);
                    for p in ring {
                        assert!(reference
                            .iter()
                            .any(|q| (p[0] - q[0]).hypot(p[1] - q[1]) < 0.001));
                    }
                }
            }
        }
    }

    #[test]
    fn symmetric_or_deforming_shadows_do_not_force_a_rotation() {
        let a = shadow(vec![]);
        assert!(turning_fill(&a, &turned(&a, 45., 1., 0.), 0.5).is_none());
        let a = shadow(vec![block(7., 20., 9.)]);
        assert!(turning_fill(&a, &turned(&a, 180., 1., 0.), 0.5).is_none());
        let mut b = turned(&a, 55., 1., 0.);
        b.contours[1][0][0] += 1.;
        assert!(turning_fill(&a, &b, 0.5).is_none());
    }

    #[test]
    fn concave_shadow_keeps_its_edges_through_the_full_match_pipeline() {
        let mut a = drawing(1, Vec::new());
        let mut f = shadow(vec![]);
        f.contours[0] = vec![
            [0., 0.],
            [100., 0.],
            [55., 50.],
            [100., 100.],
            [0., 100.],
            [45., 50.],
        ];
        let mut b = drawing(2, Vec::new());
        b.fills.push(turned(&f, 68., 1., 35.));
        a.fills.push(f);
        let pairs = match_keys(&a, &b, &[]);
        let (_, fills) = blend(&a, &b, &pairs, 0.5, &mut IdGen::default());
        assert_eq!(fills.len(), 1);
        let points = &fills[0].contours[0];
        assert_eq!(pairs.len(), 1);
        assert_eq!(points.len(), 6);
        assert!(
            ((points[1][0] - points[0][0]).hypot(points[1][1] - points[0][1]) - 100.).abs() < 0.001
        );
        assert!((points[1][1] - points[0][1] - 100. * 34f32.to_radians().sin()).abs() < 0.001);
    }

    #[test]
    fn shadow_cutouts_follow_parent_translation_and_stretch_in_any_order() {
        let a = shadow(vec![block(10., 20., 10.), block(75., 50., 10.)]);
        let mut b = a.clone();
        b.contours.swap(1, 2);
        for ring in &mut b.contours {
            ring.reverse();
            ring.rotate_left(1);
            for p in ring {
                p[0] = p[0] * 2. + 300.;
                p[1] = p[1] * 0.5 - 50.;
            }
        }
        for step in 0..=10 {
            let t = step as f32 / 10.;
            let mut result = a.clone();
            result.contours = blend_contours(&a, &b, t).unwrap();
            assert!(result.contours.iter().all(|r| r.len() == 4));
            for (x, y, paint) in [(15., 25., false), (80., 55., false), (50., 40., true)] {
                assert_eq!(
                    result.contains(x * (1. + t) + 300. * t, y * (1. - 0.5 * t) - 50. * t),
                    paint
                );
            }
        }
    }

    #[test]
    fn losing_one_hole_keeps_the_others_open() {
        let a = shadow(vec![block(10., 20., 10.), block(75., 50., 10.)]);
        let b = shadow(vec![block(75., 50., 10.)]);
        let mut result = a.clone();
        result.contours = blend_contours(&a, &b, 0.5).unwrap();
        assert!(!result.contains(76., 51.));
        assert!(!result.contains(15., 25.));
        assert!(result.contains(11., 21.));
        assert_eq!(blend_contours(&a, &b, 1.).unwrap().len(), 2);
        assert_eq!(blend_contours(&b, &a, 0.).unwrap().len(), 2);
    }

    #[test]
    fn dense_vertical_cutouts_do_not_depend_on_storage_order() {
        let a = shadow((0..80).map(|i| block(10., i as f32, 0.5)).collect());
        let mut b = a.clone();
        b.contours[1..].reverse();
        assert_eq!(blend_contours(&a, &b, 0.5).unwrap(), a.contours);
    }

    #[test]
    fn sharp_shadow_preserves_vertices_after_winding_and_start_change() {
        let a = [[0., 0.], [22., 3.], [0.25, 4.], [0., 17.]];
        let mut b = a.map(|[x, y]| [x + 18., y - 2.]);
        b.reverse();
        b.rotate_left(2);
        assert_eq!(blend_ring(&a, &b, 0.5), a.map(|[x, y]| [x + 9., y - 1.]));
        b[1][0] += 1.;
        assert!(scaled_ring(&a, &b, 0.5).is_none());
        assert_eq!(blend_ring(&a, &b, 0.5).len(), OUTLINE);
    }

    #[test]
    fn paint_zones_blend_their_outlines() {
        let square = |id: u64, dx: f32, start: usize| {
            let mut corners = vec![
                [0.0 + dx, 0.0],
                [10.0 + dx, 0.0],
                [10.0 + dx, 10.0],
                [0.0 + dx, 10.0],
            ];
            corners.rotate_left(start);
            Fill {
                id: Id(id),
                swatch: Id(1),
                art: ArtLayer::default(),
                linked: None,
                contours: vec![corners],
            }
        };
        let mut a = drawing(1, Vec::new());
        a.fills.push(square(10, 0.0, 0));
        let mut b = drawing(2, Vec::new());
        // Moved right, and its outline starts at another corner.
        b.fills.push(square(20, 20.0, 2));
        let pairs = match_keys(&a, &b, &[]);
        assert_eq!(
            pairs.iter().find(|p| p.fill).and_then(|p| p.b),
            Some(Id(20))
        );
        let (_, fills) = blend(&a, &b, &pairs, 0.5, &mut IdGen::default());
        let xs: Vec<f32> = fills[0].contours[0].iter().map(|p| p[0]).collect();
        let (lo, hi) = (
            xs.iter().copied().fold(f32::INFINITY, f32::min),
            xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        );
        // Halfway, and still a 10-wide square, not crossed over itself.
        assert!(
            (lo - 10.0).abs() < 0.5 && (hi - 20.0).abs() < 0.5,
            "{lo} {hi}"
        );
    }

    #[test]
    fn easing_slows_the_ends_but_keeps_them_in_place() {
        assert_eq!(ease(0.0, 1.0, 1.0), 0.0);
        assert!((ease(1.0, 1.0, 1.0) - 1.0).abs() < 1e-6);
        assert!((ease(0.5, 0.0, 0.0) - 0.5).abs() < 1e-6);
        assert!(ease(0.2, 1.0, 0.0) < 0.2);
    }

    #[test]
    fn in_betweens_go_on_twos_between_the_keys() {
        let tween = Tween {
            id: Id(1),
            column: Id(2),
            from: Id(3),
            to: Id(4),
            from_frame: 1,
            to_frame: 9,
            step: 2,
            ease: [0.0, 0.0],
            pairs: Vec::new(),
            made: Vec::new(),
        };
        assert_eq!(tween.frames().collect::<Vec<_>>(), vec![3, 5, 7]);
        assert_eq!(tween.progress(5), 0.5);
    }
}
