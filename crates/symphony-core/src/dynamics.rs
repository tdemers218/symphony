//! Dynamic swatches (docs/plans/colour-system.md, Phase 2): a swatch can
//! carry behaviours that vary its colour as it's painted, such as a little
//! natural variation or darkening with pressure. A swatch without dynamics
//! is the plain colour it always was, and never reaches this code.
//!
//! Everything here is deterministic. A stroke's random values come from
//! its own id and its swatch's id through a fixed hash (`splitmix64`, not
//! std's `DefaultHasher`, which may change between Rust versions), so
//! reopening, undoing, rendering or playing back gives the same colours,
//! with nothing extra saved. "Reroll" changes `seed_offset`.

use serde::{Deserialize, Serialize};

use crate::colour::{Oklab, Oklch};
use crate::id::Id;

/// When a swatch's variation picks new values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Frequency {
    /// One colour per stroke or fill.
    #[default]
    PerStroke,
    /// A new colour for every dab of a stamped brush.
    PerDab,
    /// Drifting smoothly along the stroke.
    Continuous,
}

/// One way a swatch's colour changes. Amounts are in OKLCH: lightness
/// 0..=1, chroma as a fraction of the base chroma, hue in degrees. Hue and
/// chroma changes keep the lightness, and lightness changes keep the hue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// Random variation up to these amounts either way, per stroke, per
    /// dab, or drifting along the stroke (the behaviour's frequency).
    Variation {
        lightness: f32,
        chroma: f32,
        hue: f32,
        /// How much opacity may drop, 0..=1.
        opacity: f32,
    },
    /// At full pressure the colour moves by these amounts; at none, not at
    /// all.
    Pressure {
        lightness: f32,
        chroma: f32,
        hue: f32,
    },
    /// Along the stroke towards `to` (mixed in OKLab): over the whole
    /// stroke when `length` is 0, else every `length` drawing units, there
    /// and back.
    Gradient { to: [u8; 3], length: f32 },
    /// Where it's painted, across the drawing: one side shifted one way,
    /// the other side the other, as if lit from `angle` (degrees,
    /// counter-clockwise from the right), over `width` drawing units.
    Across {
        angle: f32,
        width: f32,
        lightness: f32,
        chroma: f32,
        hue: f32,
    },
    /// Where it's painted, in soft patches `size` drawing units across:
    /// strokes over the same patch share its colour, like light through
    /// leaves.
    Patches {
        size: f32,
        lightness: f32,
        chroma: f32,
        hue: f32,
    },
    /// Which way the stroke travels: along `angle` one way, across it the
    /// other, so cross-hatching takes two tones.
    Direction {
        angle: f32,
        lightness: f32,
        hue: f32,
    },
    /// How far the pen leans: on its side, shifted by these amounts.
    Tilt { lightness: f32, chroma: f32 },
    /// Shine: how the drawing's pegs turn it against a light from `angle`
    /// (degrees). Turned towards the light it gets lighter and paler, away
    /// from it darker, like a shiny object turning.
    Shine {
        angle: f32,
        lightness: f32,
        chroma: f32,
    },
    /// A new variation every `every` frames, so the paint seems alive,
    /// like boiling lines.
    Shimmer {
        every: u32,
        lightness: f32,
        hue: f32,
    },
    /// Each stroke takes one of these colours instead of the swatch's,
    /// picked by its seed (the swatch's own colour is one of the choices).
    Mix { colours: Vec<[u8; 3]> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Behaviour {
    pub kind: Kind,
    /// The one slider most artists need: 0 does nothing, 1 is the
    /// behaviour's full range.
    pub amount: f32,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// When Variation picks new values, if not the swatch's frequency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency: Option<Frequency>,
}

fn yes() -> bool {
    true
}

impl Behaviour {
    /// Natural variation: a slight, painterly wobble in every channel.
    pub fn natural() -> Self {
        Behaviour {
            kind: Kind::Variation {
                lightness: 0.06,
                chroma: 0.15,
                hue: 6.0,
                opacity: 0.0,
            },
            amount: 0.5,
            enabled: true,
            frequency: None,
        }
    }

    /// Pressing harder paints darker and a little richer.
    pub fn pressure_darkens() -> Self {
        Behaviour {
            kind: Kind::Pressure {
                lightness: -0.15,
                chroma: 0.1,
                hue: 0.0,
            },
            amount: 0.5,
            enabled: true,
            frequency: None,
        }
    }

    fn new(kind: Kind, frequency: Option<Frequency>) -> Self {
        Behaviour {
            kind,
            amount: 0.6,
            enabled: true,
            frequency,
        }
    }

    /// Every stroke a different hue, all as light as each other.
    pub fn hue_per_stroke() -> Self {
        Self::new(Self::shift(0.0, 0.0, 45.0), Some(Frequency::PerStroke))
    }

    /// Every stroke a different lightness, all the same hue.
    pub fn value_per_stroke() -> Self {
        Self::new(Self::shift(0.18, 0.0, 0.0), Some(Frequency::PerStroke))
    }

    /// The hue drifts as the stroke goes on, keeping its lightness.
    pub fn hue_along() -> Self {
        Self::new(Self::shift(0.0, 0.0, 45.0), Some(Frequency::Continuous))
    }

    /// The lightness drifts as the stroke goes on, keeping its hue.
    pub fn value_along() -> Self {
        Self::new(Self::shift(0.18, 0.0, 0.0), Some(Frequency::Continuous))
    }

    fn shift(lightness: f32, chroma: f32, hue: f32) -> Kind {
        Kind::Variation {
            lightness,
            chroma,
            hue,
            opacity: 0.0,
        }
    }

    /// From the swatch's colour to `to` along each stroke.
    pub fn gradient(to: [u8; 3]) -> Self {
        Self::new(Kind::Gradient { to, length: 0.0 }, None)
    }

    /// Lighter on the side the light comes from (top left), darker on the
    /// other, across the drawing.
    pub fn across() -> Self {
        Self::new(
            Kind::Across {
                angle: 135.0,
                width: 600.0,
                lightness: 0.16,
                chroma: 0.1,
                hue: -8.0,
            },
            None,
        )
    }

    pub fn patches() -> Self {
        Self::new(
            Kind::Patches {
                size: 140.0,
                lightness: 0.1,
                chroma: 0.2,
                hue: 18.0,
            },
            None,
        )
    }

    pub fn direction() -> Self {
        Self::new(
            Kind::Direction {
                angle: 45.0,
                lightness: 0.12,
                hue: 10.0,
            },
            None,
        )
    }

    pub fn tilt() -> Self {
        Self::new(
            Kind::Tilt {
                lightness: 0.12,
                chroma: -0.3,
            },
            None,
        )
    }

    pub fn shine() -> Self {
        Self::new(
            Kind::Shine {
                angle: 90.0,
                lightness: 0.2,
                chroma: -0.35,
            },
            None,
        )
    }

    pub fn shimmer() -> Self {
        Self::new(
            Kind::Shimmer {
                every: 2,
                lightness: 0.05,
                hue: 6.0,
            },
            None,
        )
    }

    pub fn mix(colours: Vec<[u8; 3]>) -> Self {
        Self::new(Kind::Mix { colours }, None)
    }

    /// Whether this behaviour can give different colours within one stroke
    /// (so a line needs a colour per point, not one for all of it).
    pub fn varies_along(&self, swatch: Frequency) -> bool {
        match &self.kind {
            Kind::Variation { .. } => self.frequency.unwrap_or(swatch) != Frequency::PerStroke,
            Kind::Pressure { .. }
            | Kind::Gradient { .. }
            | Kind::Across { .. }
            | Kind::Patches { .. }
            | Kind::Direction { .. }
            | Kind::Tilt { .. } => true,
            Kind::Shine { .. } | Kind::Shimmer { .. } | Kind::Mix { .. } => false,
        }
    }
}

/// A swatch's behaviours, applied in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dynamics {
    pub behaviours: Vec<Behaviour>,
    #[serde(default)]
    pub frequency: Frequency,
    /// How far along the stroke (drawing units) Continuous variation takes
    /// to drift to a new value.
    #[serde(default = "default_scale")]
    pub scale: f32,
    /// Changed by "Reroll" for a different set of random colours.
    #[serde(default)]
    pub seed_offset: u32,
}

