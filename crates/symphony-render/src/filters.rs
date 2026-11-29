//! The pixel work for filter effects (symphony_core::filter). Images are
//! premultiplied RGBA; colour filters work on straight colour and
//! premultiply again, so edges stay clean.

use crate::{effects, stylize};
use symphony_core::filter::Filter;
use symphony_core::graph::{BlendMode, BlurMode};
use tiny_skia::Pixmap;

/// Rec. 709 luma of straight colour in 0..1.
pub(crate) fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Runs `f` on every pixel as straight colour and alpha in 0..1.
pub(crate) fn map(image: &mut Pixmap, f: impl Fn([f32; 4]) -> [f32; 4]) {
    map_indexed(image, |_, c| f(c));
}

/// `map`, with each pixel's index (row by row) for filters that depend on
/// where a pixel is.
pub(crate) fn map_indexed(image: &mut Pixmap, f: impl Fn(usize, [f32; 4]) -> [f32; 4]) {
    for (index, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let a = px[3] as f32 / 255.0;
        let straight = |v: u8| {
            if px[3] == 0 {
                0.0
            } else {
                (v as f32 / px[3] as f32).min(1.0)
            }
        };
        let out = f(
            index,
            [straight(px[0]), straight(px[1]), straight(px[2]), a],
        );
        let a = out[3].clamp(0.0, 1.0);
        for i in 0..3 {
            px[i] = (out[i].clamp(0.0, 1.0) * a * 255.0).round() as u8;
        }
        px[3] = (a * 255.0).round() as u8;
    }
}

/// Runs `f` on each colour channel through a 256-entry table (fast for
/// filters that treat channels alike and alone).
pub(crate) fn map_channels(
    image: &mut Pixmap,
    f: impl Fn(usize, f32) -> f32,
    alpha: Option<&dyn Fn(f32) -> f32>,
) {
    let tables: [[f32; 256]; 3] =
        std::array::from_fn(|ch| std::array::from_fn(|v| f(ch, v as f32 / 255.0)));
    let alpha_table: Option<[f32; 256]> =
        alpha.map(|f| std::array::from_fn(|v| f(v as f32 / 255.0)));
    map(image, |c| {
        let q = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as usize;
        [
            tables[0][q(c[0])],
            tables[1][q(c[1])],
            tables[2][q(c[2])],
            alpha_table.map_or(c[3], |t| t[q(c[3])]),
        ]
    });
}

fn gamma(v: f32, g: f32) -> f32 {
    if g <= 0.0 {
        return 0.0;
    }
    v.max(0.0).powf(1.0 / g)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r + m, g + m, b + m]
}

