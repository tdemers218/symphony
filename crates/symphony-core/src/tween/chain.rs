//! Infer a continuous line for matching only. Never edit the two keys.
use super::{along, cost, frame_of, length, mix, Drawing, Id, Pair, Point, Shape, Stroke, SAMPLES};
use std::collections::{HashMap, HashSet};

pub type Parts = Vec<(Id, bool)>;

#[derive(Clone, Copy)]
struct End {
    point: Point,
    outward: [f32; 2],
    reach: f32,
}

fn end(s: &Stroke, last: bool) -> Option<End> {
    if !s.shape.is_empty() || s.kind == crate::stroke::StrokeKind::Invisible {
        return None;
    }
    let at = |i| s.points[if last { s.points.len() - 1 - i } else { i }];
    let point = *if last {
        s.points.last()?
    } else {
        s.points.first()?
    };
    let width = s.max_width.max(0.01);
    let mut direction = None;
    let mut len = 0.;
    for i in 1..s.points.len() {
        let p = at(i);
        let (x, y) = (point.x - p.x, point.y - p.y);
        len = x.hypot(y);
        if len > 0.001 && direction.is_none() && (len >= width * 0.6 || i + 1 == s.points.len()) {
            direction = Some([x / len, y / len]);
        }
        if len >= width * 4. {
            break;
        }
    }
    Some(End {
        point,
        outward: direction?,
        reach: (width * 1.3).min(len * 0.3),
    })
}

fn continues(a: End, b: End) -> bool {
    let dx = b.point.x - a.point.x;
    let dy = b.point.y - a.point.y;
    let r = a.reach.min(b.reach);
    let [x, y] = a.outward;
    let [u, v] = b.outward;
    r > 0.
        && dx.hypot(dy) <= r
        && x * u + y * v < -0.88
        && (dx * y - dy * x).abs().max((dx * v - dy * u).abs()) <= r * 0.32
}

fn groups(d: &Drawing, taken: &HashSet<Id>) -> Vec<Parts> {
    let mut ends = Vec::new();
    for s in &d.strokes {
        for last in [false, true] {
            ends.push(if taken.contains(&s.id) {
                None
            } else {
                end(s, last)
            });
        }
    }
    // Only mutually unique continuations. Reject branches and cycles.
    let mut next = vec![None; ends.len()];
    let mut sorted: Vec<_> = ends
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.map(|e| (i, e)))
        .collect();
    sorted.sort_by(|(_, a), (_, b)| a.point.x.total_cmp(&b.point.x));
    for (i, e) in ends.iter().enumerate() {
        let Some(e) = e else { continue };
        let a = &d.strokes[i / 2];
        let lo = sorted.partition_point(|(_, f)| f.point.x < e.point.x - e.reach);
        for &(j, f) in &sorted[lo..] {
            if f.point.x > e.point.x + e.reach {
                break;
            }
            if i / 2 == j / 2 || !continues(*e, f) {
                continue;
            }
            let b = &d.strokes[j / 2];
            if a.art != b.art
                || a.kind != b.kind
                || a.swatch != b.swatch
                || a.texture != b.texture
                || a.max_width.min(b.max_width) < 0.65 * a.max_width.max(b.max_width)
            {
                continue;
            }
            if next[i].is_some() {
                next[i] = None;
                break;
            }
            next[i] = Some(j);
        }
    }
    let link = |i: usize| next[i].filter(|&j| next[j] == Some(i));
    let mut used = vec![false; d.strokes.len()];
    let mut result = Vec::new();
    for start in 0..ends.len() {
        if used[start / 2] || link(start).is_some() || taken.contains(&d.strokes[start / 2].id) {
            continue;
        }
        let mut parts = Vec::new();
        let mut i = start;
        while !used[i / 2] {
            used[i / 2] = true;
            parts.push((d.strokes[i / 2].id, i % 2 == 1));
            let Some(j) = link(i ^ 1) else {
                break;
            };
            i = j;
        }
        result.push(parts);
    }
    result
}

// Replace the seam with one pressure-aware sample. Trim samples that
// double back across a small overlap before appending the next piece.
fn join(parts: &Parts, index: &HashMap<Id, &Stroke>) -> Option<Vec<Point>> {
    let mut out: Vec<Point> = Vec::new();
    for &(id, back) in parts {
        let stroke = index.get(&id)?;
        let start = out.len();
        if back {
            out.extend(stroke.points.iter().rev().copied());
        } else {
            out.extend_from_slice(&stroke.points);
        }
        if start == 0 || out.len() <= start {
            continue;
        }
        let seam = mix(&out[start - 1], &out[start], 0.5);
        let (dx, dy) = (
            out[start - 1].x - out[start].x,
            out[start - 1].y - out[start].y,
        );
        let dot = |p: &Point| (p.x - seam.x) * dx + (p.y - seam.y) * dy;
        let mut lo = start - 1;
        let mut hi = start + 1;
        if lo > 0 && dot(&out[lo - 1]) < dot(&out[lo]) {
            while lo > 1 && dot(&out[lo - 1]) >= 0. {
                lo -= 1;
            }
            while hi + 1 < out.len() && dot(&out[hi]) <= 0. {
                hi += 1;
            }
        }
        out.splice(lo..hi, [seam]);
    }
    Some(out)
}

