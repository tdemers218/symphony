//! Local crossover bends for settled cables. No edits to the scene or layout.
use super::*;

#[derive(Default)]
pub(super) struct Routes {
    ends: Vec<(Input, Pos2, Pos2)>,
    pub(super) outlined: BTreeSet<Input>,
    paths: BTreeMap<Input, Vec<Pos2>>,
}

#[derive(Clone, Copy)]
struct Segment {
    wire: usize,
    index: usize,
    a: Pos2,
    b: Pos2,
    bounds: Rect,
}

fn intersection(a: Segment, b: Segment) -> Option<(Pos2, Vec2)> {
    let u = a.b - a.a;
    let v = b.b - b.a;
    let normal = Vec2::new(-u.y, u.x);
    let det = normal.dot(v);
    if det.abs() < 0.0001 {
        return None;
    }
    let delta = b.a - a.a;
    let t = delta.dot(Vec2::new(v.y, -v.x)) / det;
    let s = -delta.dot(normal) / det;
    if !(-0.0001..=1.0001).contains(&t) || !(-0.0001..=1.0001).contains(&s) {
        return None;
    }
    Some((a.a + u * t, normal.normalized() * det.signum()))
}

impl Routes {
    pub(super) fn path(&self, key: Input, from: Pos2, to: Pos2) -> Option<&[Pos2]> {
        let p = self.paths.get(&key)?;
        (p.first() == Some(&from) && p.last() == Some(&to)).then_some(p)
    }

    pub(super) fn update(&mut self, ends: impl Iterator<Item = (Input, Pos2, Pos2)> + Clone) {
        if self.ends.iter().copied().eq(ends.clone()) {
            return;
        }
        self.ends.clear();
        self.ends.extend(ends);
        self.paths.clear();
        self.outlined.clear();
        if self.ends.len() < 2 {
            return;
        }
        let mut segments = Vec::new();
        let mut samples = Vec::new();
        for (wire, &(_, from, to)) in self.ends.iter().enumerate() {
            let cable = Cable::new(from, to).shape_for_ports(1.);
            let steps = ((from.distance(to) / 9.).ceil() as usize).clamp(16, 96);
            let mut points = vec![from];
            for index in 0..steps {
                let a = points[index];
                let b = cable.prefix((index + 1) as f32 / steps as f32).end;
                points.push(b);
                segments.push(Segment {
                    wire,
                    index,
                    a,
                    b,
                    bounds: Rect::from_two_pos(a, b).expand(2.5),
                });
            }
            samples.push(points);
        }
        segments.sort_unstable_by(|a, b| a.bounds.left().total_cmp(&b.bounds.left()));
        let mut occupied = vec![Vec::<Pos2>::new(); samples.len()];
        // Bound work even for piles of coincident cables.
        let mut budget = segments.len() * 48;
        for (i, &first) in segments.iter().enumerate() {
            for &second in &segments[i + 1..] {
                if second.bounds.left() > first.bounds.right() {
                    break;
                }
                if budget == 0 {
                    return;
                }
                budget -= 1;
                if first.wire == second.wire || !first.bounds.intersects(second.bounds) {
                    continue;
                }
                let (a, b) = if first.wire < second.wire {
                    (first, second)
                } else {
                    (second, first)
                };
                let (key, from, to) = self.ends[b.wire];
                if self.ends[a.wire].1 == from {
                    continue;
                }
                self.outlined.insert(key);
                let Some((center, normal)) = intersection(a, b) else {
                    continue;
                };
                let radius = [from, to, self.ends[a.wire].1, self.ends[a.wire].2]
                    .into_iter()
                    .map(|p| p.distance(center))
                    .fold(34_f32, f32::min);
                if radius < 14.
                    || [a.wire, b.wire]
                        .into_iter()
                        .any(|w| occupied[w].iter().any(|p| p.distance(center) < 68.))
                {
                    continue;
                }
                let dir = (b.b - b.a).normalized();
                if dir.dot(normal) > 0.97 {
                    continue;
                }
                let path = self.paths.entry(key).or_insert_with(|| {
                    // Subdivide only routed wires for a round crossover at low zoom.
                    let mut fine = vec![from];
                    for pair in samples[b.wire].windows(2) {
                        fine.extend((1..=4).map(|i| pair[0].lerp(pair[1], i as f32 / 4.)));
                    }
                    fine
                });
                // Smoothly blend the upper cable into the lower cable's normal.
                // Keep the crossing fixed and leave both socket tangents alone.
                for (j, p) in path
                    .iter_mut()
                    .enumerate()
                    .skip(1)
                    .take((samples[b.wire].len() - 1) * 4 - 1)
                {
                    let d = p.distance(center);
                    if d >= radius {
                        continue;
                    }
                    let f = 1. - d / radius;
                    let side = if j / 4 == b.index {
                        (*p - center).dot(dir).signum()
                    } else if j / 4 < b.index {
                        -1.
                    } else {
                        1.
                    };
                    *p = p.lerp(center + normal * (side * d * 0.65), f * f * (3. - 2. * f));
                }
                occupied[a.wire].push(center);
                occupied[b.wire].push(center);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossing_bends_only_the_upper_cable_and_updates_picking() {
        let mut routes = Routes::default();
        let a = ((NodeId(1), 0), Pos2::new(0., 0.), Pos2::new(240., 100.));
        let b = ((NodeId(2), 0), Pos2::new(240., 0.), Pos2::new(0., 100.));
        routes.update([a, b].into_iter());
        assert!(routes.path(a.0, a.1, a.2).is_none());
        let path = routes.path(b.0, b.1, b.2).unwrap();
        let center = Pos2::new(120., 50.);
        let nearest = path
            .windows(2)
            .min_by(|p, q| p[0].distance(center).total_cmp(&q[0].distance(center)))
            .unwrap();
        let dir = (nearest[1] - nearest[0]).normalized();
        assert!(dir.y > 0.85, "{dir:?}");
        for &p in path {
            assert!(near_cable(p, b.1, b.2, Some(path)) < 0.01);
        }
        routes.update([a, (b.0, b.1, Pos2::new(480., 100.))].into_iter());
        assert!(routes.paths.is_empty());
    }
}