pub(crate) fn rgb_to_hsl(c: [f32; 3]) -> (f32, f32, f32) {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d <= f32::EPSILON {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(f32::EPSILON);
    let h = if max == c[0] {
        60.0 * ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if max == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    };
    (h, s.min(1.0), l)
}

/// -100 goes to black, 100 to white, proportionally (Hue-Saturation).
fn lighten(v: f32, lightness: f32) -> f32 {
    let k = (lightness / 100.0).clamp(-1.0, 1.0);
    if k < 0.0 {
        v * (1.0 + k)
    } else {
        v + (1.0 - v) * k
    }
}

pub fn apply(image: &mut Pixmap, filter: Filter, scale: f32) {
    match filter {
        Filter::ColourScale {
            red,
            green,
            blue,
            alpha,
        } => {
            let k = [red, green, blue];
            map(image, |c| {
                [c[0] * k[0], c[1] * k[1], c[2] * k[2], c[3] * alpha]
            });
        }
        Filter::HueSaturation {
            hue,
            saturation,
            lightness,
            colourize,
        } => map(image, |c| {
            let rgb = [c[0], c[1], c[2]];
            let out = if colourize {
                // Grey, then one colour over the levels of grey.
                let (_, _, l) = rgb_to_hsl([luma(rgb); 3]);
                let tinted = hsl_to_rgb(hue, (saturation / 100.0).clamp(0.0, 1.0), l);
                tinted.map(|v| lighten(v, lightness))
            } else {
                let (h, s, l) = rgb_to_hsl(rgb);
                let shifted = hsl_to_rgb(h + hue, s, l);
                let grey = luma(shifted);
                let k = 1.0 + (saturation / 100.0).clamp(-1.0, 1.0);
                shifted.map(|v| lighten(grey + (v - grey) * k, lightness))
            };
            [out[0], out[1], out[2], c[3]]
        }),
        Filter::BrightnessContrast {
            brightness,
            contrast,
        } => {
            // 0 keeps, 100 is a hard step at mid grey, -100 flat grey.
            let k =
                ((contrast.clamp(-100.0, 99.0) / 100.0 + 1.0) * std::f32::consts::FRAC_PI_4).tan();
            let b = brightness.clamp(-100.0, 100.0) / 100.0;
            map_channels(image, |_, v| (v + b - 0.5) * k + 0.5, None);
        }
        Filter::Contrast {
            mid_point,
            dark,
            bright,
        } => {
            let m = mid_point.clamp(0.001, 0.999);
            let (dark, bright) = (dark.max(0.01), bright.max(0.01));
            map_channels(
                image,
                |_, v| {
                    if v < m {
                        m * (v / m).powf(dark)
                    } else {
                        // Above 1 moves bright pixels down toward the
                        // midpoint (darker); below 1 lifts them.
                        1.0 - (1.0 - m) * ((1.0 - v) / (1.0 - m)).powf(1.0 / bright)
                    }
                },
                None,
            );
        }
        Filter::Gamma {
            rgb,
            red,
            green,
            blue,
            alpha,
        } => {
            let each = [red, green, blue];
            let a = move |v: f32| gamma(v, alpha);
            map_channels(image, |ch, v| gamma(gamma(v, rgb), each[ch]), Some(&a));
        }
        Filter::Greyscale {
            percent,
            matte_output,
        } => {
            let p = (percent / 100.0).clamp(0.0, 1.0);
            map(image, |c| {
                let y = luma([c[0], c[1], c[2]]);
                if matte_output {
                    [c[0], c[1], c[2], c[3] * (1.0 + (y - 1.0) * p)]
                } else {
                    let g = |v: f32| v + (y - v) * p;
                    [g(c[0]), g(c[1]), g(c[2]), c[3]]
                }
            });
        }
        Filter::Negate {
            colour,
            alpha,
            clamp_to_alpha,
        } => map(image, |c| {
            let (mut rgb, mut a) = ([c[0], c[1], c[2]], c[3]);
            if colour {
                if clamp_to_alpha {
                    rgb = rgb.map(|v| 1.0 - v);
                } else {
                    // Empty areas count as black, so they turn white too.
                    rgb = rgb.map(|v| 1.0 - v * a);
                    a = 1.0;
                }
            }
            if alpha {
                a = 1.0 - a;
            }
            [rgb[0], rgb[1], rgb[2], a]
        }),
        Filter::Levels {
            input_black,
            input_white,
            gamma: g,
            output_black,
            output_white,
        } => {
            let span = (input_white - input_black).abs().max(1.0 / 255.0);
            map_channels(
                image,
                |_, v| {
                    let v = ((v - input_black) / span).clamp(0.0, 1.0);
                    output_black + gamma(v, g) * (output_white - output_black)
                },
                None,
            );
        }
        Filter::Glow {
            radius,
            colour,
            source_colour,
            intensity,
            ..
        }
        | Filter::Shadow {
            radius,
            colour,
            source_colour,
            intensity,
            ..
        } => {
            if !source_colour {
                // The shape, filled with the colour.
                let k = colour[3] as f32 / 255.0;
                for px in image.data_mut().as_chunks_mut::<4>().0 {
                    let a = px[3] as f32 / 255.0 * k;
                    for i in 0..3 {
                        px[i] = (colour[i] as f32 * a).round() as u8;
                    }
                    px[3] = (a * 255.0).round() as u8;
                }
            }
            effects::blur(image, radius, BlurMode::Gaussian, scale);
            let k = intensity.clamp(0.0, 1.0);
            if k < 1.0 {
                for v in image.data_mut() {
                    *v = (*v as f32 * k).round() as u8;
                }
            }
        }
        Filter::Median { radius } => {
            let r = (radius * scale).round().clamp(0.0, 64.0) as usize;
            median(image, r);
        }
        Filter::Pixelate { factor } => {
            let cell = (factor.clamp(0.0, 1.0) * image.width() as f32)
                .round()
                .max(1.0) as u32;
            pixelate(image, cell);
        }
        Filter::UnsharpMask {
            amount,
            radius,
            threshold,
        } => {
            let mut blurred = image.clone();
            effects::blur(
                &mut blurred,
                radius.clamp(0.0, 100.0),
                BlurMode::Gaussian,
                scale,
            );
            let k = amount.clamp(0.0, 500.0) / 100.0;
            let threshold = threshold.clamp(0.0, 255.0);
            let soft = blurred.data();
            for (i, px) in image
                .data_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                let a = px[3] as f32;
                for ch in 0..3 {
                    let v = px[ch] as f32;
                    let diff = v - soft[i * 4 + ch] as f32;
                    if diff.abs() >= threshold {
                        px[ch] = (v + diff * k).round().clamp(0.0, a) as u8;
                    }
                }
            }
        }
        Filter::LuminanceThreshold {
            threshold,
            soften,
            gamma: g,
            greyscale_matte,
        } => threshold_pass(image, threshold, soften, g, greyscale_matte),
        Filter::Bloom {
            threshold,
            soften,
            gamma: g,
            radius,
            composite,
            mode,
        } => {
            let mut bright = image.clone();
            threshold_pass(&mut bright, threshold, soften, g, false);
            effects::blur(&mut bright, radius, BlurMode::Gaussian, scale);
            if composite {
                effects::blend(image, &bright, mode, 1.0);
            } else {
                *image = bright;
            }
        }
        Filter::ChannelSwap {
            red,
            green,
            blue,
            alpha,
        } => stylize::channel_swap(image, [red, green, blue, alpha]),
        Filter::ChannelSelector {
            red,
            green,
            blue,
            alpha,
        } => stylize::channel_selector(image, [red, green, blue, alpha]),
        Filter::ColourBanding { bands } => stylize::colour_banding(image, bands, scale),
        Filter::ChromaKeying {
            colour,
            black_point,
            white_point,
            blur_passes,
            adjacent_pixels,
            threshold_matte,
            threshold,
        } => stylize::chroma_key(
            image,
            colour,
            black_point,
            white_point,
            blur_passes,
            adjacent_pixels,
            threshold_matte,
            threshold,
            scale,
        ),
        Filter::IncreaseOpacity { factor } => {
            let k = factor.clamp(1.0, 100.0);
            map(image, |c| [c[0], c[1], c[2], c[3] * k]);
        }
        Filter::RemoveTransparency { threshold } => {
            let t = threshold.clamp(0.0, 255.0) / 255.0;
            map(image, |c| {
                [c[0], c[1], c[2], if c[3] > t { 1.0 } else { 0.0 }]
            });
        }
        Filter::MatteResize { radius } => stylize::matte_resize(image, radius, scale),
        Filter::Dither {
            magnitude,
            correlate,
        } => stylize::dither(image, magnitude, correlate),
        Filter::Outline {
            width,
            colour,
            outline_only,
        } => stylize::outline(image, width, colour, outline_only, scale),
        Filter::Posterize { levels } => stylize::posterize(image, levels),
        Filter::GradientMap {
            shadows,
            highlights,
            amount,
        } => stylize::gradient_map(image, shadows, highlights, amount),
        Filter::Vignette {
            amount,
            size,
            softness,
            colour,
        } => stylize::vignette(image, amount, size, softness, colour),
        Filter::ChromaticAberration { amount, angle } => {
            stylize::chromatic_aberration(image, amount, angle, scale)
        }
        Filter::Halftone {
            size,
            angle,
            colour,
            source_colour,
        } => stylize::halftone(image, size, angle, colour, source_colour, scale),
        Filter::FindEdges { strength, colour } => stylize::find_edges(image, strength, colour),
        // Refract and a custom Height Map read the matte; the renderer
        // passes it through `apply_reading`.
        Filter::Distort(d) => crate::distort::apply(image, d, None, scale),
        Filter::HeightMap(h) => crate::height::apply(image, h, None, scale),
    }
}

