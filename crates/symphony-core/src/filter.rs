//! Filter effects: per-pixel colour and image filters after Harmony 27.1's
//! Filter nodes (Colour-Scale, Hue-Saturation, Brightness Contrast, …).
//! The settings and their names follow each node's Layer Properties page.
//! The pixel work is in symphony-render (filters.rs).
//!
//! Every filter can take a matte on its second port, like Harmony's: only
//! the parts of the image the matte covers change (or the parts it
//! doesn't, with Invert Matte). Without a matte the whole image changes.

use crate::graph::BlendMode;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Filter {
    /// Multiplies each channel (Colour-Scale). 1 changes nothing.
    ColourScale {
        red: f32,
        green: f32,
        blue: f32,
        alpha: f32,
    },
    /// Hue offset in degrees (-360 to 360), saturation and lightness in
    /// percent (-100 to 100). With `colourize`, the image goes grey and is
    /// tinted with one colour made from the three values instead.
    HueSaturation {
        hue: f32,
        saturation: f32,
        lightness: f32,
        colourize: bool,
    },
    /// Both from -100 to 100; 0 changes nothing.
    BrightnessContrast { brightness: f32, contrast: f32 },
    /// Pixels darker than `mid_point` (0 to 1) are dark pixels. An
    /// adjustment of 1 changes nothing; less than 1 brightens, more
    /// darkens (as Harmony's page describes).
    Contrast {
        mid_point: f32,
        dark: f32,
        bright: f32,
    },
    /// Gamma for red, green and blue together, then for each channel.
    Gamma {
        rgb: f32,
        red: f32,
        green: f32,
        blue: f32,
        alpha: f32,
    },
    /// `percent` of the way to grey. With `matte_output` the colours stay
    /// and the grey becomes the transparency: black goes invisible.
    Greyscale { percent: f32, matte_output: bool },
    Negate {
        colour: bool,
        alpha: bool,
        /// Keep negated colour inside the drawing's shape.
        clamp_to_alpha: bool,
    },
    /// Colour Levels on all channels: input range, gamma, output range,
    /// each level from 0 to 1.
    Levels {
        input_black: f32,
        input_white: f32,
        gamma: f32,
        output_black: f32,
        output_white: f32,
    },
    /// The image becomes a soft light around its shape (Glow) or a soft
    /// silhouette (Shadow): `radius` blur, filled with `colour`, or with
    /// the drawing's own colours. Connect the drawing again in front to
    /// see it over its glow or shadow, as in Harmony.
    Glow {
        radius: f32,
        colour: [u8; 4],
        source_colour: bool,
        /// Multiplies onto what's behind instead of covering it.
        multiplicative: bool,
        intensity: f32,
    },
    Shadow {
        radius: f32,
        colour: [u8; 4],
        source_colour: bool,
        multiplicative: bool,
        intensity: f32,
    },
    /// Each pixel becomes the median of the pixels within `radius`:
    /// smooths noise, keeps edges.
    Median { radius: f32 },
    /// Square tiles; `factor` is the tile size as a share of the image
    /// width (Harmony's default is 0.0125).
    Pixelate { factor: f32 },
    /// Sharpens. `amount` in percent (0 to 500), `radius` 0 to 100,
    /// `threshold` 0 to 255: less local contrast than this is left alone.
    UnsharpMask {
        amount: f32,
        radius: f32,
        threshold: f32,
    },
    /// Keeps the parts brighter than `threshold` (0 to 1).
    LuminanceThreshold {
        threshold: f32,
        /// Spread what's left back over the whole range of brightness.
        soften: bool,
        gamma: f32,
        /// Output the kept brightness as grey, for use as a matte.
        greyscale_matte: bool,
    },
    /// Bright parts blurred into a soft bloom: Luminance Threshold, then
    /// a blur, then (optionally) blended onto the image itself.
    Bloom {
        threshold: f32,
        soften: bool,
        gamma: f32,
        radius: f32,
        composite: bool,
        mode: BlendMode,
    },
}

