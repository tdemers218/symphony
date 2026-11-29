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
    /// Builds each output channel from any input channel (Channel Swap).
    ChannelSwap {
        red: Channel,
        green: Channel,
        blue: Channel,
        alpha: Channel,
    },
    /// Lets only the ticked channels through (Channel Selector). Without
    /// alpha, the image lands as if its alpha were red + green + blue.
    ChannelSelector {
        red: bool,
        green: bool,
        blue: bool,
        alpha: bool,
    },
    /// Up to four flat colours by brightness, like cel shading (Colour
    /// Banding). A band's colour covers pixels at least as bright as its
    /// threshold (0 to 100; 100 leaves the band out).
    ColourBanding { bands: [Band; 4] },
    /// Keys out one colour (Chroma-Keying). `threshold`, the points and
    /// the distance from the key are all 0 to 1.
    ChromaKeying {
        colour: [u8; 4],
        black_point: f32,
        white_point: f32,
        blur_passes: f32,
        adjacent_pixels: f32,
        threshold_matte: bool,
        threshold: f32,
    },
    /// Multiplies every pixel's opacity (1 to 100; Harmony starts at 1.8).
    IncreaseOpacity { factor: f32 },
    /// Pixels with alpha above `threshold` (0 to 255) become opaque, the
    /// rest clear: hard edges for a matte (Remove Transparency).
    RemoveTransparency { threshold: f32 },
    /// Grows (positive) or shrinks (negative) the shape by `radius` pixels
    /// (Matte-Resize).
    MatteResize { radius: f32 },
    /// Breaks up colour banding with fine noise (Dither). `magnitude` 1 is
    /// even; above 1 leans brighter. `correlate` moves red, green and blue
    /// together.
    Dither { magnitude: f32, correlate: bool },
    // Symphony's own, after other animation and paint apps.
    /// A line of `colour` around the shape, `width` pixels wide.
    Outline {
        width: f32,
        colour: [u8; 4],
        /// Leave only the line, without the artwork inside.
        outline_only: bool,
    },
    /// `levels` steps per channel (2 to 64), for flat, poster-like colour.
    Posterize { levels: f32 },
    /// Recolours by brightness: dark parts take `shadows`, bright parts
    /// `highlights`, `amount` (0 to 1) of the way.
    GradientMap {
        shadows: [u8; 4],
        highlights: [u8; 4],
        amount: f32,
    },
    /// Shades the picture's edges toward `colour`. `size` is where the
    /// shading starts and `softness` how far it fades, as shares of the
    /// distance from the centre to a corner.
    Vignette {
        amount: f32,
        size: f32,
        softness: f32,
        colour: [u8; 4],
    },
    /// Red and blue split apart by `amount` pixels along `angle` degrees,
    /// like a cheap lens.
    ChromaticAberration { amount: f32, angle: f32 },
    /// Dots on a grid, bigger where the image is darker, as in print.
    Halftone {
        /// The grid's spacing in pixels.
        size: f32,
        angle: f32,
        colour: [u8; 4],
        /// Dots in the image's own colours instead of `colour`.
        source_colour: bool,
    },
    /// Keeps only the edges, as lines of `colour`; `strength` 0 to 4.
    FindEdges { strength: f32, colour: [u8; 4] },
    /// Moves pixels around: Wave, Ripple, Twirl, Bulge, Turbulence,
    /// Turbulent Noise, Refract or Kaleidoscope (distort.rs).
    Distort(crate::distort::Distort),
    /// A height for every pixel, then the height, its normals or the
    /// artwork lit across it (height.rs).
    HeightMap(crate::height::HeightMap),
}

/// A channel to read from (Channel Swap's choices).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel {
    Red,
    Green,
    Blue,
    Alpha,
    Luminance,
    Hue,
    Saturation,
    Lightness,
    FullOn,
    FullOff,
}

impl Channel {
    pub const ALL: [Self; 10] = [
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Alpha,
        Self::Luminance,
        Self::Hue,
        Self::Saturation,
        Self::Lightness,
        Self::FullOn,
        Self::FullOff,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Alpha => "Alpha",
            Self::Luminance => "Luminance",
            Self::Hue => "Hue",
            Self::Saturation => "Saturation",
            Self::Lightness => "Lightness",
            Self::FullOn => "Full On",
            Self::FullOff => "Full Off",
        }
    }
}

/// One of Colour Banding's four colours.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    /// 0 to 100; 100 leaves the band out.
    pub threshold: f32,
    pub colour: [u8; 4],
    /// Softens the band's edge, in pixels.
    pub blur: f32,
}