fn threshold_pass(image: &mut Pixmap, threshold: f32, soften: bool, g: f32, grey: bool) {
    let t = threshold.clamp(0.0, 0.999);
    map(image, |c| {
        let rgb = [c[0], c[1], c[2]];
        let y = luma(rgb);
        if y < t {
            return [0.0; 4];
        }
        // Softened, what passes spreads over the whole range again.
        let kept = if soften { (y - t) / (1.0 - t) } else { y };
        let kept = gamma(kept, g);
        if grey {
            return [kept, kept, kept, c[3]];
        }
        let k = if y > 0.0 { kept / y } else { 0.0 };
        [rgb[0] * k, rgb[1] * k, rgb[2] * k, c[3]]
    });
}

/// Median of each channel over a (2r+1)² square, with a running histogram
/// along each row (Huang's method): about 2r+1 updates per pixel instead
/// of (2r+1)². Premultiplied values stay valid, since every colour value
/// is at most its pixel's alpha, so each colour median is at most the
/// alpha median.
fn median(image: &mut Pixmap, r: usize) {
    if r == 0 {
        return;
    }
    let (w, h) = (image.width() as usize, image.height() as usize);
    let src = image.data().to_vec();
    let out = image.data_mut();
    let half = ((2 * r + 1) * (2 * r + 1)) / 2;
    for ch in 0..4 {
        for y in 0..h {
            let (y0, y1) = (y.saturating_sub(r), (y + r).min(h - 1));
            let mut hist = [0u32; 256];
            let mut count = 0u32;
            let column = |x: usize, hist: &mut [u32; 256], add: bool| {
                for yy in y0..=y1 {
                    let v = src[(yy * w + x) * 4 + ch] as usize;
                    if add {
                        hist[v] += 1;
                    } else {
                        hist[v] -= 1;
                    }
                }
            };
            for x in 0..=r.min(w - 1) {
                column(x, &mut hist, true);
                count += (y1 - y0 + 1) as u32;
            }
            for x in 0..w {
                if x > 0 {
                    if x + r < w {
                        column(x + r, &mut hist, true);
                        count += (y1 - y0 + 1) as u32;
                    }
                    if x > r {
                        column(x - r - 1, &mut hist, false);
                        count -= (y1 - y0 + 1) as u32;
                    }
                }
                // Near edges the window is smaller; use its own middle.
                let target = if count as usize > half * 2 {
                    half as u32
                } else {
                    count / 2
                };
                let mut seen = 0;
                let mut m = 0;
                for (v, n) in hist.iter().enumerate() {
                    seen += n;
                    if seen > target {
                        m = v;
                        break;
                    }
                }
                out[(y * w + x) * 4 + ch] = m as u8;
            }
        }
    }
}