fn default_scale() -> f32 {
    120.0
}

// By hand: a derived Default would make `scale` 0 instead of the serde
// default, and Continuous variation would flicker dab to dab.
impl Default for Dynamics {
    fn default() -> Self {
        Dynamics {
            behaviours: Vec::new(),
            frequency: Frequency::default(),
            scale: default_scale(),
            seed_offset: 0,
        }
    }
}

impl Dynamics {
    /// Whether anything would change the colour, so static paths can skip
    /// the evaluator.
    pub fn is_active(&self) -> bool {
        self.behaviours.iter().any(|b| b.enabled && b.amount > 0.0)
    }

    fn active(&self) -> impl Iterator<Item = &Behaviour> {
        self.behaviours
            .iter()
            .filter(|b| b.enabled && b.amount > 0.0)
    }

    /// Whether a stroke's colour can change along it.
    pub fn varies_along(&self) -> bool {
        self.active().any(|b| b.varies_along(self.frequency))
    }

    /// Whether colours change from frame to frame (Shimmer).
    pub fn uses_frame(&self) -> bool {
        self.active()
            .any(|b| matches!(b.kind, Kind::Shimmer { .. }))
    }

    /// Whether colours follow how the pegs turn the drawing (Shine).
    pub fn uses_pose(&self) -> bool {
        self.active().any(|b| matches!(b.kind, Kind::Shine { .. }))
    }
}

