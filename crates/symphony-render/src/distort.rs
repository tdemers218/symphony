//! The pixel work for the Distort filter (symphony_core::distort). Each
//! type works out, for every pixel, where in the source to read from, and
//! reads there with bilinear blending. Images are premultiplied RGBA; the
//! stage centre sits in the middle of the image, `scale` pixels per stage
//! pixel.

use crate::noise;
use symphony_core::distort::Distort;
use tiny_skia::Pixmap;

/// The premultiplied colour at `(x, y)` (pixel centres sit at +0.5).
/// Outside repeats the edge, so full-frame pictures don't pull clear
/// pixels in (artwork on a clear layer has clear edges anyway).
pub(crate) fn sample(src: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let at = |xi: f32, yi: f32| -> [f32; 4] {
        let xi = xi.clamp(0.0, w.saturating_sub(1) as f32) as usize;
        let yi = yi.clamp(0.0, h.saturating_sub(1) as f32) as usize;
        let i = (yi * w + xi) * 4;
        std::array::from_fn(|k| f32::from(src[i + k]))
    };
    let (a, b, c, d) = (
        at(x0, y0),
        at(x0 + 1.0, y0),
        at(x0, y0 + 1.0),
        at(x0 + 1.0, y0 + 1.0),
    );
    std::array::from_fn(|k| {
        let top = a[k] + (b[k] - a[k]) * tx;
        let bottom = c[k] + (d[k] - c[k]) * tx;
        top + (bottom - top) * ty
    })
}

pub(crate) fn put(px: &mut [u8], v: [f32; 4]) {
    let a = v[3].clamp(0.0, 255.0);
    for k in 0..3 {
        px[k] = v[k].clamp(0.0, a).round() as u8;
    }
    px[3] = a.round() as u8;
}

/// Read every pixel from where `from` says, in image pixels.
fn remap(image: &mut Pixmap, from: impl Fn(f32, f32) -> (f32, f32)) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let src = image.data().to_vec();
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        let (sx, sy) = from(x, y);
        put(px, sample(&src, w, h, sx, sy));
    }
}

/// A stage position in image pixels.
fn to_pixels(image: &Pixmap, p: [f32; 2], scale: f32) -> (f32, f32) {
    (
        image.width() as f32 / 2.0 + p[0] * scale,
        image.height() as f32 / 2.0 + p[1] * scale,
    )
}

/// Refract's height map: the matte's coverage, softened over `radius`
/// stage pixels so the surface curves.
fn heights(matte: &Pixmap, radius: f32, scale: f32) -> Vec<f32> {
    let (w, h) = (matte.width() as usize, matte.height() as usize);
    let mut v: Vec<f32> = matte
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f32::from(p[3]) / 255.0)
        .collect();
    blur_floats(&mut v, w, h, radius * scale);
    v
}

/// A soft blur of `pixels` reach over a `w` x `h` grid of floats. Done in
/// floats: 8-bit steps would show as grain once a slope bends or lights
/// the picture.
pub(crate) fn blur_floats(v: &mut [f32], w: usize, h: usize, pixels: f32) {
    // Three box passes each way approximate a Gaussian.
    let sigma = (pixels / 2.0).max(0.0);
    let r = (((1.0 + sigma * sigma * 4.0).sqrt() - 1.0) / 2.0).round() as usize;
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let mut line = Vec::new();
    for _ in 0..3 {
        for (len, count, step, stride) in [(w, h, 1, w), (h, w, w, 1)] {
            for n in 0..count {
                let start = n * stride;
                line.clear();
                line.extend((0..len).map(|i| v[start + i * step]));
                let mut sum: f32 = line[..r.min(len)].iter().sum();
                for i in 0..len {
                    if i + r < len {
                        sum += line[i + r];
                    }
                    if i > r {
                        sum -= line[i - r - 1];
                    }
                    v[start + i * step] = sum / (2 * r + 1) as f32;
                }
            }
        }
    }
}

