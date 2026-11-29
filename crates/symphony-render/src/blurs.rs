//! The Blur node's newer modes: Bokeh (a lens shape), Variable (blur set
//! by a matte) and Motion (blending a trail of earlier poses). Images are
//! premultiplied RGBA.

use crate::effects;
use symphony_core::graph::{BlurMode, Bokeh, BokehShape};
use tiny_skia::Pixmap;

/// The largest lens drawn at full size, in pixels. Bigger lenses are drawn
/// on a smaller copy and scaled back up: the spots are soft anyway, and it
/// keeps a big bokeh to a few hundred samples a pixel.
const LENS_LIMIT: f32 = 7.0;

/// How much of a lens of radius `r` covers offset `(x, y)`, 0 to 1.
fn lens_cover(lens: &Bokeh, r: f32, x: f32, y: f32) -> f32 {
    let d = x.hypot(y);
    let edge = match lens.shape {
        BokehShape::Disk => r,
        BokehShape::Blades | BokehShape::Star => {
            let n = f32::from(lens.sides.clamp(3, 12));
            let sector = std::f32::consts::TAU / n;
            let a = (y.atan2(x) - lens.angle.to_radians()).rem_euclid(sector);
            let shaped = if lens.shape == BokehShape::Blades {
                // A regular polygon's edge, at this angle.
                r * (sector / 2.0).cos() / (a - sector / 2.0).cos()
            } else {
                // Points at the sector's edges, dips in its middle.
                let dip = 1.0 - (2.0 * a / sector - 1.0).abs();
                r * (1.0 - lens.indentation.clamp(0.0, 1.0) * dip)
            };
            shaped + (r - shaped) * lens.roundness.clamp(0.0, 1.0)
        }
    };
    let inside = (edge - d + 0.5).clamp(0.0, 1.0);
    // A brighter rim: weight rises toward the edge.
    let rim = 1.0 + lens.sharpness.clamp(0.0, 1.0) * 3.0 * (d / edge.max(1e-3)).powi(4);
    inside * rim
}

pub fn bokeh(image: &mut Pixmap, radius: f32, lens: Bokeh, scale: f32) {
    let r_px = radius * scale;
    if !r_px.is_finite() || r_px < 0.5 {
        return;
    }
    let (w, h) = (image.width() as usize, image.height() as usize);
    let factor = (r_px / LENS_LIMIT).ceil().max(1.0) as usize;
    let (sw, sh) = (w.div_ceil(factor), h.div_ceil(factor));
    // Downsample (box average) into straight-from-premultiplied floats.
    let mut small = vec![[0.0f32; 4]; sw * sh];
    let mut counts = vec![0.0f32; sw * sh];
    for (i, px) in image.data().as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % w / factor, i / w / factor);
        let cell = &mut small[y * sw + x];
        for k in 0..4 {
            cell[k] += f32::from(px[k]) / 255.0;
        }
        counts[y * sw + x] += 1.0;
    }
    for (cell, n) in small.iter_mut().zip(&counts) {
        for v in cell.iter_mut() {
            *v /= n.max(1.0);
        }
    }
    // Highlights first, so they open up into clear lens shapes.
    if lens.threshold {
        let t = lens.luminance.clamp(0.0, 1.0);
        let m = lens.multiplier.max(1.0);
        for c in &mut small {
            if c[3] <= 0.0 {
                continue;
            }
            let y = (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) / c[3];
            if y > t {
                for v in &mut c[..3] {
                    *v *= m;
                }
            }
        }
    }
    let r = r_px / factor as f32;
    let reach = r.ceil() as isize + 1;
    let mut taps = Vec::new();
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let c = lens_cover(&lens, r, dx as f32, dy as f32);
            if c > 0.0 {
                taps.push((dx, dy, c));
            }
        }
    }
    let total: f32 = taps.iter().map(|t| t.2).sum();
    let mut out = vec![[0.0f32; 4]; sw * sh];
    for y in 0..sh as isize {
        for x in 0..sw as isize {
            let mut sum = [0.0; 4];
            let mut weight = 0.0;
            for &(dx, dy, c) in &taps {
                let (mut sx, mut sy) = (x + dx, y + dy);
                if lens.repeat_edges {
                    sx = sx.clamp(0, sw as isize - 1);
                    sy = sy.clamp(0, sh as isize - 1);
                } else if sx < 0 || sy < 0 || sx >= sw as isize || sy >= sh as isize {
                    weight += c;
                    continue;
                }
                let s = small[sy as usize * sw + sx as usize];
                for k in 0..4 {
                    sum[k] += s[k] * c;
                }
                weight += c;
            }
            let norm = weight.max(total).max(1e-6);
            out[y as usize * sw + x as usize] = sum.map(|v| v / norm);
        }
    }
    // Back to full size, blending the four nearest cells.
    let at = |x: isize, y: isize| {
        out[y.clamp(0, sh as isize - 1) as usize * sw + x.clamp(0, sw as isize - 1) as usize]
    };
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let fx = ((i % w) as f32 + 0.5) / factor as f32 - 0.5;
        let fy = ((i / w) as f32 + 0.5) / factor as f32 - 0.5;
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let (a, b, c, d) = (
            at(x0, y0),
            at(x0 + 1, y0),
            at(x0, y0 + 1),
            at(x0 + 1, y0 + 1),
        );
        let v: [f32; 4] = std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * tx;
            let bottom = c[k] + (d[k] - c[k]) * tx;
            top + (bottom - top) * ty
        });
        let alpha = v[3].clamp(0.0, 1.0);
        for k in 0..3 {
            px[k] = (v[k].clamp(0.0, alpha) * 255.0).round() as u8;
        }
        px[3] = (alpha * 255.0).round() as u8;
    }
}

