//! Local crossover bends for settled cables. No edits to the scene or layout.
use super::*;

#[derive(Default)]
pub(super) struct Routes {
    ends: Vec<(Input, Pos2, Pos2)>,
    pub(super) outlined: BTreeSet<Input>,
    shadows: BTreeMap<Input, std::sync::Arc<egui::Mesh>>,
    samples: Vec<Vec<Pos2>>,
    bands: BTreeMap<i32, Vec<usize>>,
    bounds: Vec<Rect>,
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

fn band(y: f32) -> i32 {
    (y / 64.).floor() as i32
}

impl Routes {
    /// Approximate a soft line spread with three translucent strokes.
    /// Only settled sections actually behind this card get the treatment.
    pub(super) fn frost(
        &self,
        painter: &egui::Painter,
        card: Rect,
        ink: &BTreeMap<Input, egui::Color32>,
    ) {
        let clip = card
            .shrink((card.height() * 0.08).max(1.))
            .intersect(painter.clip_rect());
        if clip.width() < 4. || clip.height() < 4. {
            return;
        }
        let inside = painter.with_clip_rect(clip);
        let top = band(clip.top());
        for (&row, wires) in self.bands.range(top..=band(clip.bottom())) {
            for &wire in wires {
                let (key, from, to) = self.ends[wire];
                let bounds = self.bounds[wire];
                if row != top.max(band(bounds.top())) || !bounds.intersects(clip) {
                    continue;
                }
                let Some(&colour) = ink.get(&key) else {
                    continue;
                };
                let points = self.path(key, from, to).unwrap_or(&self.samples[wire]);
                let mut start = None;
                for (i, pair) in points.windows(2).enumerate() {
                    let hit = Rect::from_two_pos(pair[0], pair[1]).intersects(clip);
                    if hit {
                        start.get_or_insert(i);
                    }
                    if !hit || i + 2 == points.len() {
                        if let Some(first) = start.take() {
                            let last = if hit { i + 1 } else { i };
                            let section = &points[first..=last];
                            for (width, alpha) in [(10., 0.035), (6., 0.055), (3.5, 0.065)] {
                                inside.add(egui::Shape::line(
                                    section.to_vec(),
                                    Stroke::new(width, colour.gamma_multiply(alpha)),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    pub(super) fn paint_shadow(&self, painter: &egui::Painter, key: Input) {
        if let Some(mesh) = self.shadows.get(&key) {
            painter.add(egui::Shape::Mesh(mesh.clone()));
        }
    }

    // A small feathered contact shadow drawn between the two cables.
    // Cache the geometry with the routes, including straight crossings.
    fn shadow(&mut self, key: Input, center: Pos2) {
        let mesh = std::sync::Arc::make_mut(self.shadows.entry(key).or_default());
        const N: u32 = 16;
        let at = mesh.vertices.len() as u32;
        let origin = center + Vec2::new(0., 1.25);
        mesh.colored_vertex(origin, egui::Color32::from_black_alpha(205));
        for i in 0..N {
            let dir = Vec2::angled(std::f32::consts::TAU * i as f32 / N as f32);
            mesh.colored_vertex(origin + dir * 10., egui::Color32::TRANSPARENT);
            mesh.add_triangle(at, at + 1 + i, at + 1 + (i + 1) % N);
        }
    }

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
        self.shadows.clear();
        self.outlined.clear();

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
        // Index only short spans of visible-space geometry. A card can
        // query nearby wires without scanning the graph on every repaint.
        self.bands.clear();
        self.bounds.clear();
        for (wire, points) in samples.iter().enumerate() {
            let bounds = Rect::from_points(points).expand(14.);
            self.bounds.push(bounds);
            for row in band(bounds.top())
                ..=band(bounds.bottom()).min(band(bounds.top()).saturating_add(512))
            {
                self.bands.entry(row).or_default().push(wire);
            }
        }
        self.samples = samples;
        segments.sort_unstable_by(|a, b| a.bounds.left().total_cmp(&b.bounds.left()));
        let mut shaded = vec![Vec::<Pos2>::new(); self.samples.len()];
        let mut occupied = vec![Vec::<Pos2>::new(); self.samples.len()];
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
                    .fold(54_f32, f32::min);
                if radius >= 10. && !shaded[b.wire].iter().any(|p| p.distance(center) < 10.) {
                    self.shadow(key, center);
                    shaded[b.wire].push(center);
                }
                if radius < 14.
                    || [a.wire, b.wire]
                        .into_iter()
                        .any(|w| occupied[w].iter().any(|p| p.distance(center) < 108.))
                {
                    continue;
                }
                let dir = (b.b - b.a).normalized();
                if dir.dot(normal) > 0.97 {
                    continue;
                }
                // Split the angular correction evenly. Each tangent bisects
                // its original direction and the other wire's nearest normal.
                let u = (a.b - a.a).normalized();
                let sign = Vec2::new(-u.y, u.x).dot(normal).signum();
                let other = Vec2::new(dir.y, -dir.x) * sign;
                for (seg, dir, target) in [(a, u, other), (b, dir, normal)] {
                    let (key, from, _) = self.ends[seg.wire];
                    let tangent = (dir + target).normalized();
                    let path = self.paths.entry(key).or_insert_with(|| {
                        // Subdivide only routed wires for a round crossover at low zoom.
                        let mut fine = vec![from];
                        for pair in self.samples[seg.wire].windows(2) {
                            fine.extend((1..=4).map(|i| pair[0].lerp(pair[1], i as f32 / 4.)));
                        }
                        fine
                    });
                    // Keep the crossing fixed and leave both socket tangents alone.
                    for (j, p) in path
                        .iter_mut()
                        .enumerate()
                        .skip(1)
                        .take((self.samples[seg.wire].len() - 1) * 4 - 1)
                    {
                        let d = p.distance(center);
                        if d >= radius {
                            continue;
                        }
                        // Preserve some forward motion through shallow crossings.
                        // A full right turn here would produce a tiny S-shaped hook.
                        let f = 1. - d / radius;
                        let side = if j / 4 == seg.index {
                            (*p - center).dot(dir).signum()
                        } else if j / 4 < seg.index {
                            -1.
                        } else {
                            1.
                        };
                        *p = p.lerp(
                            center + tangent * (side * d * 0.76),
                            0.78 * f * f * (3. - 2. * f),
                        );
                    }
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
    fn crossing_shares_the_bend_and_preserves_picking() {
        let mut routes = Routes::default();
        let a = ((NodeId(1), 0), Pos2::new(0., 0.), Pos2::new(240., 100.));
        let b = ((NodeId(2), 0), Pos2::new(240., 0.), Pos2::new(0., 100.));
        routes.update([a, b].into_iter());
        let lower = routes.path(a.0, a.1, a.2).unwrap();
        assert_eq!(routes.shadows.len(), 1);
        assert_eq!(routes.shadows[&b.0].vertices.len(), 17);
        let path = routes.path(b.0, b.1, b.2).unwrap();
        let center = Pos2::new(120., 50.);
        let tangent = |points: &[Pos2]| {
            let i = points
                .iter()
                .enumerate()
                .min_by(|(_, p), (_, q)| p.distance(center).total_cmp(&q.distance(center)))
                .unwrap()
                .0;
            (points[i + 1] - points[i - 1]).normalized()
        };
        let (u, v) = (tangent(lower), tangent(path));
        assert!(
            (u.y - v.y).abs() < 0.02 && u.y > 0.5 && u.y < 0.75,
            "{u:?} {v:?}"
        );
        assert!(u.dot(v).abs() < 0.5);
        for ((_, from, to), points) in [(a, lower), (b, path)] {
            for &p in points {
                assert!(near_cable(p, from, to, Some(points)) < 0.01);
            }
        }
        let before = routes.paths.clone();
        routes.update([b, a].into_iter());
        assert_eq!(before, routes.paths);
        routes.update([a, (b.0, b.1, Pos2::new(480., 100.))].into_iter());
        assert!(routes.paths.is_empty());
        assert!(routes.shadows.is_empty());
    }
}