fn pixelate(image: &mut Pixmap, cell: u32) {
    if cell <= 1 {
        return;
    }
    let (w, h) = (image.width(), image.height());
    let data = image.data_mut();
    for cy in (0..h).step_by(cell as usize) {
        for cx in (0..w).step_by(cell as usize) {
            let (x1, y1) = ((cx + cell).min(w), (cy + cell).min(h));
            let mut sum = [0u32; 4];
            for y in cy..y1 {
                for x in cx..x1 {
                    let i = ((y * w + x) * 4) as usize;
                    for ch in 0..4 {
                        sum[ch] += data[i + ch] as u32;
                    }
                }
            }
            let n = (x1 - cx) * (y1 - cy);
            let avg = sum.map(|s| ((s + n / 2) / n) as u8);
            for y in cy..y1 {
                for x in cx..x1 {
                    let i = ((y * w + x) * 4) as usize;
                    data[i..i + 4].copy_from_slice(&avg);
                }
            }
        }
    }
}

/// The filtered image only where the matte covers (or doesn't, inverted):
/// `original` becomes the mix.
pub fn mix(original: &mut Pixmap, filtered: &Pixmap, matte: &Pixmap, inverted: bool) {
    let m = matte.data();
    let f = filtered.data();
    for (i, px) in original
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let mut k = m[i * 4 + 3] as f32 / 255.0;
        if inverted {
            k = 1.0 - k;
        }
        for ch in 0..4 {
            let (a, b) = (px[ch] as f32, f[i * 4 + ch] as f32);
            px[ch] = (a + (b - a) * k).round() as u8;
        }
    }
}

/// A filter that reads its matte port as an input (Refract's height, a
/// custom height map) rather than as a limit.
pub fn apply_reading(image: &mut Pixmap, filter: Filter, matte: (&Pixmap, bool), scale: f32) {
    match filter {
        Filter::Distort(d) => crate::distort::apply(image, d, Some(matte), scale),
        Filter::HeightMap(h) => crate::height::apply(image, h, Some(matte), scale),
        other => apply(image, other, scale),
    }
}