/// Blur by the matte: `black` where it's clear, `white` where it's solid,
/// blended between from a few blurred copies.
pub fn variable(
    image: &mut Pixmap,
    matte: &Pixmap,
    black: f32,
    white: f32,
    keep_inside: bool,
    scale: f32,
) {
    const LEVELS: usize = 5;
    let source = image.clone();
    let copies: Vec<Pixmap> = (0..LEVELS)
        .map(|i| {
            let r = black + (white - black) * i as f32 / (LEVELS - 1) as f32;
            let mut copy = source.clone();
            effects::blur(&mut copy, r, BlurMode::Gaussian, scale);
            copy
        })
        .collect();
    let m = matte.data();
    let src = source.data();
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let level = f32::from(m[i * 4 + 3]) / 255.0 * (LEVELS - 1) as f32;
        let lo = (level.floor() as usize).min(LEVELS - 1);
        let hi = (lo + 1).min(LEVELS - 1);
        let t = level - lo as f32;
        let (a, b) = (
            &copies[lo].data()[i * 4..i * 4 + 4],
            &copies[hi].data()[i * 4..i * 4 + 4],
        );
        let mut v: [f32; 4] =
            std::array::from_fn(|k| f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * t);
        if keep_inside {
            // No further out than the source image's own shape.
            let limit = f32::from(src[i * 4 + 3]);
            if v[3] > limit {
                let k = limit / v[3];
                v = v.map(|x| x * k);
            }
        }
        for k in 0..4 {
            px[k] = v[k].round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Blend a trail of the input at earlier times (newest first) into one
/// image. With `falloff` 0 every sample counts alike; at 1 older ones fade
/// by a cubic, as Harmony's Motion-Blur describes.
pub fn trail(samples: &[Pixmap], falloff: f32) -> Option<Pixmap> {
    let first = samples.first()?;
    let n = samples.len();
    let f = falloff.clamp(0.0, 1.0);
    let weights: Vec<f32> = (0..n)
        .map(|i| {
            let age = if n > 1 {
                i as f32 / (n - 1) as f32
            } else {
                0.0
            };
            1.0 + ((1.0 - age).powi(3) - 1.0) * f
        })
        .collect();
    let total: f32 = weights.iter().sum::<f32>().max(1e-6);
    let mut sum = vec![0.0f32; first.data().len()];
    for (pix, w) in samples.iter().zip(&weights) {
        for (acc, v) in sum.iter_mut().zip(pix.data()) {
            *acc += f32::from(*v) * w;
        }
    }
    let mut out = Pixmap::new(first.width(), first.height())?;
    for (o, v) in out.data_mut().iter_mut().zip(&sum) {
        *o = (v / total).round().clamp(0.0, 255.0) as u8;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(w: u32, at: (u32, u32)) -> Pixmap {
        let mut p = Pixmap::new(w, w).unwrap();
        let i = ((at.1 * w + at.0) * 4) as usize;
        p.data_mut()[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
        p
    }

    #[test]
    fn a_blade_lens_is_a_polygon() {
        let lens = Bokeh {
            shape: BokehShape::Blades,
            sides: 4,
            angle: 45.0,
            ..Bokeh::default()
        };
        // A square turned to sit flat: its corners reach further than its
        // sides.
        assert!(lens_cover(&lens, 10.0, 9.5, 9.5) == 0.0);
        assert!(lens_cover(&lens, 10.0, 6.5, 6.5) > 0.0);
        assert!(lens_cover(&lens, 10.0, 0.0, 0.0) > 0.0);
    }

    #[test]
    fn bokeh_spreads_a_highlight_into_a_disk() {
        let mut p = dot(31, (15, 15));
        bokeh(&mut p, 5.0, Bokeh::default(), 1.0);
        let at = |x: u32, y: u32| p.data()[((y * 31 + x) * 4 + 3) as usize];
        assert!(at(15, 15) > 0);
        assert!(at(19, 15) > 0);
        assert_eq!(at(25, 15), 0);
        // Round: the same reach across and diagonally.
        assert_eq!(at(19, 15) > 0, at(18, 18) > 0);
    }

    #[test]
    fn the_matte_sets_how_much_blurs() {
        let mut p = dot(21, (5, 10));
        let q = p.clone();
        let mut matte = Pixmap::new(21, 21).unwrap();
        // Solid on the right half only.
        for y in 0..21 {
            for x in 11..21 {
                let i = ((y * 21 + x) * 4) as usize;
                matte.data_mut()[i..i + 4].copy_from_slice(&[255; 4]);
            }
        }
        variable(&mut p, &matte, 0.0, 6.0, false, 1.0);
        // The dot sits where the matte is clear: no blur there.
        assert_eq!(
            p.data()[(10 * 21 + 5) * 4 + 3],
            q.data()[(10 * 21 + 5) * 4 + 3]
        );
    }

    #[test]
    fn a_trail_fades_older_samples() {
        let a = dot(4, (0, 0));
        let b = dot(4, (3, 0));
        let even = trail(&[a.clone(), b.clone()], 0.0).unwrap();
        assert_eq!(even.data()[3], even.data()[15]);
        let faded = trail(&[a, b], 1.0).unwrap();
        assert!(faded.data()[3] > faded.data()[15]);
    }
}