/// What the input was where the colour is wanted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// 0..=1 after the pressure curve.
    pub pressure: f32,
    /// Distance along the stroke so far, in drawing units.
    pub distance: f32,
    /// Which dab of a stamped stroke (0 for lines and fills).
    pub dab: u32,
    /// How far along the stroke, 0 at its start and 1 at its end.
    pub along: f32,
    /// Where, in drawing units (y down, as drawings are stored).
    pub position: [f32; 2],
    /// Which way the stroke travels here, degrees counter-clockwise from
    /// the right as seen (so up is 90).
    pub direction: f32,
    /// How far the pen leans, 0 (upright) ..= 1 (flat).
    pub tilt: f32,
    /// The frame being shown or rendered.
    pub frame: u32,
    /// How far the drawing's pegs turn it, degrees.
    pub rotation: f32,
}

/// The seed for a stroke or fill painted with a swatch.
pub fn seed(item: Id, swatch: Id, offset: u32) -> u64 {
    splitmix64(item.0 ^ splitmix64(swatch.0 ^ (u64::from(offset) << 32)))
}

/// A well-mixed 64-bit hash (Vigna's SplitMix64 finaliser). Fixed forever:
/// changing it would change the colours of every saved drawing.
fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A value in -1..=1 from a seed and a key.
fn signed(seed: u64, key: u64) -> f32 {
    let bits = splitmix64(seed ^ splitmix64(key)) >> 40;
    bits as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
}

/// Smooth 1D value noise in -1..=1: random values at whole numbers of `x`,
/// eased between, so neighbouring samples are close.
fn noise(seed: u64, channel: u64, x: f32) -> f32 {
    let cell = x.floor();
    let t = x - cell;
    let t = t * t * (3.0 - 2.0 * t);
    let at = |i: f32| signed(seed, channel << 48 ^ (i as i64 as u64));
    at(cell) * (1.0 - t) + at(cell + 1.0) * t
}

