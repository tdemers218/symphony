//! The Distort filter: one node for every way of moving pixels around.
//! It brings together Harmony 27.1's Turbulence, Turbulent Noise and
//! Refract (their settings named as on their Layer Properties pages) with
//! distortions from other animation and paint apps: Wave, Ripple, Twirl,
//! Bulge and Kaleidoscope. One node with a Type menu instead of eight
//! nodes, so the Node Library stays short.
//!
//! Sizes are in stage pixels. Centres are stage positions (0, 0 is the
//! middle of the stage). The pixel work is in symphony-render (distort.rs).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Distort {
    /// Ripples sideways in waves `wavelength` apart, travelling along
    /// `angle` degrees.
    Wave {
        amplitude: f32,
        wavelength: f32,
        angle: f32,
        phase: f32,
        /// Degrees of `phase` added each frame, so the waves move by
        /// themselves.
        speed: f32,
    },
    /// Rings spreading from `centre`, like a drop in water.
    Ripple {
        amplitude: f32,
        wavelength: f32,
        centre: [f32; 2],
        phase: f32,
        speed: f32,
    },
    /// Turns the middle of a circle further than its edge.
    Twirl {
        angle: f32,
        radius: f32,
        centre: [f32; 2],
    },
    /// Swells the middle of a circle out (positive) or pinches it in.
    Bulge {
        amount: f32,
        radius: f32,
        centre: [f32; 2],
    },
    /// Pushes pixels around with noise (Harmony's Turbulence). `amount`
    /// is the most a pixel moves, across and down.
    Turbulence {
        amount: [f32; 2],
        /// Keep the frame's edges in place.
        pinning: bool,
        noise: Noise,
    },
    /// Replaces the image with grey noise, inside its shape (Harmony's
    /// Turbulent Noise, with the input as its matte).
    TurbulentNoise { noise: Noise },
    /// Bends the image as if seen through the matte on the second port,
    /// like glass or water (Harmony's Refract).
    Refract { intensity: f32, height: f32 },
    /// Mirrors one wedge around `centre` into `segments` pairs.
    Kaleidoscope {
        segments: f32,
        angle: f32,
        centre: [f32; 2],
    },
}

/// The noise Turbulence and Turbulent Noise share (their pages list the
/// same settings; Fractal Type is Turbulence's).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Noise {
    pub kind: NoiseType,
    pub fractal: FractalType,
    /// Features per 100 stage pixels, across and down.
    pub frequency: [f32; 2],
    pub offset: [f32; 2],
    pub seed: u32,
    pub evolution: f32,
    /// How much faster each finer layer evolves.
    pub evolution_frequency: f32,
    /// Extra layers of finer noise, 0 to 7.
    pub complexity: f32,
    /// How strong each finer layer is, 0 to 1.
    pub gain: f32,
    /// How much finer each layer is (more than 1).
    pub sub_scaling: f32,
    /// Evolution added each frame (Symphony's), so the noise churns by
    /// itself.
    pub speed: f32,
}