impl Pair {
    pub fn is_chain(&self) -> bool {
        self.parts.is_some()
    }
    pub fn path(&self, d: &Drawing, second: bool) -> Option<Vec<Point>> {
        let parts = &self.parts.as_ref()?[usize::from(second)];
        let index = d.strokes.iter().map(|s| (s.id, s)).collect();
        join(parts, &index)
    }

    pub(super) fn members(&self, second: bool) -> impl Iterator<Item = Id> + '_ {
        let parts = self
            .parts
            .as_ref()
            .map(|p| p[usize::from(second)].as_slice())
            .unwrap_or_default();
        let head = if second { self.b } else { self.a };
        head.into_iter().chain(parts.iter().skip(1).map(|p| p.0))
    }
}

fn candidates(d: &Drawing, parts: Vec<Parts>) -> Vec<(Parts, Shape, crate::stroke::ArtLayer)> {
    let (centre, size) = frame_of(d);
    let index: HashMap<_, _> = d.strokes.iter().map(|s| (s.id, s)).collect();
    parts
        .into_iter()
        .filter_map(|parts| {
            let s = *index.get(&parts.first()?.0)?;
            if s.points.len() < 2 || !s.shape.is_empty() {
                return None;
            }
            let points = join(&parts, &index)?;
            let xy: Vec<_> = points
                .iter()
                .map(|p| [(p.x - centre[0]) / size, (p.y - centre[1]) / size])
                .collect();
            Some((
                parts,
                Shape {
                    id: s.id,
                    swatch: s.swatch,
                    kind: s.kind as u8,
                    samples: along(&xy, SAMPLES, false),
                    length: length(&xy),
                },
                s.art,
            ))
        })
        .collect()
}

/// The editor shows a chain as one line. When the artist assigns a new
/// partner, keep the underlying marks together until explicitly separated.
pub(super) fn pin(a: &Drawing, b: &Drawing, pairs: &[Pair], ia: Id, ib: Id) -> Option<Pair> {
    let parts = |second: bool, id| {
        pairs
            .iter()
            .find(|p| !p.fill && (if second { p.b } else { p.a }) == Some(id))
            .and_then(|p| p.parts.as_ref())
            .map(|parts| parts[usize::from(second)].clone())
            .unwrap_or_else(|| vec![(id, false)])
    };
    let (pa, pb) = (parts(false, ia), parts(true, ib));
    if pa.len() == 1 && pb.len() == 1 {
        return None;
    }
    let (pa, l, _) = candidates(a, vec![pa]).pop()?;
    let (pb, r, _) = candidates(b, vec![pb]).pop()?;
    Some(Pair {
        a: Some(ia),
        b: Some(ib),
        fill: false,
        reversed: cost(&l, &r, false).1,
        pinned: true,
        parts: Some(Box::new([pa, pb])),
    })
}

/// Reserve a virtual pair only with a unique, close whole-line match.
/// Unsupported fragments still go through the normal stroke assignment.
pub(super) fn infer(a: &Drawing, b: &Drawing, keep: &[Pair]) -> Vec<Pair> {
    if a.strokes.is_empty() || b.strokes.is_empty() || a.strokes.len().max(b.strokes.len()) < 2 {
        return vec![];
    }
    let taken = |second| {
        keep.iter()
            .filter(|p| !p.fill)
            .flat_map(|p| p.members(second))
            .collect()
    };
    let left = groups(a, &taken(false));
    let right = groups(b, &taken(true));
    if !left.iter().chain(&right).any(|p| p.len() > 1) {
        return vec![];
    }
    let left = candidates(a, left);
    let right = candidates(b, right);
    let mut options = vec![None; left.len()];
    let mut counts_a = vec![0; left.len()];
    let mut counts_b = vec![0; right.len()];
    for (i, (pa, l, art)) in left.iter().enumerate() {
        for (j, (pb, r, other)) in right.iter().enumerate() {
            if art != other || l.kind != r.kind || l.swatch != r.swatch {
                continue;
            }
            let (score, reversed) = cost(l, r, false);
            if score < 0.15 {
                if pa.len() != pb.len() {
                    options[i] = Some((i, j, reversed));
                }
                counts_a[i] += 1;
                counts_b[j] += 1;
            }
        }
    }
    options
        .into_iter()
        .flatten()
        .filter(|&(i, j, _)| counts_a[i] == 1 && counts_b[j] == 1)
        .map(|(i, j, reversed)| {
            let (pa, l, _) = &left[i];
            let (pb, r, _) = &right[j];
            Pair {
                a: Some(l.id),
                b: Some(r.id),
                fill: false,
                reversed,
                pinned: false,
                parts: Some(Box::new([pa.clone(), pb.clone()])),
            }
        })
        .collect()
}
