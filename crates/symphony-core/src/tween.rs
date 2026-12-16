//! In-betweens drawn by Symphony between two key drawings (see
//! docs/plans/inbetweening.md): which line in one key becomes which in the
//! other, and the drawings between them. Deterministic maths only.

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
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pair {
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
    let mut pairs: Vec<Pair> = keep.iter().filter(|p| p.pinned).copied().collect();
    for fill in [false, true] {
        let taken_a = |id: Id| pairs.iter().any(|p| p.fill == fill && p.a == Some(id));
        let taken_b = |id: Id| pairs.iter().any(|p| p.fill == fill && p.b == Some(id));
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
                    a: Some(l.id),
                    b: Some(right[j].id),
                    fill,
                    reversed: reversed[i][j],
                    pinned: false,
                });
            } else {
                pairs.push(Pair {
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
                && !(p.fill == fill && ((a.is_some() && p.a == a) || (b.is_some() && p.b == b)))
        })
        .map(|(_, p)| *p)
        .collect()
}

/// Pair line (or paint zone) `ia` of key `a` with `ib` of key `b`, pinned
/// so matching again keeps it. Their old partners are matched afresh.
pub fn pin_pair(a: &Drawing, b: &Drawing, pairs: &[Pair], fill: bool, ia: Id, ib: Id) -> Vec<Pair> {
    let find = |d: &Drawing, id: Id| shapes(d, fill).into_iter().find(|s| s.id == id);
    let reversed = match (find(a, ia), find(b, ib)) {
        (Some(l), Some(r)) => cost(&l, &r, fill).1,
        _ => false,
    };
    let mut keep = pins_without(pairs, None, fill, Some(ia), Some(ib));
    keep.push(Pair {
        a: Some(ia),
        b: Some(ib),
        fill,
        reversed,
        pinned: true,
    });
    match_keys(a, b, &keep)
}

/// Part pair `i`: each of its lines draws off or on by itself, pinned so
/// matching again doesn't put them back together.
pub fn unpair(a: &Drawing, b: &Drawing, pairs: &[Pair], i: usize) -> Vec<Pair> {
    let Some(&p) = pairs.get(i) else {
        return pairs.to_vec();
    };
    let mut keep = pins_without(pairs, Some(i), p.fill, p.a, p.b);
    for (side_a, side_b) in [(p.a, None), (None, p.b)] {
        if side_a.is_some() || side_b.is_some() {
            keep.push(Pair {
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
    let Some(&p) = pairs.get(i) else {
        return pairs.to_vec();
    };
    let mut keep = pins_without(pairs, Some(i), p.fill, p.a, p.b);
    keep.push(Pair {
        reversed: !p.reversed,
        pinned: true,
        ..p
    });
    match_keys(a, b, &keep)
}

/// Forget the animator's choice for pair `i`: Symphony matches its lines
/// again like any other.
pub fn release(a: &Drawing, b: &Drawing, pairs: &[Pair], i: usize) -> Vec<Pair> {
    let Some(&p) = pairs.get(i) else {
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

/// Preserve every corner on a moving shadow, including cutouts. Starting
/// vertex and winding may differ. Verify every edge before taking this path.
fn translated(a: &[[f32; 2]], b: &[[f32; 2]], t: f32) -> Option<Vec<[f32; 2]>> {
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
    let dx = b[j][0] - a[i][0];
    let dy = b[j][1] - a[i][1];
    for reverse in [false, true] {
        if (0..n).all(|k| {
            let p = a[(i + k) % n];
            let q = b[if reverse {
                (j + n - k) % n
            } else {
                (j + k) % n
            }];
            (q[0] - p[0] - dx).abs() < 0.0001 && (q[1] - p[1] - dy).abs() < 0.0001
        }) {
            return Some(a.iter().map(|p| [p[0] + dx * t, p[1] + dy * t]).collect());
        }
    }
    None
}

fn blend_ring(a: &[[f32; 2]], b: &[[f32; 2]], t: f32) -> Vec<[f32; 2]> {
    if let Some(points) = translated(a, b, t) {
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
                let n = sa.points.len().max(sb.points.len()).max(8);
                let pa = resample(&sa.points, n);
                let mut pb = resample(&sb.points, n);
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
                let (Some(oa), Some(ob)) = (fa.contours.first(), fb.contours.first()) else {
                    continue;
                };
                let mut contours = vec![blend_ring(oa, ob, t)];
                if fa.contours.len() == fb.contours.len() {
                    for (ha, hb) in fa.contours[1..].iter().zip(&fb.contours[1..]) {
                        contours.push(blend_ring(ha, hb, t));
                    }
                }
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

    #[test]
    fn sharp_shadow_preserves_vertices_after_winding_and_start_change() {
        let a = [[0., 0.], [22., 3.], [0.25, 4.], [0., 17.]];
        let mut b = a.map(|[x, y]| [x + 18., y - 2.]);
        b.reverse();
        b.rotate_left(2);
        assert_eq!(blend_ring(&a, &b, 0.5), a.map(|[x, y]| [x + 9., y - 1.]));
        b[1][0] += 1.;
        assert!(translated(&a, &b, 0.5).is_none());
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