impl Default for Noise {
    fn default() -> Self {
        Noise {
            kind: NoiseType::Perlin,
            fractal: FractalType::FractionalBrownian,
            frequency: [1.5, 1.5],
            offset: [0.0, 0.0],
            seed: 0,
            evolution: 0.0,
            evolution_frequency: 1.0,
            complexity: 2.0,
            gain: 0.5,
            sub_scaling: 2.0,
            speed: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoiseType {
    Perlin,
    Simplex,
    Sinusoidal,
    SubScaling,
    Rocky,
    SmallBumps,
}

impl NoiseType {
    pub const ALL: [Self; 6] = [
        Self::Perlin,
        Self::Simplex,
        Self::Sinusoidal,
        Self::SubScaling,
        Self::Rocky,
        Self::SmallBumps,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Perlin => "Perlin",
            Self::Simplex => "Simplex",
            Self::Sinusoidal => "Sinusoidal",
            Self::SubScaling => "Sub Scaling",
            Self::Rocky => "Rocky",
            Self::SmallBumps => "Small Bumps",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FractalType {
    TurbulentTwist,
    FractionalBrownian,
    Threshold,
    InvertThreshold,
    Terrain,
}

impl FractalType {
    pub const ALL: [Self; 5] = [
        Self::TurbulentTwist,
        Self::FractionalBrownian,
        Self::Threshold,
        Self::InvertThreshold,
        Self::Terrain,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::TurbulentTwist => "Turbulent Twist",
            Self::FractionalBrownian => "Fractional Brownian",
            Self::Threshold => "Threshold",
            Self::InvertThreshold => "Invert Threshold",
            Self::Terrain => "Terrain",
        }
    }
}

impl Distort {
    /// Every type at its starting settings, in the Type menu's order.
    pub const ALL: [Distort; 8] = [
        Distort::Wave {
            amplitude: 6.0,
            wavelength: 80.0,
            angle: 90.0,
            phase: 0.0,
            speed: 0.0,
        },
        Distort::Ripple {
            amplitude: 6.0,
            wavelength: 60.0,
            centre: [0.0, 0.0],
            phase: 0.0,
            speed: 0.0,
        },
        Distort::Twirl {
            angle: 90.0,
            radius: 300.0,
            centre: [0.0, 0.0],
        },
        Distort::Bulge {
            amount: 0.5,
            radius: 300.0,
            centre: [0.0, 0.0],
        },
        Distort::Turbulence {
            amount: [20.0, 20.0],
            pinning: false,
            noise: Noise {
                kind: NoiseType::Perlin,
                fractal: FractalType::FractionalBrownian,
                frequency: [1.5, 1.5],
                offset: [0.0, 0.0],
                seed: 0,
                evolution: 0.0,
                evolution_frequency: 1.0,
                complexity: 2.0,
                gain: 0.5,
                sub_scaling: 2.0,
                speed: 0.0,
            },
        },
        Distort::TurbulentNoise {
            noise: Noise {
                kind: NoiseType::Perlin,
                fractal: FractalType::FractionalBrownian,
                frequency: [1.5, 1.5],
                offset: [0.0, 0.0],
                seed: 0,
                evolution: 0.0,
                evolution_frequency: 1.0,
                complexity: 2.0,
                gain: 0.5,
                sub_scaling: 2.0,
                speed: 0.0,
            },
        },
        Distort::Refract {
            intensity: 1.0,
            height: 12.0,
        },
        Distort::Kaleidoscope {
            segments: 6.0,
            angle: 0.0,
            centre: [0.0, 0.0],
        },
    ];

    pub fn title(self) -> &'static str {
        match self {
            Distort::Wave { .. } => "Wave",
            Distort::Ripple { .. } => "Ripple",
            Distort::Twirl { .. } => "Twirl",
            Distort::Bulge { .. } => "Bulge",
            Distort::Turbulence { .. } => "Turbulence",
            Distort::TurbulentNoise { .. } => "Turbulent Noise",
            Distort::Refract { .. } => "Refract",
            Distort::Kaleidoscope { .. } => "Kaleidoscope",
        }
    }

    /// Reads the matte port as its input (Refract's height), rather than
    /// as a limit on what changes.
    pub fn reads_matte(self) -> bool {
        matches!(self, Distort::Refract { .. })
    }

    /// The same type: keys between them ease.
    fn same_type(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    pub fn at_frame(self, frame: u32) -> Self {
        let f = frame as f32;
        match self {
            Distort::Wave {
                amplitude,
                wavelength,
                angle,
                phase,
                speed,
            } => Distort::Wave {
                amplitude,
                wavelength,
                angle,
                phase: phase + speed * f,
                speed,
            },
            Distort::Ripple {
                amplitude,
                wavelength,
                centre,
                phase,
                speed,
            } => Distort::Ripple {
                amplitude,
                wavelength,
                centre,
                phase: phase + speed * f,
                speed,
            },
            Distort::Turbulence {
                amount,
                pinning,
                noise,
            } => Distort::Turbulence {
                amount,
                pinning,
                noise: noise.at_frame(f),
            },
            Distort::TurbulentNoise { noise } => Distort::TurbulentNoise {
                noise: noise.at_frame(f),
            },
            other => other,
        }
    }

    /// Part way (`t`) to `next`. Numbers ease; types and switches hold.
    pub fn between(self, next: Self, t: f32) -> Self {
        if !self.same_type(next) {
            return self;
        }
        let l = |a: f32, b: f32| a + (b - a) * t;
        let l2 = |a: [f32; 2], b: [f32; 2]| [l(a[0], b[0]), l(a[1], b[1])];
        use Distort::*;
        match (self, next) {
            (
                Wave {
                    amplitude,
                    wavelength,
                    angle,
                    phase,
                    speed,
                },
                Wave {
                    amplitude: a,
                    wavelength: w,
                    angle: g,
                    phase: p,
                    speed: v,
                },
            ) => Wave {
                amplitude: l(amplitude, a),
                wavelength: l(wavelength, w),
                angle: l(angle, g),
                phase: l(phase, p),
                speed: l(speed, v),
            },
            (
                Ripple {
                    amplitude,
                    wavelength,
                    centre,
                    phase,
                    speed,
                },
                Ripple {
                    amplitude: a,
                    wavelength: w,
                    centre: c,
                    phase: p,
                    speed: v,
                },
            ) => Ripple {
                amplitude: l(amplitude, a),
                wavelength: l(wavelength, w),
                centre: l2(centre, c),
                phase: l(phase, p),
                speed: l(speed, v),
            },
            (
                Twirl {
                    angle,
                    radius,
                    centre,
                },
                Twirl {
                    angle: g,
                    radius: r,
                    centre: c,
                },
            ) => Twirl {
                angle: l(angle, g),
                radius: l(radius, r),
                centre: l2(centre, c),
            },
            (
                Bulge {
                    amount,
                    radius,
                    centre,
                },
                Bulge {
                    amount: a,
                    radius: r,
                    centre: c,
                },
            ) => Bulge {
                amount: l(amount, a),
                radius: l(radius, r),
                centre: l2(centre, c),
            },
            (
                Turbulence {
                    amount,
                    pinning,
                    noise,
                },
                Turbulence {
                    amount: a,
                    noise: n,
                    ..
                },
            ) => Turbulence {
                amount: l2(amount, a),
                pinning,
                noise: noise.between(n, t),
            },
            (TurbulentNoise { noise }, TurbulentNoise { noise: n }) => TurbulentNoise {
                noise: noise.between(n, t),
            },
            (
                Refract { intensity, height },
                Refract {
                    intensity: i,
                    height: h,
                },
            ) => Refract {
                intensity: l(intensity, i),
                height: l(height, h),
            },
            (
                Kaleidoscope {
                    segments,
                    angle,
                    centre,
                },
                Kaleidoscope {
                    segments: s,
                    angle: g,
                    centre: c,
                },
            ) => Kaleidoscope {
                segments: l(segments, s),
                angle: l(angle, g),
                centre: l2(centre, c),
            },
            _ => self,
        }
    }
}

impl Noise {
    fn at_frame(self, frame: f32) -> Self {
        Noise {
            evolution: self.evolution + self.speed * frame,
            ..self
        }
    }

    fn between(self, next: Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        let l2 = |a: [f32; 2], b: [f32; 2]| [l(a[0], b[0]), l(a[1], b[1])];
        Noise {
            frequency: l2(self.frequency, next.frequency),
            offset: l2(self.offset, next.offset),
            evolution: l(self.evolution, next.evolution),
            evolution_frequency: l(self.evolution_frequency, next.evolution_frequency),
            complexity: l(self.complexity, next.complexity),
            gain: l(self.gain, next.gain),
            sub_scaling: l(self.sub_scaling, next.sub_scaling),
            speed: l(self.speed, next.speed),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_has_its_own_name() {
        let mut names: Vec<_> = Distort::ALL.iter().map(|d| d.title()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Distort::ALL.len());
    }

    #[test]
    fn noise_starts_at_its_default() {
        let Distort::TurbulentNoise { noise } = Distort::ALL[5] else {
            panic!("Turbulent Noise moved");
        };
        assert_eq!(noise, Noise::default());
    }

    #[test]
    fn speed_moves_waves_and_noise_each_frame() {
        let Distort::Ripple { phase, .. } = (Distort::Ripple {
            amplitude: 1.0,
            wavelength: 10.0,
            centre: [0.0; 2],
            phase: 5.0,
            speed: 2.0,
        })
        .at_frame(10) else {
            panic!()
        };
        assert_eq!(phase, 25.0);
        let noise = Noise {
            speed: 0.5,
            ..Noise::default()
        };
        assert_eq!(noise.at_frame(4.0).evolution, 2.0);
    }

    #[test]
    fn different_types_hold_until_the_key() {
        let a = Distort::ALL[0];
        assert_eq!(a.between(Distort::ALL[2], 0.5), a);
    }
}