pub fn apply(image: &mut Pixmap, distort: Distort, matte: Option<(&Pixmap, bool)>, scale: f32) {
    let tau = std::f32::consts::TAU;
    match distort {
        Distort::Wave {
            amplitude,
            wavelength,
            angle,
            phase,
            ..
        } => {
            let (s, c) = angle.to_radians().sin_cos();
            let length = (wavelength * scale).max(1.0);
            let amp = amplitude * scale;
            let phase = phase.to_radians();
            // Along the travel direction the wave rises and falls; pixels
            // move across it.
            remap(image, |x, y| {
                let off = amp * ((x * c + y * s) / length * tau + phase).sin();
                (x - s * off, y + c * off)
            });
        }
        Distort::Ripple {
            amplitude,
            wavelength,
            centre,
            phase,
            ..
        } => {
            let (cx, cy) = to_pixels(image, centre, scale);
            let length = (wavelength * scale).max(1.0);
            let amp = amplitude * scale;
            let phase = phase.to_radians();
            remap(image, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let r = dx.hypot(dy);
                if r < 1e-3 {
                    return (x, y);
                }
                // Rings travel outward as the phase grows.
                let off = amp * (r / length * tau - phase).sin();
                (x + dx / r * off, y + dy / r * off)
            });
        }
        Distort::Twirl {
            angle,
            radius,
            centre,
        } => {
            let (cx, cy) = to_pixels(image, centre, scale);
            let r_max = (radius * scale).max(1.0);
            let turn = angle.to_radians();
            remap(image, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let r = dx.hypot(dy);
                if r >= r_max {
                    return (x, y);
                }
                let k = 1.0 - r / r_max;
                let (s, c) = (-turn * k * k).sin_cos();
                (cx + dx * c - dy * s, cy + dx * s + dy * c)
            });
        }
        Distort::Bulge {
            amount,
            radius,
            centre,
        } => {
            let (cx, cy) = to_pixels(image, centre, scale);
            let r_max = (radius * scale).max(1.0);
            // Positive reads nearer the centre (it swells), negative
            // further out (it pinches).
            let power = 1.0 + amount.clamp(-0.95, 0.95);
            remap(image, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let r = dx.hypot(dy);
                if r >= r_max || r < 1e-3 {
                    return (x, y);
                }
                let from = r_max * (r / r_max).powf(power);
                (cx + dx / r * from, cy + dy / r * from)
            });
        }
        Distort::Turbulence {
            amount,
            pinning,
            noise,
        } => {
            let (w, h) = (image.width() as f32, image.height() as f32);
            let (ax, ay) = (amount[0] * scale, amount[1] * scale);
            let reach = ax.abs().max(ay.abs()).max(1.0);
            let unit = 100.0 * scale;
            remap(image, |x, y| {
                let nx = (x / unit + noise.offset[0] / 100.0) * noise.frequency[0];
                let ny = (y / unit + noise.offset[1] / 100.0) * noise.frequency[1];
                let mut dx = (noise::sample(&noise, noise.seed, nx, ny) * 2.0 - 1.0) * ax;
                let mut dy =
                    (noise::sample(&noise, noise.seed ^ 0x9e37_79b9, nx, ny) * 2.0 - 1.0) * ay;
                if pinning {
                    // Nothing moves at the frame's edges.
                    let edge = x.min(y).min(w - x).min(h - y);
                    let k = (edge / reach).clamp(0.0, 1.0);
                    dx *= k;
                    dy *= k;
                }
                (x + dx, y + dy)
            });
        }
        Distort::TurbulentNoise { noise } => {
            let w = image.width() as usize;
            let unit = 100.0 * scale;
            for (i, px) in image
                .data_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                if px[3] == 0 {
                    continue;
                }
                let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                let nx = (x / unit + noise.offset[0] / 100.0) * noise.frequency[0];
                let ny = (y / unit + noise.offset[1] / 100.0) * noise.frequency[1];
                let v = noise::sample(&noise, noise.seed, nx, ny);
                // Grey noise, inside the input's shape.
                let g = (v * f32::from(px[3])).round() as u8;
                px[0] = g;
                px[1] = g;
                px[2] = g;
            }
        }
        Distort::Refract { intensity, height } => {
            let Some((matte, inverted)) = matte else {
                return;
            };
            let (w, h) = (image.width() as usize, image.height() as usize);
            if matte.width() as usize != w || matte.height() as usize != h {
                return;
            }
            let reach = height.max(0.0) * scale;
            // Softened over the whole height, so the shape domes like a lens
            // instead of bending only at its rim.
            let mut hmap = heights(matte, height.max(0.0), scale);
            if inverted {
                for v in &mut hmap {
                    *v = 1.0 - *v;
                }
            }
            let at = |x: usize, y: usize| hmap[y.min(h - 1) * w + x.min(w - 1)];
            let src = image.data().to_vec();
            for (i, px) in image
                .data_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                let (x, y) = (i % w, i / w);
                let gx = (at(x + 1, y) - at(x.saturating_sub(1), y)) * 0.5;
                let gy = (at(x, y + 1) - at(x, y.saturating_sub(1))) * 0.5;
                // Steeper slopes bend further, like light through a lens.
                let k = intensity * reach * reach;
                let (sx, sy) = (x as f32 + 0.5 - gx * k, y as f32 + 0.5 - gy * k);
                put(px, sample(&src, w, h, sx, sy));
            }
        }
        Distort::Kaleidoscope {
            segments,
            angle,
            centre,
        } => {
            let (cx, cy) = to_pixels(image, centre, scale);
            let n = segments.round().clamp(1.0, 32.0);
            let wedge = std::f32::consts::PI / n;
            let start = angle.to_radians();
            remap(image, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let r = dx.hypot(dy);
                let a = (dy.atan2(dx) - start).rem_euclid(2.0 * wedge);
                // Every other wedge mirrored, so the seams match.
                let a = if a > wedge { 2.0 * wedge - a } else { a } + start;
                (cx + r * a.cos(), cy + r * a.sin())
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes() -> Pixmap {
        let mut p = Pixmap::new(40, 40).unwrap();
        for (i, px) in p.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = if (i % 40) / 4 % 2 == 0 { 255 } else { 0 };
            *px = [v, v, v, 255];
        }
        p
    }

    #[test]
    fn every_type_keeps_colour_within_alpha() {
        for d in Distort::ALL {
            let mut p = stripes();
            let matte = stripes();
            apply(&mut p, d, Some((&matte, false)), 1.0);
            for px in p.data().as_chunks::<4>().0 {
                assert!(px[..3].iter().all(|v| *v <= px[3]), "{}", d.title());
            }
        }
    }

    #[test]
    fn twirl_leaves_outside_its_radius_alone() {
        let mut p = stripes();
        let before = p.clone();
        apply(
            &mut p,
            Distort::Twirl {
                angle: 180.0,
                radius: 5.0,
                centre: [0.0, 0.0],
            },
            None,
            1.0,
        );
        assert_eq!(p.data()[..4], before.data()[..4]);
        assert_ne!(p.data(), before.data());
    }

    #[test]
    fn kaleidoscope_mirrors_across_the_centre() {
        let mut p = stripes();
        apply(
            &mut p,
            Distort::Kaleidoscope {
                segments: 1.0,
                angle: 90.0,
                centre: [0.0, 0.0],
            },
            None,
            1.0,
        );
        // One mirrored pair, split vertically: left and right match.
        let at = |x: usize, y: usize| p.data()[(y * 40 + x) * 4];
        assert_eq!(at(10, 20), at(29, 20));
    }

    #[test]
    fn refract_needs_its_matte() {
        let mut p = stripes();
        let before = p.clone();
        apply(&mut p, Distort::ALL[6], None, 1.0);
        assert_eq!(p.data(), before.data());
    }
}
