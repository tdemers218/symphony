//! The Height Map filter: a height for every pixel of the artwork, then
//! the height itself, its surface normals, or the artwork lit by a light
//! across that surface. The first step toward material data and live
//! lighting (docs/plans/feature-direction.md, section E).
//!
//! Heights come from the artist first: a map of their own (Custom), or
//! one built from the artwork's outline (Inflate, Bevel). Estimate is an
//! assisted tool (docs/AI-POLICY.md): a downloadable model guesses the
//! height from the picture, on this computer only, and only once the
//! artist has turned AI on and downloaded it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeightSource {
    /// The image on the second port: brighter is higher.
    Custom,
    /// A rounded dome filling the artwork's outline, like a balloon.
    Inflate,
    /// Flat on top, sloping down over `width` at the outline.
    Bevel,
    /// A downloaded model's guess (assisted; off unless turned on).
    Estimate,
}

impl HeightSource {
    pub const ALL: [Self; 4] = [Self::Custom, Self::Inflate, Self::Bevel, Self::Estimate];

    pub fn title(self) -> &'static str {
        match self {
            Self::Custom => "Custom",
            Self::Inflate => "Inflate",
            Self::Bevel => "Bevel",
            Self::Estimate => "Estimate (assisted)",
        }
    }

    /// Uses a trained model (docs/AI-POLICY.md).
    pub fn is_assisted(self) -> bool {
        self == Self::Estimate
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeightOutput {
    /// Grey: white is high. Feeds Refract, Variable blur or a matte.
    Height,
    /// A normal map (red across, green down, blue up), as 3D apps use.
    Normals,
    /// The artwork lit by the light below.
    Shaded,
}

impl HeightOutput {
    pub const ALL: [Self; 3] = [Self::Height, Self::Normals, Self::Shaded];

    pub fn title(self) -> &'static str {
        match self {
            Self::Height => "Height",
            Self::Normals => "Normals",
            Self::Shaded => "Shaded",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeightMap {
    pub source: HeightSource,
    /// Inflate and Bevel: how far in from the outline the height rises,
    /// in stage pixels.
    pub width: f32,
    /// Softens the height over this many stage pixels.
    pub smooth: f32,
    pub invert: bool,
    /// How steep the surface is for normals and light, 0 to 10.
    pub strength: f32,
    pub output: HeightOutput,
    /// Where the light comes from: 0 is the right, 90 the top.
    pub light_angle: f32,
    /// 0 grazes the surface, 90 shines straight down on it.
    pub light_elevation: f32,
    pub intensity: f32,
    /// Light that reaches every part, 0 to 1.
    pub ambient: f32,
    pub light_colour: [u8; 4],
    /// 0: smooth shading. 2 or more: that many flat cel bands.
    pub bands: f32,
}

impl Default for HeightMap {
    fn default() -> Self {
        HeightMap {
            source: HeightSource::Inflate,
            width: 40.0,
            smooth: 2.0,
            invert: false,
            strength: 2.0,
            output: HeightOutput::Shaded,
            light_angle: 135.0,
            light_elevation: 45.0,
            intensity: 1.0,
            ambient: 0.35,
            light_colour: [255, 250, 240, 255],
            bands: 0.0,
        }
    }
}

impl HeightMap {
    /// Part way (`t`) to `next`: numbers ease; choices hold.
    pub fn between(self, next: Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        let c = |a: [u8; 4], b: [u8; 4]| {
            std::array::from_fn(|i| l(f32::from(a[i]), f32::from(b[i])).round() as u8)
        };
        HeightMap {
            width: l(self.width, next.width),
            smooth: l(self.smooth, next.smooth),
            strength: l(self.strength, next.strength),
            light_angle: l(self.light_angle, next.light_angle),
            light_elevation: l(self.light_elevation, next.light_elevation),
            intensity: l(self.intensity, next.intensity),
            ambient: l(self.ambient, next.ambient),
            light_colour: c(self.light_colour, next.light_colour),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_estimate_is_assisted() {
        let assisted: Vec<_> = HeightSource::ALL
            .into_iter()
            .filter(|s| s.is_assisted())
            .collect();
        assert_eq!(assisted, [HeightSource::Estimate]);
    }

    #[test]
    fn the_light_eases_and_the_source_holds() {
        let a = HeightMap::default();
        let b = HeightMap {
            source: HeightSource::Bevel,
            light_angle: 235.0,
            ..a
        };
        let mid = a.between(b, 0.5);
        assert_eq!(mid.light_angle, 185.0);
        assert_eq!(mid.source, HeightSource::Inflate);
    }
}