/// Smooth 2D value noise in -1..=1, eased between whole-number corners.
fn noise2(seed: u64, channel: u64, x: f32, y: f32) -> f32 {
    let (cx, cy) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (ease(x - cx), ease(y - cy));
    let at = |i: f32, j: f32| {
        signed(
            seed,
            channel << 48 ^ splitmix64(i as i64 as u64) ^ (j as i64 as u64).rotate_left(29),
        )
    };
    let top = at(cx, cy) * (1.0 - tx) + at(cx + 1.0, cy) * tx;
    let bottom = at(cx, cy + 1.0) * (1.0 - tx) + at(cx + 1.0, cy + 1.0) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// Patches belong to the place, not the stroke: every stroke sees the
/// same patches, and Reroll moves them.
fn place_seed(dynamics: &Dynamics) -> u64 {
    splitmix64(0x5eed_9a7c_4e5f_0001 ^ u64::from(dynamics.seed_offset))
}

/// Move a colour by these amounts: lightness in OKLab L, chroma as a
/// fraction of its own, hue in degrees.
fn shift(lch: &mut Oklch, lightness: f32, chroma: f32, hue: f32) {
    lch.l += lightness;
    lch.c *= (1.0 + chroma).max(0.0);
    lch.h += hue;
}

/// The colour of `base` (8-bit sRGB with alpha) under `dynamics` at
/// `sample`, for the stroke or fill with `seed`.
pub fn colour_at(base: [u8; 4], dynamics: &Dynamics, sample: &Sample, seed: u64) -> [u8; 4] {
    if !dynamics.is_active() {
        return base;
    }
    let [r, g, b, a] = base;
    let mut lch = Oklch::from_srgb([r, g, b]);
    let mut alpha = f32::from(a) / 255.0;
    for (index, behaviour) in dynamics.behaviours.iter().enumerate() {
        if !behaviour.enabled || behaviour.amount <= 0.0 {
            continue;
        }
        let amount = behaviour.amount.min(1.0);
        // Each behaviour and channel draws its own values, so adding a
        // behaviour doesn't reshuffle the others.
        let key = |channel: u64| (index as u64) << 8 | channel;
        match &behaviour.kind {
            Kind::Variation {
                lightness,
                chroma,
                hue,
                opacity,
            } => {
                let random = |channel: u64| {
                    let channel = key(channel);
                    match behaviour.frequency.unwrap_or(dynamics.frequency) {
                        Frequency::PerStroke => signed(seed, channel),
                        Frequency::PerDab => signed(seed, channel << 32 ^ u64::from(sample.dab)),
                        Frequency::Continuous => {
                            noise(seed, channel, sample.distance / dynamics.scale.max(1.0))
                        }
                    }
                };
                lch.l += random(0) * lightness * amount;
                lch.c *= 1.0 + random(1) * chroma * amount;
                lch.h += random(2) * hue * amount;
                alpha *= 1.0 - (random(3) * 0.5 + 0.5) * opacity * amount;
            }
            Kind::Pressure {
                lightness,
                chroma,
                hue,
            } => {
                let p = sample.pressure.clamp(0.0, 1.0) * amount;
                shift(&mut lch, *lightness * p, *chroma * p, *hue * p);
            }
            Kind::Gradient { to, length } => {
                let t = if *length > 0.0 {
                    // There and back, so repeats never jump.
                    let x = (sample.distance / length).rem_euclid(2.0);
                    if x > 1.0 {
                        2.0 - x
                    } else {
                        x
                    }
                } else {
                    sample.along.clamp(0.0, 1.0)
                };
                let from = Oklab::from(lch);
                let to = Oklab::from_srgb(*to);
                let k = t * amount;
                lch = Oklch::from(Oklab {
                    l: from.l + (to.l - from.l) * k,
                    a: from.a + (to.a - from.a) * k,
                    b: from.b + (to.b - from.b) * k,
                });
            }
            Kind::Across {
                angle,
                width,
                lightness,
                chroma,
                hue,
            } => {
                // Drawings store y down: up on screen is -y.
                let (s, c) = angle.to_radians().sin_cos();
                let [x, y] = sample.position;
                let k = ((x * c - y * s) / width.max(1.0) * 2.0).clamp(-1.0, 1.0) * amount;
                shift(&mut lch, lightness * k, chroma * k, hue * k);
            }
            Kind::Patches {
                size,
                lightness,
                chroma,
                hue,
            } => {
                let [x, y] = sample.position;
                let size = size.max(1.0);
                let at =
                    |channel: u64| noise2(place_seed(dynamics), key(channel), x / size, y / size);
                shift(
                    &mut lch,
                    at(0) * lightness * amount,
                    at(1) * chroma * amount,
                    at(2) * hue * amount,
                );
            }
            Kind::Direction {
                angle,
                lightness,
                hue,
            } => {
                // Doubled, so back and forth along a line count the same.
                let k = (2.0 * (sample.direction - angle)).to_radians().cos() * amount;
                shift(&mut lch, lightness * k, 0.0, hue * k);
            }
            Kind::Tilt { lightness, chroma } => {
                let k = sample.tilt.clamp(0.0, 1.0) * amount;
                shift(&mut lch, lightness * k, chroma * k, 0.0);
            }
            Kind::Shine {
                angle,
                lightness,
                chroma,
            } => {
                // Facing the light (no turn when the light is straight up)
                // is +1; facing away, -1.
                let k = (sample.rotation + 90.0 - angle).to_radians().cos() * amount;
                // Shine lifts more than it darkens, as a highlight does.
                let k = if k > 0.0 { k } else { k * 0.6 };
                shift(&mut lch, lightness * k, chroma * k.max(0.0), 0.0);
            }
            Kind::Shimmer {
                every,
                lightness,
                hue,
            } => {
                let step = u64::from(sample.frame / (*every).max(1));
                let random = |channel: u64| signed(seed, key(channel) << 32 ^ step);
                shift(
                    &mut lch,
                    random(0) * lightness * amount,
                    0.0,
                    random(1) * hue * amount,
                );
            }
            Kind::Mix { colours } => {
                if !colours.is_empty() {
                    // The swatch's own colour is one of the choices.
                    let pick = (splitmix64(seed ^ key(0)) % (colours.len() as u64 + 1)) as usize;
                    if pick > 0 && signed(seed, key(1)) * 0.5 + 0.5 <= amount {
                        lch = Oklch::from_srgb(colours[pick - 1]);
                    }
                }
            }
        }
    }
    lch.h = lch.h.rem_euclid(360.0);
    let [r, g, b] = lch.to_srgb();
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    [r, g, b, a]
}

/// Painting one stroke with a dynamic swatch: a sample for each of its
/// points, and a way to find the colour at any spot of its shape from the
/// nearest part of the line. The canvas colours its triangles' corners
/// with it and the renderer its pixels, so both show the same colours.
#[derive(Clone, Debug)]
pub struct StrokePaint {
    base: [u8; 4],
    dynamics: Dynamics,
    seed: u64,
    samples: Vec<Sample>,
    /// The colour of all of it, when nothing changes along the stroke.
    constant: Option<[u8; 4]>,
    /// Segments by grid cell, `cell` drawing units square.
    cell: f32,
    cells: std::collections::HashMap<(i32, i32), Vec<u32>>,
}

impl StrokePaint {
    /// `swatch` is the stroke's swatch, `frame` the frame shown and
    /// `rotation` how far the drawing's pegs turn it (degrees).
    pub fn new(
        stroke: &crate::stroke::Stroke,
        base: [u8; 4],
        dynamics: &Dynamics,
        swatch: Id,
        frame: u32,
        rotation: f32,
    ) -> Self {
        let seed = seed(stroke.id, swatch, dynamics.seed_offset);
        let points = &stroke.points;
        let mut distance = 0.0;
        let mut samples: Vec<Sample> = Vec::with_capacity(points.len());
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                let q = &points[i - 1];
                distance += (p.x - q.x).hypot(p.y - q.y);
            }
            let (a, b) = (
                &points[i.saturating_sub(1)],
                &points[(i + 1).min(points.len() - 1)],
            );
            samples.push(Sample {
                pressure: p.pressure,
                distance,
                dab: 0,
                along: 0.0,
                position: [p.x, p.y],
                // Up on screen is -y in a drawing.
                direction: (a.y - b.y).atan2(b.x - a.x).to_degrees(),
                tilt: (p.pen.tilt / 90.0).clamp(0.0, 1.0),
                frame,
                rotation,
            });
        }
        let total = distance.max(1e-6);
        for s in &mut samples {
            s.along = s.distance / total;
        }
        let constant = (!dynamics.varies_along()).then(|| {
            let sample = samples.first().copied().unwrap_or(Sample {
                frame,
                rotation,
                ..Default::default()
            });
            colour_at(base, dynamics, &sample, seed)
        });
        let cell = (stroke.max_width * 2.0).max(8.0);
        let mut cells: std::collections::HashMap<(i32, i32), Vec<u32>> =
            std::collections::HashMap::new();
        if constant.is_none() {
            let reach = stroke.max_width.max(1.0);
            for i in 0..samples.len().saturating_sub(1) {
                let ([ax, ay], [bx, by]) = (samples[i].position, samples[i + 1].position);
                let x0 = ((ax.min(bx) - reach) / cell).floor() as i32;
                let x1 = ((ax.max(bx) + reach) / cell).floor() as i32;
                let y0 = ((ay.min(by) - reach) / cell).floor() as i32;
                let y1 = ((ay.max(by) + reach) / cell).floor() as i32;
                for cx in x0..=x1 {
                    for cy in y0..=y1 {
                        cells.entry((cx, cy)).or_default().push(i as u32);
                    }
                }
            }
        }
        StrokePaint {
            base,
            dynamics: dynamics.clone(),
            seed,
            samples,
            constant,
            cell,
            cells,
        }
    }

    /// The one colour of the whole stroke, when it doesn't change along it.
    pub fn constant(&self) -> Option<[u8; 4]> {
        self.constant
    }

    /// The colour at `p` (drawing units) on the stroke's shape.
    pub fn at(&self, p: [f32; 2]) -> [u8; 4] {
        if let Some(c) = self.constant {
            return c;
        }
        let Some(mut sample) = self.nearest(p) else {
            return self.base;
        };
        sample.position = p;
        colour_at(self.base, &self.dynamics, &sample, self.seed)
    }

    /// The line's sample nearest `p`, between its two points.
    fn nearest(&self, p: [f32; 2]) -> Option<Sample> {
        let s = &self.samples;
        match s.len() {
            0 => return None,
            1 => return Some(s[0]),
            _ => {}
        }
        let key = (
            (p[0] / self.cell).floor() as i32,
            (p[1] / self.cell).floor() as i32,
        );
        let local = self.cells.get(&key);
        let mut best: Option<(f32, usize, f32)> = None;
        let mut consider = |i: usize| {
            let ([ax, ay], [bx, by]) = (s[i].position, s[i + 1].position);
            let (dx, dy) = (bx - ax, by - ay);
            let len2 = dx * dx + dy * dy;
            let u = if len2 > 0.0 {
                (((p[0] - ax) * dx + (p[1] - ay) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (x, y) = (ax + dx * u, ay + dy * u);
            let d = (p[0] - x).powi(2) + (p[1] - y).powi(2);
            if best.is_none_or(|(b, _, _)| d < b) {
                best = Some((d, i, u));
            }
        };
        match local {
            Some(list) => list.iter().for_each(|&i| consider(i as usize)),
            None => (0..s.len() - 1).for_each(&mut consider),
        }
        let (_, i, u) = best?;
        let (a, b) = (s[i], s[i + 1]);
        let lerp = |x: f32, y: f32| x + (y - x) * u;
        Some(Sample {
            pressure: lerp(a.pressure, b.pressure),
            distance: lerp(a.distance, b.distance),
            along: lerp(a.along, b.along),
            tilt: lerp(a.tilt, b.tilt),
            direction: (a.position[1] - b.position[1])
                .atan2(b.position[0] - a.position[0])
                .to_degrees(),
            ..a
        })
    }
}

/// How far a drawing's transform turns it, in degrees, for Shine. A
/// mirrored transform (the camera's y-flip) is read as its unmirrored turn,
/// so the Drawing view, the Camera view and the render agree.
pub fn turn_of(m: crate::math::Affine) -> f32 {
    let angle = m.b.atan2(m.a).to_degrees();
    if m.a * m.d - m.b * m.c < 0.0 {
        -angle
    } else {
        angle
    }
}

/// A stroke's colour when its dynamics don't change along it (one colour
/// per stroke), without the work of a `StrokePaint`; `None` when they do.
pub fn stroke_colour(
    stroke: &crate::stroke::Stroke,
    base: [u8; 4],
    dynamics: &Dynamics,
    swatch: Id,
    frame: u32,
    rotation: f32,
) -> Option<[u8; 4]> {
    if dynamics.varies_along() {
        return None;
    }
    let first = stroke.points.first();
    let sample = Sample {
        pressure: first.map_or(0.5, |p| p.pressure),
        position: first.map_or([0.0, 0.0], |p| [p.x, p.y]),
        frame,
        rotation,
        ..Default::default()
    };
    Some(colour_at(
        base,
        dynamics,
        &sample,
        seed(stroke.id, swatch, dynamics.seed_offset),
    ))
}

/// The colour of a paint fill (one colour per zone, seeded by the zone and
/// sampled at `centre`).
pub fn fill_colour(
    base: [u8; 4],
    dynamics: &Dynamics,
    zone: Id,
    swatch: Id,
    centre: [f32; 2],
    frame: u32,
    rotation: f32,
) -> [u8; 4] {
    let sample = Sample {
        pressure: 0.5,
        along: 0.5,
        position: centre,
        frame,
        rotation,
        ..Default::default()
    };
    colour_at(
        base,
        dynamics,
        &sample,
        seed(zone, swatch, dynamics.seed_offset),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const GREEN: [u8; 4] = [70, 140, 60, 255];

    fn natural(frequency: Frequency) -> Dynamics {
        Dynamics {
            behaviours: vec![Behaviour::natural()],
            frequency,
            ..Default::default()
        }
    }

    fn at(d: &Dynamics, distance: f32, dab: u32, seed: u64) -> [u8; 4] {
        let sample = Sample {
            pressure: 1.0,
            distance,
            dab,
            ..Default::default()
        };
        colour_at(GREEN, d, &sample, seed)
    }

    #[test]
    fn no_behaviours_is_the_plain_colour() {
        let none = Dynamics::default();
        assert_eq!(at(&none, 0.0, 0, 1), GREEN);
        let mut off = natural(Frequency::PerStroke);
        off.behaviours[0].enabled = false;
        assert_eq!(at(&off, 0.0, 0, 1), GREEN);
        off.behaviours[0].enabled = true;
        off.behaviours[0].amount = 0.0;
        assert_eq!(at(&off, 0.0, 0, 1), GREEN);
    }

    #[test]
    fn the_same_stroke_always_gets_the_same_colours() {
        let d = natural(Frequency::PerDab);
        let s = seed(Id(41), Id(3), 0);
        assert_eq!(s, seed(Id(41), Id(3), 0));
        for dab in 0..20 {
            assert_eq!(at(&d, 0.0, dab, s), at(&d, 0.0, dab, s));
        }
        // These values are part of saved drawings' look: if this fails, old
        // scenes would repaint differently.
        assert_eq!(
            seed(Id(1), Id(2), 0),
            0xe06d_d043_328b_d285,
            "seed hash changed"
        );
    }

    #[test]
    fn strokes_differ_and_reroll_changes_them() {
        let d = natural(Frequency::PerStroke);
        let colours: std::collections::HashSet<[u8; 4]> = (0..30)
            .map(|i| at(&d, 0.0, 0, seed(Id(i), Id(3), 0)))
            .collect();
        assert!(colours.len() > 20, "{}", colours.len());
        let a = at(&d, 0.0, 0, seed(Id(7), Id(3), 0));
        let b = at(&d, 0.0, 0, seed(Id(7), Id(3), 1));
        assert_ne!(a, b);
    }

    #[test]
    fn per_stroke_holds_and_per_dab_changes_along_a_stroke() {
        let s = seed(Id(9), Id(3), 0);
        let held = natural(Frequency::PerStroke);
        assert!((0..10).all(|dab| at(&held, dab as f32 * 5.0, dab, s) == at(&held, 0.0, 0, s)));
        let dabs = natural(Frequency::PerDab);
        let seen: std::collections::HashSet<[u8; 4]> =
            (0..10).map(|dab| at(&dabs, 0.0, dab, s)).collect();
        assert!(seen.len() > 5);
    }

    #[test]
    fn continuous_variation_drifts_without_jumps() {
        let d = natural(Frequency::Continuous);
        let s = seed(Id(5), Id(3), 0);
        let mut last = at(&d, 0.0, 0, s);
        let mut moved = false;
        for step in 1..400 {
            let now = at(&d, step as f32, 0, s);
            for i in 0..3 {
                assert!(
                    now[i].abs_diff(last[i]) <= 2,
                    "jump at {step}: {last:?} -> {now:?}"
                );
            }
            moved |= now != at(&d, 0.0, 0, s);
            last = now;
        }
        assert!(moved);
    }

    #[test]
    fn variation_stays_close_to_the_base() {
        let d = natural(Frequency::PerStroke);
        let base = Oklch::from_srgb([GREEN[0], GREEN[1], GREEN[2]]);
        for i in 0..200 {
            let [r, g, b, _] = at(&d, 0.0, 0, seed(Id(i), Id(3), 0));
            let lch = Oklch::from_srgb([r, g, b]);
            assert!((lch.l - base.l).abs() <= 0.035, "{lch:?}");
            let dh = (lch.h - base.h + 540.0).rem_euclid(360.0) - 180.0;
            assert!(dh.abs() <= 3.5, "{lch:?}");
        }
    }

    #[test]
    fn pressing_harder_darkens() {
        let d = Dynamics {
            behaviours: vec![Behaviour::pressure_darkens()],
            ..Default::default()
        };
        let light = colour_at(
            GREEN,
            &d,
            &Sample {
                pressure: 0.0,
                ..Default::default()
            },
            0,
        );
        let hard = colour_at(
            GREEN,
            &d,
            &Sample {
                pressure: 1.0,
                ..Default::default()
            },
            0,
        );
        assert_eq!(light, GREEN);
        let l = |c: [u8; 4]| Oklch::from_srgb([c[0], c[1], c[2]]).l;
        assert!(l(hard) < l(GREEN) - 0.05);
    }

    #[test]
    fn dynamics_survive_saving() {
        let d = Dynamics {
            behaviours: vec![Behaviour::natural(), Behaviour::pressure_darkens()],
            frequency: Frequency::Continuous,
            scale: 80.0,
            seed_offset: 3,
        };
        let json = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<Dynamics>(&json).unwrap(), d);
    }

    fn with(b: Behaviour) -> Dynamics {
        Dynamics {
            behaviours: vec![b],
            ..Default::default()
        }
    }

    fn lch(c: [u8; 4]) -> Oklch {
        Oklch::from_srgb([c[0], c[1], c[2]])
    }

    fn hue_gap(a: f32, b: f32) -> f32 {
        ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs()
    }

    fn sample(f: impl FnOnce(&mut Sample)) -> Sample {
        let mut s = Sample::default();
        f(&mut s);
        s
    }

    #[test]
    fn hue_per_stroke_keeps_the_lightness() {
        let d = with(Behaviour::hue_per_stroke());
        let base = lch(GREEN);
        let mut hues = Vec::new();
        for i in 0..40 {
            let c = colour_at(GREEN, &d, &Sample::default(), seed(Id(i), Id(3), 0));
            let l = lch(c);
            assert!((l.l - base.l).abs() < 0.012, "{l:?} vs {base:?}");
            hues.push(l.h);
        }
        let spread = hues.iter().map(|h| hue_gap(*h, base.h)).fold(0.0, f32::max);
        assert!(spread > 15.0, "hues barely change: {spread}");
    }

    #[test]
    fn value_per_stroke_keeps_the_hue() {
        let d = with(Behaviour::value_per_stroke());
        let base = lch(GREEN);
        let mut lightness = Vec::new();
        for i in 0..40 {
            let l = lch(colour_at(
                GREEN,
                &d,
                &Sample::default(),
                seed(Id(i), Id(3), 0),
            ));
            assert!(hue_gap(l.h, base.h) < 4.0, "{l:?} vs {base:?}");
            lightness.push(l.l);
        }
        let spread = lightness
            .iter()
            .map(|l| (l - base.l).abs())
            .fold(0.0, f32::max);
        assert!(spread > 0.05, "lightness barely changes: {spread}");
    }

    #[test]
    fn along_the_stroke_changes_within_one_stroke_only() {
        let s = seed(Id(9), Id(3), 0);
        let d = with(Behaviour::hue_along());
        let along: std::collections::HashSet<[u8; 4]> = (0..20)
            .map(|i| colour_at(GREEN, &d, &sample(|x| x.distance = i as f32 * 60.0), s))
            .collect();
        assert!(along.len() > 5);
        let held = with(Behaviour::hue_per_stroke());
        assert!(d.varies_along() && !held.varies_along());
    }

    #[test]
    fn a_gradient_runs_from_the_swatch_to_its_other_colour() {
        let mut b = Behaviour::gradient([240, 200, 40]);
        b.amount = 1.0;
        let d = with(b);
        let start = colour_at(GREEN, &d, &sample(|s| s.along = 0.0), 0);
        let end = colour_at(GREEN, &d, &sample(|s| s.along = 1.0), 0);
        assert_eq!(start, GREEN);
        assert!(
            end.iter()
                .zip([240u8, 200, 40])
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{end:?}"
        );
    }

    #[test]
    fn across_and_patches_follow_the_place_not_the_stroke() {
        let d = with(Behaviour::across());
        // Lit from the top left (y down in a drawing).
        let lit = colour_at(GREEN, &d, &sample(|s| s.position = [-300.0, -300.0]), 1);
        let dark = colour_at(GREEN, &d, &sample(|s| s.position = [300.0, 300.0]), 1);
        assert!(lch(lit).l > lch(dark).l + 0.1);
        let d = with(Behaviour::patches());
        let here = |stroke: u64, x: f32| {
            colour_at(
                GREEN,
                &d,
                &sample(|s| s.position = [x, 40.0]),
                seed(Id(stroke), Id(3), 0),
            )
        };
        assert_eq!(here(1, 10.0), here(2, 10.0), "two strokes, one patch");
        let seen: std::collections::HashSet<[u8; 4]> =
            (0..12).map(|i| here(1, i as f32 * 150.0)).collect();
        assert!(seen.len() > 6);
    }

    #[test]
    fn crossing_strokes_take_two_tones_and_back_and_forth_one() {
        let d = with(Behaviour::direction());
        let at = |dir: f32| colour_at(GREEN, &d, &sample(|s| s.direction = dir), 0);
        assert_eq!(at(45.0), at(225.0));
        assert_ne!(at(45.0), at(135.0));
    }

    #[test]
    fn shine_follows_the_pegs_turn() {
        let d = with(Behaviour::shine());
        let turned = |deg: f32| lch(colour_at(GREEN, &d, &sample(|s| s.rotation = deg), 0)).l;
        // The light is straight up: unturned faces it, half a turn faces away.
        assert!(turned(0.0) > lch(GREEN).l + 0.05);
        assert!(turned(180.0) < lch(GREEN).l - 0.03);
        assert!(turned(0.0) > turned(60.0) && turned(60.0) > turned(120.0));
    }

    #[test]
    fn shimmer_holds_for_its_frames_then_moves() {
        let d = with(Behaviour::shimmer());
        let at = |frame: u32| colour_at(GREEN, &d, &sample(|s| s.frame = frame), 5);
        assert_eq!(at(0), at(1));
        let seen: std::collections::HashSet<[u8; 4]> = (0..20).map(|f| at(f * 2)).collect();
        assert!(seen.len() > 5);
        assert!(d.uses_frame() && !d.varies_along());
    }

    #[test]
    fn mix_picks_from_its_colours_and_the_swatch() {
        let mut b = Behaviour::mix(vec![[200, 40, 40], [40, 40, 200]]);
        b.amount = 1.0;
        let d = with(b);
        let seen: std::collections::HashSet<[u8; 4]> = (0..60)
            .map(|i| colour_at(GREEN, &d, &Sample::default(), seed(Id(i), Id(3), 0)))
            .collect();
        assert_eq!(
            seen,
            [GREEN, [200, 40, 40, 255], [40, 40, 200, 255]]
                .into_iter()
                .collect()
        );
    }

    fn line(points: &[[f32; 2]]) -> crate::stroke::Stroke {
        crate::stroke::Stroke {
            id: Id(77),
            kind: crate::stroke::StrokeKind::Brush,
            art: Default::default(),
            swatch: Id(3),
            min_width: 2.0,
            max_width: 8.0,
            points: points
                .iter()
                .map(|&[x, y]| crate::stroke::Point {
                    x,
                    y,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                })
                .collect(),
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        }
    }

    #[test]
    fn a_stroke_is_one_colour_unless_it_changes_along() {
        let stroke = line(&[[0.0, 0.0], [100.0, 0.0], [200.0, 0.0]]);
        let held = StrokePaint::new(
            &stroke,
            GREEN,
            &with(Behaviour::hue_per_stroke()),
            Id(3),
            0,
            0.0,
        );
        assert!(held.constant().is_some());
        let mut b = Behaviour::gradient([240, 200, 40]);
        b.amount = 1.0;
        let paint = StrokePaint::new(&stroke, GREEN, &with(b), Id(3), 0, 0.0);
        assert!(paint.constant().is_none());
        // Beside the start of the line, the swatch; beside its end, the other.
        assert_eq!(paint.at([0.0, 3.0]), GREEN);
        let end = paint.at([200.0, -3.0]);
        assert!(
            end.iter()
                .zip([240u8, 200, 40])
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{end:?}"
        );
        // Halfway along, halfway between.
        let mid = lch(paint.at([100.0, 2.0])).l;
        assert!(mid > lch(GREEN).l && mid < lch([240, 200, 40, 255]).l);
    }
}