/// Whether the filter's result lands multiplied (Glow and Shadow's
/// Multiplicative) instead of over what's behind.
pub fn landing(filter: Filter) -> Option<BlendMode> {
    filter.multiplies().then_some(BlendMode::Multiply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(rgba: [u8; 4]) -> Pixmap {
        let mut p = Pixmap::new(8, 8).unwrap();
        for px in p.data_mut().as_chunks_mut::<4>().0 {
            *px = rgba;
        }
        p
    }

    fn first(p: &Pixmap) -> [u8; 4] {
        p.data()[..4].try_into().unwrap()
    }

    #[test]
    fn starting_settings_leave_colour_filters_unchanged() {
        for f in Filter::ALL {
            if !matches!(
                f,
                Filter::ColourScale { .. }
                    | Filter::ChannelSwap { .. }
                    | Filter::ChannelSelector { .. }
                    | Filter::HueSaturation { .. }
                    | Filter::Contrast { .. }
                    | Filter::Gamma { .. }
                    | Filter::Levels { .. }
            ) {
                continue;
            }
            let mut p = solid([60, 120, 30, 200]);
            apply(&mut p, f, 1.0);
            let got = first(&p);
            for ch in 0..4 {
                assert!(
                    (got[ch] as i32 - [60i32, 120, 30, 200][ch]).abs() <= 1,
                    "{} changed {got:?}",
                    f.title()
                );
            }
        }
    }

    #[test]
    fn greyscale_makes_channels_equal() {
        let mut p = solid([200, 40, 10, 255]);
        apply(
            &mut p,
            Filter::Greyscale {
                percent: 100.0,
                matte_output: false,
            },
            1.0,
        );
        let [r, g, b, _] = first(&p);
        assert!(r == g && g == b);
    }

    #[test]
    fn negate_inverts_inside_the_shape_only() {
        let mut p = solid([255, 0, 0, 255]);
        p.data_mut()[4..8].copy_from_slice(&[0, 0, 0, 0]);
        apply(
            &mut p,
            Filter::Negate {
                colour: true,
                alpha: false,
                clamp_to_alpha: true,
            },
            1.0,
        );
        assert_eq!(first(&p), [0, 255, 255, 255]);
        assert_eq!(p.data()[4..8], [0, 0, 0, 0]);
    }

    #[test]
    fn hue_turns_red_to_green_at_120_degrees() {
        let mut p = solid([255, 0, 0, 255]);
        apply(
            &mut p,
            Filter::HueSaturation {
                hue: 120.0,
                saturation: 0.0,
                lightness: 0.0,
                colourize: false,
            },
            1.0,
        );
        assert_eq!(first(&p), [0, 255, 0, 255]);
    }

    #[test]
    fn median_removes_a_lone_speck() {
        let mut p = solid([0, 0, 0, 255]);
        let i = (4 * 8 + 4) * 4;
        p.data_mut()[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
        apply(&mut p, Filter::Median { radius: 1.0 }, 1.0);
        assert_eq!(p.data()[i..i + 4], [0, 0, 0, 255]);
    }

    #[test]
    fn pixelate_averages_each_tile() {
        let mut p = solid([0, 0, 0, 255]);
        p.data_mut()[..4].copy_from_slice(&[255, 255, 255, 255]);
        apply(&mut p, Filter::Pixelate { factor: 0.25 }, 1.0);
        // 2 x 2 tiles: one white pixel in four.
        assert_eq!(first(&p), [64, 64, 64, 255]);
        assert_eq!(p.data()[4..8], [64, 64, 64, 255]);
    }

    #[test]
    fn threshold_drops_dark_pixels() {
        let mut p = solid([20, 20, 20, 255]);
        apply(
            &mut p,
            Filter::LuminanceThreshold {
                threshold: 0.5,
                soften: true,
                gamma: 1.0,
                greyscale_matte: false,
            },
            1.0,
        );
        assert_eq!(first(&p), [0, 0, 0, 0]);
    }

    #[test]
    fn a_matte_limits_the_change() {
        let mut original = solid([100, 100, 100, 255]);
        let filtered = solid([200, 200, 200, 255]);
        let mut matte = Pixmap::new(8, 8).unwrap();
        matte.data_mut()[..4].copy_from_slice(&[255, 255, 255, 255]);
        mix(&mut original, &filtered, &matte, false);
        assert_eq!(first(&original), [200, 200, 200, 255]);
        assert_eq!(original.data()[4..8], [100, 100, 100, 255]);
    }

    #[test]
    fn colour_values_never_pass_alpha() {
        for f in Filter::ALL {
            let mut p = solid([45, 15, 100, 128]);
            p.data_mut()[..4].copy_from_slice(&[0, 0, 0, 0]);
            apply(&mut p, f, 1.0);
            for px in p.data().as_chunks::<4>().0 {
                assert!(
                    px[..3].iter().all(|v| *v <= px[3]),
                    "{} gave {px:?}",
                    f.title()
                );
            }
        }
    }
}