impl Filter {
    /// Every filter at its starting settings, in the Node Library's order.
    pub const ALL: [Filter; 32] = [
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
        Filter::ChannelSwap {
            red: Channel::Red,
            green: Channel::Green,
            blue: Channel::Blue,
            alpha: Channel::Alpha,
        },
        Filter::ChannelSelector {
            red: true,
            green: true,
            blue: true,
            alpha: true,
        },
        Filter::ColourBanding {
            bands: [
                Band {
                    threshold: 0.0,
                    colour: [52, 46, 92, 255],
                    blur: 0.0,
                },
                Band {
                    threshold: 35.0,
                    colour: [126, 112, 176, 255],
                    blur: 0.0,
                },
                Band {
                    threshold: 70.0,
                    colour: [232, 222, 244, 255],
                    blur: 0.0,
                },
                Band {
                    threshold: 100.0,
                    colour: [255, 255, 255, 255],
                    blur: 0.0,
                },
            ],
        },
        Filter::ChromaKeying {
            colour: [0, 177, 64, 255],
            black_point: 0.05,
            white_point: 0.7,
            blur_passes: 0.0,
            adjacent_pixels: 1.0,
            threshold_matte: false,
            threshold: 0.1,
        },
        Filter::IncreaseOpacity { factor: 1.8 },
        Filter::RemoveTransparency { threshold: 128.0 },
        Filter::MatteResize { radius: 4.0 },
        Filter::Dither {
            magnitude: 1.0,
            correlate: true,
        },
        Filter::Outline {
            width: 4.0,
            colour: [20, 20, 24, 255],
            outline_only: false,
        },
        Filter::Posterize { levels: 4.0 },
        Filter::GradientMap {
            shadows: [40, 24, 72, 255],
            highlights: [255, 214, 150, 255],
            amount: 1.0,
        },
        Filter::Vignette {
            amount: 0.6,
            size: 0.55,
            softness: 0.45,
            colour: [0, 0, 0, 255],
        },
        Filter::ChromaticAberration {
            amount: 3.0,
            angle: 0.0,
        },
        Filter::Halftone {
            size: 8.0,
            angle: 45.0,
            colour: [20, 20, 24, 255],
            source_colour: true,
        },
        Filter::FindEdges {
            strength: 1.0,
            colour: [20, 20, 24, 255],
        },
        Filter::Distort(crate::distort::Distort::ALL[0]),
        Filter::HeightMap(crate::height::HeightMap {
            source: crate::height::HeightSource::Inflate,
            width: 40.0,
            smooth: 2.0,
            invert: false,
            strength: 2.0,
            output: crate::height::HeightOutput::Shaded,
            light_angle: 135.0,
            light_elevation: 45.0,
            intensity: 1.0,
            ambient: 0.35,
            light_colour: [255, 250, 240, 255],
            bands: 0.0,
        }),
    ];

    /// Whether Harmony 27 has this filter (the rest are Symphony's own).
    pub fn in_harmony(self) -> bool {
        !matches!(
            self,
            Filter::Outline { .. }
                | Filter::Posterize { .. }
                | Filter::GradientMap { .. }
                | Filter::Vignette { .. }
                | Filter::ChromaticAberration { .. }
                | Filter::Halftone { .. }
                | Filter::FindEdges { .. }
        )
    }