impl Filter {
    /// Every filter at its starting settings, in the Node Library's order.
    pub const ALL: [Filter; 15] = [
        Filter::BrightnessContrast {
            brightness: 0.0,
            contrast: 20.0,
        },
        Filter::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
            colourize: false,
        },
        Filter::ColourScale {
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            alpha: 1.0,
        },
        Filter::Levels {
            input_black: 0.0,
            input_white: 1.0,
            gamma: 1.0,
            output_black: 0.0,
            output_white: 1.0,
        },
        Filter::Contrast {
            mid_point: 0.5,
            dark: 1.0,
            bright: 1.0,
        },
        Filter::Gamma {
            rgb: 1.0,
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            alpha: 1.0,
        },
        Filter::Greyscale {
            percent: 100.0,
            matte_output: false,
        },
        Filter::Negate {
            colour: true,
            alpha: false,
            clamp_to_alpha: true,
        },
        Filter::Glow {
            radius: 16.0,
            colour: [255, 236, 170, 255],
            source_colour: false,
            multiplicative: false,
            intensity: 1.0,
        },
        Filter::Shadow {
            radius: 6.0,
            colour: [0, 0, 0, 128],
            source_colour: false,
            multiplicative: false,
            intensity: 1.0,
        },
        Filter::Median { radius: 2.0 },
        Filter::Pixelate { factor: 0.0125 },
        Filter::UnsharpMask {
            amount: 100.0,
            radius: 2.0,
            threshold: 0.0,
        },
        Filter::LuminanceThreshold {
            threshold: 0.6,
            soften: true,
            gamma: 1.0,
            greyscale_matte: false,
        },
        Filter::Bloom {
            threshold: 0.6,
            soften: true,
            gamma: 1.0,
            radius: 16.0,
            composite: true,
            mode: BlendMode::Screen,
        },
    ];

    /// Harmony's node name.
    pub fn title(self) -> &'static str {
        match self {
            Filter::ColourScale { .. } => "Colour-Scale",
            Filter::HueSaturation { .. } => "Hue-Saturation",
            Filter::BrightnessContrast { .. } => "Brightness Contrast",
            Filter::Contrast { .. } => "Contrast",
            Filter::Gamma { .. } => "Gamma",
            Filter::Greyscale { .. } => "Greyscale",
            Filter::Negate { .. } => "Negate",
            Filter::Levels { .. } => "Colour-Levels",
            Filter::Glow { .. } => "Glow",
            Filter::Shadow { .. } => "Shadow",
            Filter::Median { .. } => "Median",
            Filter::Pixelate { .. } => "Pixelate",
            Filter::UnsharpMask { .. } => "Unsharp Mask",
            Filter::LuminanceThreshold { .. } => "Luminance Threshold",
            Filter::Bloom { .. } => "Bloom",
        }
    }

    /// One line for the Node Library.
    pub fn description(self) -> &'static str {
        match self {
            Filter::ColourScale { .. } => {
                "Multiplies the red, green, blue and alpha values, e.g. for day-to-night."
            }
            Filter::HueSaturation { .. } => {
                "Shifts hue, saturation and lightness, or tints the image one colour."
            }
            Filter::BrightnessContrast { .. } => "Brightens, darkens or adds contrast.",
            Filter::Contrast { .. } => {
                "Changes contrast separately for pixels darker and brighter than a midpoint."
            }
            Filter::Gamma { .. } => "Gamma correction for all channels or one at a time.",
            Filter::Greyscale { .. } => "Turns the image grey, fully or partly.",
            Filter::Negate { .. } => "Inverts colours and/or transparency.",
            Filter::Levels { .. } => "Remaps the input range, midtones and output range.",
            Filter::Glow { .. } => "Turns the image into a soft glow around its shape.",
            Filter::Shadow { .. } => "Turns the image into a soft, see-through silhouette.",
            Filter::Median { .. } => "Smooths noise while keeping edges.",
            Filter::Pixelate { .. } => "Turns the image into square tiles.",
            Filter::UnsharpMask { .. } => "Sharpens the image.",
            Filter::LuminanceThreshold { .. } => "Keeps only the parts brighter than a threshold.",
            Filter::Bloom { .. } => "Makes bright parts bloom into a soft light.",
        }
    }

    /// Plain words people search with.
    pub fn words(self) -> &'static str {
        match self {
            Filter::ColourScale { .. } => "colour color scale multiply tint night day channels",
            Filter::HueSaturation { .. } => {
                "hue saturation lightness colourize colorize sepia tint recolour vivid"
            }
            Filter::BrightnessContrast { .. } => "brightness contrast brighter darker exposure",
            Filter::Contrast { .. } => "contrast midpoint dark bright punch",
            Filter::Gamma { .. } => "gamma midtones correction",
            Filter::Greyscale { .. } => "greyscale grayscale desaturate black white mono",
            Filter::Negate { .. } => "negate invert negative inverse",
            Filter::Levels { .. } => "levels input output black white point range",
            Filter::Glow { .. } => "glow light halo shine rim sun star aura",
            Filter::Shadow { .. } => "shadow drop silhouette cast",
            Filter::Median { .. } => "median noise denoise smooth despeckle",
            Filter::Pixelate { .. } => "pixelate mosaic pixel blocks censor",
            Filter::UnsharpMask { .. } => "unsharp mask sharpen sharp crisp detail",
            Filter::LuminanceThreshold { .. } => "luminance threshold bright key matte isolate",
            Filter::Bloom { .. } => "bloom glow bright light lamp specular",
        }
    }

    /// Glow and Shadow can land multiplied onto what's behind them.
    pub fn multiplies(self) -> bool {
        matches!(
            self,
            Filter::Glow {
                multiplicative: true,
                ..
            } | Filter::Shadow {
                multiplicative: true,
                ..
            }
        )
    }

    /// Part way (`t`) to `next` between two keys. Numbers ease; switches
    /// and blend modes hold until the next key. A different filter holds.
    pub fn between(self, next: Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        let c = |a: [u8; 4], b: [u8; 4]| {
            std::array::from_fn(|i| l(a[i] as f32, b[i] as f32).round() as u8)
        };
        use Filter::*;
        match (self, next) {
            (
                ColourScale {
                    red,
                    green,
                    blue,
                    alpha,
                },
                ColourScale {
                    red: r,
                    green: g,
                    blue: b,
                    alpha: a,
                },
            ) => ColourScale {
                red: l(red, r),
                green: l(green, g),
                blue: l(blue, b),
                alpha: l(alpha, a),
            },
            (
                HueSaturation {
                    hue,
                    saturation,
                    lightness,
                    colourize,
                },
                HueSaturation {
                    hue: h,
                    saturation: s,
                    lightness: v,
                    ..
                },
            ) => HueSaturation {
                hue: l(hue, h),
                saturation: l(saturation, s),
                lightness: l(lightness, v),
                colourize,
            },
            (
                BrightnessContrast {
                    brightness,
                    contrast,
                },
                BrightnessContrast {
                    brightness: b,
                    contrast: k,
                },
            ) => BrightnessContrast {
                brightness: l(brightness, b),
                contrast: l(contrast, k),
            },
            (
                Contrast {
                    mid_point,
                    dark,
                    bright,
                },
                Contrast {
                    mid_point: m,
                    dark: d,
                    bright: b,
                },
            ) => Contrast {
                mid_point: l(mid_point, m),
                dark: l(dark, d),
                bright: l(bright, b),
            },
            (
                Gamma {
                    rgb,
                    red,
                    green,
                    blue,
                    alpha,
                },
                Gamma {
                    rgb: k,
                    red: r,
                    green: g,
                    blue: b,
                    alpha: a,
                },
            ) => Gamma {
                rgb: l(rgb, k),
                red: l(red, r),
                green: l(green, g),
                blue: l(blue, b),
                alpha: l(alpha, a),
            },
            (
                Greyscale {
                    percent,
                    matte_output,
                },
                Greyscale { percent: p, .. },
            ) => Greyscale {
                percent: l(percent, p),
                matte_output,
            },
            (
                Levels {
                    input_black,
                    input_white,
                    gamma,
                    output_black,
                    output_white,
                },
                Levels {
                    input_black: ib,
                    input_white: iw,
                    gamma: g,
                    output_black: ob,
                    output_white: ow,
                },
            ) => Levels {
                input_black: l(input_black, ib),
                input_white: l(input_white, iw),
                gamma: l(gamma, g),
                output_black: l(output_black, ob),
                output_white: l(output_white, ow),
            },
            (
                Glow {
                    radius,
                    colour,
                    source_colour,
                    multiplicative,
                    intensity,
                },
                Glow {
                    radius: r,
                    colour: k,
                    intensity: i,
                    ..
                },
            ) => Glow {
                radius: l(radius, r),
                colour: c(colour, k),
                source_colour,
                multiplicative,
                intensity: l(intensity, i),
            },
            (
                Shadow {
                    radius,
                    colour,
                    source_colour,
                    multiplicative,
                    intensity,
                },
                Shadow {
                    radius: r,
                    colour: k,
                    intensity: i,
                    ..
                },
            ) => Shadow {
                radius: l(radius, r),
                colour: c(colour, k),
                source_colour,
                multiplicative,
                intensity: l(intensity, i),
            },
            (Median { radius }, Median { radius: r }) => Median {
                radius: l(radius, r),
            },
            (Pixelate { factor }, Pixelate { factor: f }) => Pixelate {
                factor: l(factor, f),
            },
            (
                UnsharpMask {
                    amount,
                    radius,
                    threshold,
                },
                UnsharpMask {
                    amount: a,
                    radius: r,
                    threshold: k,
                },
            ) => UnsharpMask {
                amount: l(amount, a),
                radius: l(radius, r),
                threshold: l(threshold, k),
            },
            (
                LuminanceThreshold {
                    threshold,
                    soften,
                    gamma,
                    greyscale_matte,
                },
                LuminanceThreshold {
                    threshold: k,
                    gamma: g,
                    ..
                },
            ) => LuminanceThreshold {
                threshold: l(threshold, k),
                soften,
                gamma: l(gamma, g),
                greyscale_matte,
            },
            (
                Bloom {
                    threshold,
                    soften,
                    gamma,
                    radius,
                    composite,
                    mode,
                },
                Bloom {
                    threshold: k,
                    gamma: g,
                    radius: r,
                    ..
                },
            ) => Bloom {
                threshold: l(threshold, k),
                soften,
                gamma: l(gamma, g),
                radius: l(radius, r),
                composite,
                mode,
            },
            _ => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_filter_has_its_own_name() {
        let mut names: Vec<_> = Filter::ALL.iter().map(|f| f.title()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Filter::ALL.len());
    }

    #[test]
    fn numbers_ease_between_keys_and_switches_hold() {
        let a = Filter::Greyscale {
            percent: 0.0,
            matte_output: false,
        };
        let b = Filter::Greyscale {
            percent: 100.0,
            matte_output: true,
        };
        assert_eq!(
            a.between(b, 0.25),
            Filter::Greyscale {
                percent: 25.0,
                matte_output: false
            }
        );
    }

    #[test]
    fn a_different_filter_holds_until_its_key() {
        let a = Filter::ALL[0];
        assert_eq!(a.between(Filter::ALL[1], 0.5), a);
    }
}