    /// The Node Library heading it's under.
    pub fn group(self) -> &'static str {
        use Filter::*;
        match self {
            ColourScale { .. }
            | HueSaturation { .. }
            | BrightnessContrast { .. }
            | Contrast { .. }
            | Gamma { .. }
            | Greyscale { .. }
            | Negate { .. }
            | Levels { .. }
            | ChannelSwap { .. }
            | ChannelSelector { .. }
            | ColourBanding { .. }
            | Dither { .. }
            | Posterize { .. }
            | GradientMap { .. } => "Colour",
            Glow { .. }
            | Shadow { .. }
            | Bloom { .. }
            | Median { .. }
            | UnsharpMask { .. }
            | HeightMap(_) => "Light and Detail",
            LuminanceThreshold { .. }
            | ChromaKeying { .. }
            | IncreaseOpacity { .. }
            | RemoveTransparency { .. }
            | MatteResize { .. } => "Matte",
            Pixelate { .. }
            | Outline { .. }
            | Vignette { .. }
            | ChromaticAberration { .. }
            | Halftone { .. }
            | FindEdges { .. }
            | Distort(_) => "Stylize",
        }
    }

    /// The headings, in the Node Library's order.
    pub const GROUPS: [&'static str; 4] = ["Colour", "Light and Detail", "Matte", "Stylize"];

    /// The filter as it renders on `frame`: settings that move by
    /// themselves (Distort's speeds) are moved on.
    pub fn at_frame(self, frame: u32) -> Self {
        match self {
            Filter::Distort(d) => Filter::Distort(d.at_frame(frame)),
            other => other,
        }
    }

    /// Reads the matte port as an input (Distort's Refract), rather than
    /// as a limit on what changes.
    pub fn reads_matte(self) -> bool {
        match self {
            Filter::Distort(d) => d.reads_matte(),
            Filter::HeightMap(h) => h.source == crate::height::HeightSource::Custom,
            _ => false,
        }
    }

    /// Uses a trained model (docs/AI-POLICY.md).
    pub fn is_assisted(self) -> bool {
        matches!(self, Filter::HeightMap(h) if h.source.is_assisted())
    }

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
            Filter::ChannelSwap { .. } => "Channel Swap",
            Filter::ChannelSelector { .. } => "Channel Selector",
            Filter::ColourBanding { .. } => "Colour Banding",
            Filter::ChromaKeying { .. } => "Chroma-Keying",
            Filter::IncreaseOpacity { .. } => "Increase-Opacity",
            Filter::RemoveTransparency { .. } => "Remove Transparency",
            Filter::MatteResize { .. } => "Matte-Resize",
            Filter::Dither { .. } => "Dither",
            Filter::Outline { .. } => "Outline",
            Filter::Posterize { .. } => "Posterize",
            Filter::GradientMap { .. } => "Gradient Map",
            Filter::Vignette { .. } => "Vignette",
            Filter::ChromaticAberration { .. } => "Chromatic Aberration",
            Filter::Halftone { .. } => "Halftone",
            Filter::FindEdges { .. } => "Find Edges",
            Filter::Distort(_) => "Distort",
            Filter::HeightMap(_) => "Height Map",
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
            Filter::ChannelSwap { .. } => "Builds each channel from another, e.g. red from blue.",
            Filter::ChannelSelector { .. } => "Lets only the chosen colour channels through.",
            Filter::ColourBanding { .. } => {
                "Up to four flat colours by brightness, for a cel-shaded look."
            }
            Filter::ChromaKeying { .. } => "Removes one background colour, such as a green screen.",
            Filter::IncreaseOpacity { .. } => "Makes see-through parts more solid.",
            Filter::RemoveTransparency { .. } => {
                "Makes soft edges hard: each pixel solid or clear."
            }
            Filter::MatteResize { .. } => "Grows or shrinks the shape, for a matte or a choke.",
            Filter::Dither { .. } => "Adds fine noise that hides banding in gradients.",
            Filter::Outline { .. } => "Draws a line of one colour around the artwork.",
            Filter::Posterize { .. } => "Cuts colours down to a few flat steps.",
            Filter::GradientMap { .. } => {
                "Recolours dark and bright parts with two colours, like a duotone."
            }
            Filter::Vignette { .. } => "Darkens or tints the picture's edges.",
            Filter::ChromaticAberration { .. } => {
                "Splits red and blue apart, like a lens fringe or a glitch."
            }
            Filter::Halftone { .. } => "Turns shading into print dots, for a comic look.",
            Filter::FindEdges { .. } => "Keeps only the edges, as lines.",
            Filter::Distort(_) => {
                "Waves, ripples, twirls, bulges, turbulence, noise, refraction or a kaleidoscope."
            }
            Filter::HeightMap(_) => {
                "Gives artwork height, then shows it, its normals, or lights the artwork."
            }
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
            Filter::ChannelSwap { .. } => "channel swap shuffle rgb red green blue switch",
            Filter::ChannelSelector { .. } => "channel selector rgb red green blue only isolate",
            Filter::ColourBanding { .. } => {
                "colour color banding toon cel shading bands steps flat tone"
            }
            Filter::ChromaKeying { .. } => {
                "chroma key keying green screen blue screen remove background"
            }
            Filter::IncreaseOpacity { .. } => "increase opacity solid alpha thicken",
            Filter::RemoveTransparency { .. } => {
                "remove transparency hard edge alias alpha threshold"
            }
            Filter::MatteResize { .. } => "matte resize grow shrink choke spread dilate erode",
            Filter::Dither { .. } => "dither banding noise gradient smooth",
            Filter::Outline { .. } => "outline stroke border line edge sticker contour",
            Filter::Posterize { .. } => "posterize posterise flat steps levels reduce colours",
            Filter::GradientMap { .. } => "gradient map duotone tint recolour grade mood",
            Filter::Vignette { .. } => "vignette edges darken corners frame lens",
            Filter::ChromaticAberration { .. } => {
                "chromatic aberration rgb split fringe glitch lens offset"
            }
            Filter::Halftone { .. } => "halftone dots comic print manga screentone pop art",
            Filter::FindEdges { .. } => "find edges detect lines sketch contour emboss",
            Filter::Distort(_) => {
                "distort distortion wave warp ripple water heat haze wobble twirl swirl twist \
                 bulge pinch spherize fisheye turbulence turbulent noise perlin simplex clouds \
                 refract glass lens kaleidoscope mirror displace"
            }
            Filter::HeightMap(_) => {
                "height map depth bump normal map light lighting shade shading relief \
                 inflate bevel emboss 3d volume rim"
            }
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
            (ColourBanding { bands }, ColourBanding { bands: next }) => ColourBanding {
                bands: std::array::from_fn(|i| Band {
                    threshold: l(bands[i].threshold, next[i].threshold),
                    colour: c(bands[i].colour, next[i].colour),
                    blur: l(bands[i].blur, next[i].blur),
                }),
            },
            (
                ChromaKeying {
                    colour,
                    black_point,
                    white_point,
                    blur_passes,
                    adjacent_pixels,
                    threshold_matte,
                    threshold,
                },
                ChromaKeying {
                    colour: k,
                    black_point: b,
                    white_point: w,
                    blur_passes: p,
                    adjacent_pixels: a,
                    threshold: t,
                    ..
                },
            ) => ChromaKeying {
                colour: c(colour, k),
                black_point: l(black_point, b),
                white_point: l(white_point, w),
                blur_passes: l(blur_passes, p),
                adjacent_pixels: l(adjacent_pixels, a),
                threshold_matte,
                threshold: l(threshold, t),
            },
            (IncreaseOpacity { factor }, IncreaseOpacity { factor: f }) => IncreaseOpacity {
                factor: l(factor, f),
            },
            (RemoveTransparency { threshold }, RemoveTransparency { threshold: k }) => {
                RemoveTransparency {
                    threshold: l(threshold, k),
                }
            }
            (MatteResize { radius }, MatteResize { radius: r }) => MatteResize {
                radius: l(radius, r),
            },
            (
                Dither {
                    magnitude,
                    correlate,
                },
                Dither { magnitude: m, .. },
            ) => Dither {
                magnitude: l(magnitude, m),
                correlate,
            },
            (
                Outline {
                    width,
                    colour,
                    outline_only,
                },
                Outline {
                    width: w,
                    colour: k,
                    ..
                },
            ) => Outline {
                width: l(width, w),
                colour: c(colour, k),
                outline_only,
            },
            (Posterize { levels }, Posterize { levels: n }) => Posterize {
                levels: l(levels, n),
            },
            (
                GradientMap {
                    shadows,
                    highlights,
                    amount,
                },
                GradientMap {
                    shadows: d,
                    highlights: h,
                    amount: a,
                },
            ) => GradientMap {
                shadows: c(shadows, d),
                highlights: c(highlights, h),
                amount: l(amount, a),
            },
            (
                Vignette {
                    amount,
                    size,
                    softness,
                    colour,
                },
                Vignette {
                    amount: a,
                    size: z,
                    softness: f,
                    colour: k,
                },
            ) => Vignette {
                amount: l(amount, a),
                size: l(size, z),
                softness: l(softness, f),
                colour: c(colour, k),
            },
            (
                ChromaticAberration { amount, angle },
                ChromaticAberration {
                    amount: a,
                    angle: g,
                },
            ) => ChromaticAberration {
                amount: l(amount, a),
                angle: l(angle, g),
            },
            (
                Halftone {
                    size,
                    angle,
                    colour,
                    source_colour,
                },
                Halftone {
                    size: z,
                    angle: g,
                    colour: k,
                    ..
                },
            ) => Halftone {
                size: l(size, z),
                angle: l(angle, g),
                colour: c(colour, k),
                source_colour,
            },
            (
                FindEdges { strength, colour },
                FindEdges {
                    strength: k,
                    colour: o,
                },
            ) => FindEdges {
                strength: l(strength, k),
                colour: c(colour, o),
            },
            (Distort(a), Distort(b)) => Distort(a.between(b, t)),
            (HeightMap(a), HeightMap(b)) => HeightMap(a.between(b, t)),
            // Channel choices and switches hold until the next key.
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
    fn every_filter_is_under_a_library_heading() {
        for f in Filter::ALL {
            assert!(Filter::GROUPS.contains(&f.group()), "{}", f.title());
        }
    }

    #[test]
    fn a_different_filter_holds_until_its_key() {
        let a = Filter::ALL[0];
        assert_eq!(a.between(Filter::ALL[1], 0.5), a);
    }
}
