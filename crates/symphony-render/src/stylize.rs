//! The pixel work for the channel and matte filters after Harmony 27.1
//! (Channel Swap, Chroma-Keying, Matte-Resize, …) and for Symphony's own
//! stylize filters (Outline, Halftone, Wave, …). Images are premultiplied
//! RGBA, as everywhere in the renderer. Sizes in pixels are stage pixels:
//! `scale` turns them into this render's pixels.

use crate::effects;
use crate::filters::{luma, map, map_indexed, rgb_to_hsl};
use symphony_core::filter::{Band, Channel};
use symphony_core::graph::BlurMode;
use tiny_skia::Pixmap;

fn unit(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-4)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A stable value in 0..1 for pixel `i`, channel `ch`.
fn noise(i: usize, ch: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9e37_79b9) ^ ch.wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

/// The premultiplied colour at `(x, y)` (pixel centres sit at +0.5),
/// blended from the four nearest pixels. Outside the image repeats its
/// edge, so a full-frame picture doesn't pull clear pixels in at the
/// frame's edges (artwork on a clear layer has clear edges anyway).
fn sample(src: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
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

fn put(px: &mut [u8], v: [f32; 4]) {
    let a = v[3].clamp(0.0, 255.0);
    for k in 0..3 {
        px[k] = v[k].clamp(0.0, a).round() as u8;
    }
    px[3] = a.round() as u8;
}

pub fn channel_swap(image: &mut Pixmap, from: [Channel; 4]) {
    map(image, |c| {
        let rgb = [c[0], c[1], c[2]];
        let (h, s, l) = rgb_to_hsl(rgb);
        from.map(|ch| match ch {
            Channel::Red => c[0],
            Channel::Green => c[1],
            Channel::Blue => c[2],
            Channel::Alpha => c[3],
            Channel::Luminance => luma(rgb),
            Channel::Hue => h / 360.0,
            Channel::Saturation => s,
            Channel::Lightness => l,
            Channel::FullOn => 1.0,
            Channel::FullOff => 0.0,
        })
    });
}

/// Without alpha, the image lands as if its alpha were red + green + blue
/// (Harmony's page), which premultiplied values give directly.
pub fn channel_selector(image: &mut Pixmap, keep: [bool; 4]) {
    for px in image.data_mut().as_chunks_mut::<4>().0 {
        for k in 0..3 {
            if !keep[k] {
                px[k] = 0;
            }
        }
        if !keep[3] {
            px[3] = (u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2])).min(255) as u8;
        }
    }
}

/// Bands land lowest threshold first, each over the last, inside the
/// artwork's shape. Parts darker than every band keep their colour.
pub fn colour_banding(image: &mut Pixmap, bands: [Band; 4], scale: f32) {
    let (w, h) = (image.width(), image.height());
    let src = image.clone();
    let mut order: Vec<Band> = bands.into_iter().filter(|b| b.threshold < 100.0).collect();
    order.sort_by(|a, b| a.threshold.total_cmp(&b.threshold));
    let level: Vec<(f32, f32)> = src
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let a = f32::from(p[3]) / 255.0;
            let rgb = if a > 0.0 {
                [0, 1, 2].map(|k| (f32::from(p[k]) / 255.0 / a).min(1.0))
            } else {
                [0.0; 3]
            };
            (luma(rgb) * 100.0, a)
        })
        .collect();
    for band in order {
        let Some(mut mask) = Pixmap::new(w, h) else {
            return;
        };
        for (m, &(y, a)) in mask
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&level)
        {
            let v = if y >= band.threshold {
                (a * 255.0).round() as u8
            } else {
                0
            };
            *m = [v; 4];
        }
        if band.blur > 0.0 {
            effects::blur(&mut mask, band.blur, BlurMode::Gaussian, scale);
        }
        let col = unit(band.colour);
        for ((px, m), &(_, a)) in image
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(mask.data().as_chunks::<4>().0)
            .zip(&level)
        {
            // A blurred edge stays inside the shape.
            let cover = (f32::from(m[3]) / 255.0).min(a) * col[3];
            if cover <= 0.0 {
                continue;
            }
            let keep = 1.0 - cover;
            let mut v = [0.0; 4];
            for k in 0..3 {
                v[k] = col[k] * cover * 255.0 + f32::from(px[k]) * keep;
            }
            v[3] = cover * 255.0 + f32::from(px[3]) * keep;
            put(px, v);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn chroma_key(
    image: &mut Pixmap,
    colour: [u8; 4],
    black_point: f32,
    white_point: f32,
    passes: f32,
    adjacent: f32,
    threshold_matte: bool,
    threshold: f32,
    scale: f32,
) {
    let (w, h) = (image.width(), image.height());
    let Some(mut matte) = Pixmap::new(w, h) else {
        return;
    };
    let key = unit(colour);
    let span = (1.0 - white_point - black_point).max(1e-3);
    for (m, p) in matte
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(image.data().as_chunks::<4>().0)
    {
        let a = f32::from(p[3]);
        let rgb = [0, 1, 2].map(|k| if a > 0.0 { f32::from(p[k]) / a } else { 0.0 });
        let d = ((rgb[0] - key[0]).powi(2) + (rgb[1] - key[1]).powi(2) + (rgb[2] - key[2]).powi(2))
            .sqrt()
            / 3f32.sqrt();
        let m0 = if threshold_matte {
            if d > threshold {
                1.0
            } else {
                0.0
            }
        } else {
            d
        };
        let keep = ((m0 - black_point) / span).clamp(0.0, 1.0);
        *m = [(keep * 255.0).round() as u8; 4];
    }
    for _ in 0..passes.round().clamp(0.0, 10.0) as usize {
        effects::blur(&mut matte, adjacent.max(0.0), BlurMode::Box, scale);
    }
    for (px, m) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(matte.data().as_chunks::<4>().0)
    {
        let keep = f32::from(m[3]) / 255.0;
        for v in px.iter_mut() {
            *v = (f32::from(*v) * keep).round() as u8;
        }
    }
}

const FAR: f32 = 1e20;

/// One row of Felzenszwalb and Huttenlocher's distance transform: the
/// smallest `(q - p)² + f[p]` for each `q`, and the `p` it came from.
fn transform_line(f: &[f32], d: &mut [f32], arg: &mut [usize], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    for q in 1..n {
        let qf = q as f32;
        loop {
            let p = v[k] as f32;
            let s = ((f[q] + qf * qf) - (f[v[k]] + p * p)) / (2.0 * (qf - p));
            if s <= z[k] && k > 0 {
                k -= 1;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let p = v[k];
        d[q] = (q as f32 - p as f32).powi(2) + f[p];
        arg[q] = p;
    }
}

/// How far each pixel is from the nearest `inside` pixel (in pixels), and
/// that pixel's index. Exact Euclidean distance, in linear time, so wide
/// outlines stay round and fast.
fn distance(inside: &[bool], w: usize, h: usize) -> (Vec<f32>, Vec<usize>) {
    let n = w.max(h);
    let (mut f, mut d) = (vec![0.0; n], vec![0.0; n]);
    let (mut arg, mut v) = (vec![0; n], vec![0; n]);
    let mut z = vec![0.0; n + 1];
    let mut col_d = vec![FAR; w * h];
    let mut col_y = vec![0; w * h];
    for x in 0..w {
        for y in 0..h {
            f[y] = if inside[y * w + x] { 0.0 } else { FAR };
        }
        transform_line(&f[..h], &mut d[..h], &mut arg[..h], &mut v, &mut z);
        for y in 0..h {
            col_d[y * w + x] = d[y];
            col_y[y * w + x] = arg[y];
        }
    }
    let mut dist = vec![0.0; w * h];
    let mut near = vec![0; w * h];
    for y in 0..h {
        f[..w].copy_from_slice(&col_d[y * w..(y + 1) * w]);
        transform_line(&f[..w], &mut d[..w], &mut arg[..w], &mut v, &mut z);
        for x in 0..w {
            dist[y * w + x] = d[x].sqrt();
            let nx = arg[x];
            near[y * w + x] = col_y[y * w + nx] * w + nx;
        }
    }
    (dist, near)
}

fn solid(image: &Pixmap, solid: bool) -> Vec<bool> {
    image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (p[3] >= 128) == solid)
        .collect()
}

/// Grows the shape with the colour of its nearest edge, or shrinks it.
pub fn matte_resize(image: &mut Pixmap, radius: f32, scale: f32) {
    let r = radius * scale;
    if r.abs() < 0.01 {
        return;
    }
    let (w, h) = (image.width() as usize, image.height() as usize);
    if r > 0.0 {
        let (dist, near) = distance(&solid(image, true), w, h);
        let src = image.data().to_vec();
        for (i, px) in image
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let cover = (r - dist[i] + 1.0).clamp(0.0, 1.0) * 255.0;
            if cover <= f32::from(px[3]) {
                continue;
            }
            let from = &src[near[i] * 4..near[i] * 4 + 4];
            let a = f32::from(from[3]).max(1.0);
            let v = [0, 1, 2].map(|k| f32::from(from[k]) / a * cover);
            put(px, [v[0], v[1], v[2], cover]);
        }
    } else {
        let (dist, _) = distance(&solid(image, false), w, h);
        for (i, px) in image
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let keep = (dist[i] + r).clamp(0.0, 1.0);
            if keep < 1.0 {
                for v in px.iter_mut() {
                    *v = (f32::from(*v) * keep).round() as u8;
                }
            }
        }
    }
}

pub fn outline(image: &mut Pixmap, width: f32, colour: [u8; 4], only: bool, scale: f32) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let (dist, _) = distance(&solid(image, true), w, h);
    let col = unit(colour);
    let line_w = width.max(0.0) * scale;
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let ring = (line_w - dist[i] + 1.0).clamp(0.0, 1.0) * col[3];
        let a = f32::from(px[3]) / 255.0;
        // The line goes behind the artwork, so only its outside shows.
        let under = ring * (1.0 - a);
        let mut v = [0.0; 4];
        for k in 0..3 {
            let art = if only { 0.0 } else { f32::from(px[k]) };
            v[k] = art + col[k] * under * 255.0;
        }
        v[3] = (if only { 0.0 } else { a } + under) * 255.0;
        put(px, v);
    }
}

pub fn posterize(image: &mut Pixmap, levels: f32) {
    let n = levels.round().clamp(2.0, 64.0) - 1.0;
    crate::filters::map_channels(image, |_, v| (v * n).round() / n, None);
}

pub fn gradient_map(image: &mut Pixmap, shadows: [u8; 4], highlights: [u8; 4], amount: f32) {
    let (lo, hi) = (unit(shadows), unit(highlights));
    let amount = amount.clamp(0.0, 1.0);
    map(image, |c| {
        let t = luma([c[0], c[1], c[2]]);
        let mapped: [f32; 4] = std::array::from_fn(|k| lo[k] + (hi[k] - lo[k]) * t);
        let k = amount * mapped[3];
        let mix = |i: usize| c[i] + (mapped[i] - c[i]) * k;
        [mix(0), mix(1), mix(2), c[3]]
    });
}

pub fn vignette(image: &mut Pixmap, amount: f32, size: f32, softness: f32, colour: [u8; 4]) {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let corner = cx.hypot(cy).max(1.0);
    let col = unit(colour);
    let k = amount.clamp(0.0, 1.0) * col[3];
    let width = image.width() as usize;
    map_indexed(image, |i, c| {
        let (x, y) = ((i % width) as f32 + 0.5, (i / width) as f32 + 0.5);
        let r = (x - cx).hypot(y - cy) / corner;
        let t = smoothstep(size, size + softness.max(0.0), r) * k;
        let mix = |j: usize| c[j] + (col[j] - c[j]) * t;
        [mix(0), mix(1), mix(2), c[3]]
    });
}

pub fn chromatic_aberration(image: &mut Pixmap, amount: f32, angle: f32, scale: f32) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let (s, c) = angle.to_radians().sin_cos();
    let (dx, dy) = (c * amount * scale, s * amount * scale);
    let src = image.data().to_vec();
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        let red = sample(&src, w, h, x + dx, y + dy);
        let blue = sample(&src, w, h, x - dx, y - dy);
        let green = sample(&src, w, h, x, y);
        let a = red[3].max(green[3]).max(blue[3]);
        put(px, [red[0], green[1], blue[2], a]);
    }
}

pub fn halftone(
    image: &mut Pixmap,
    size: f32,
    angle: f32,
    colour: [u8; 4],
    source_colour: bool,
    scale: f32,
) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let cell = (size * scale).max(2.0);
    let (s, c) = angle.to_radians().sin_cos();
    let ink = unit(colour);
    let src = image.data().to_vec();
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        // Into the turned grid and back to the cell's centre.
        let (u, v) = (c * x + s * y, -s * x + c * y);
        let (cu, cv) = (
            ((u / cell).floor() + 0.5) * cell,
            ((v / cell).floor() + 0.5) * cell,
        );
        let centre = sample(&src, w, h, c * cu - s * cv, s * cu + c * cv);
        let a = centre[3] / 255.0;
        if a <= 0.0 {
            *px = [0; 4];
            continue;
        }
        let rgb = [0, 1, 2].map(|k| (centre[k] / 255.0 / a).min(1.0));
        let dark = 1.0 - luma(rgb);
        let radius = cell * std::f32::consts::FRAC_1_SQRT_2 * dark.max(0.0).sqrt();
        let cover = (radius - (u - cu).hypot(v - cv) + 0.5).clamp(0.0, 1.0) * a;
        let (dot, k) = if source_colour {
            (rgb, cover)
        } else {
            ([ink[0], ink[1], ink[2]], cover * ink[3])
        };
        put(
            px,
            [
                dot[0] * k * 255.0,
                dot[1] * k * 255.0,
                dot[2] * k * 255.0,
                k * 255.0,
            ],
        );
    }
}

pub fn find_edges(image: &mut Pixmap, strength: f32, colour: [u8; 4]) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let src = image.data();
    // Brightness over black, and coverage: lines on paper and shapes on
    // a clear layer both have edges.
    let (lum, alpha): (Vec<f32>, Vec<f32>) = src
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let v = [0, 1, 2].map(|k| f32::from(p[k]) / 255.0);
            (luma(v), f32::from(p[3]) / 255.0)
        })
        .unzip();
    let col = unit(colour);
    let k = strength.clamp(0.0, 4.0);
    let at = |g: &[f32], x: isize, y: isize| -> f32 {
        let x = x.clamp(0, w as isize - 1) as usize;
        let y = y.clamp(0, h as isize - 1) as usize;
        g[y * w + x]
    };
    let sobel = |g: &[f32], x: isize, y: isize| -> f32 {
        let gx = at(g, x + 1, y - 1) + 2.0 * at(g, x + 1, y) + at(g, x + 1, y + 1)
            - at(g, x - 1, y - 1)
            - 2.0 * at(g, x - 1, y)
            - at(g, x - 1, y + 1);
        let gy = at(g, x - 1, y + 1) + 2.0 * at(g, x, y + 1) + at(g, x + 1, y + 1)
            - at(g, x - 1, y - 1)
            - 2.0 * at(g, x, y - 1)
            - at(g, x + 1, y - 1);
        // A hard edge from nothing to full gives 4; half of that is a full
        // line already, so thin and soft edges still show.
        gx.hypot(gy) / 2.0
    };
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as isize, y as isize);
            let edge = sobel(&lum, xi, yi).max(sobel(&alpha, xi, yi));
            let a = (edge * k).clamp(0.0, 1.0) * col[3];
            let i = (y * w + x) * 4;
            put(
                &mut out[i..i + 4],
                [
                    col[0] * a * 255.0,
                    col[1] * a * 255.0,
                    col[2] * a * 255.0,
                    a * 255.0,
                ],
            );
        }
    }
    image.data_mut().copy_from_slice(&out);
}

pub fn wave(
    image: &mut Pixmap,
    amplitude: f32,
    wavelength: f32,
    angle: f32,
    phase: f32,
    scale: f32,
) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let (s, c) = angle.to_radians().sin_cos();
    let length = (wavelength * scale).max(1.0);
    let amp = amplitude * scale;
    let phase = phase.to_radians();
    let src = image.data().to_vec();
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        // Along the travel direction the wave rises and falls; pixels move
        // across it.
        let along = x * c + y * s;
        let off = amp * (along / length * std::f32::consts::TAU + phase).sin();
        put(px, sample(&src, w, h, x - s * off, y + c * off));
    }
}

pub fn dither(image: &mut Pixmap, magnitude: f32, correlate: bool) {
    let m = magnitude.clamp(0.0, 4.0);
    map_indexed(image, |i, c| {
        let d = |ch: u32| (noise(i, if correlate { 0 } else { ch }) * m - 0.5) * 2.0 / 255.0;
        [c[0] + d(0), c[1] + d(1), c[2] + d(2), c[3]]
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(w: u32, h: u32, at: (u32, u32)) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        let i = ((at.1 * w + at.0) * 4) as usize;
        p.data_mut()[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        p
    }

    fn alpha(p: &Pixmap, x: u32, y: u32) -> u8 {
        p.data()[((y * p.width() + x) * 4 + 3) as usize]
    }

    #[test]
    fn distances_are_euclidean() {
        let mut inside = vec![false; 25];
        inside[12] = true;
        let (d, near) = distance(&inside, 5, 5);
        assert_eq!(d[12], 0.0);
        assert!((d[0] - 8f32.sqrt()).abs() < 1e-4);
        assert!(near.iter().all(|&n| n == 12));
    }

    #[test]
    fn matte_resize_grows_round_and_shrinks_back() {
        let mut p = dot(21, 21, (10, 10));
        matte_resize(&mut p, 3.0, 1.0);
        assert_eq!(alpha(&p, 13, 10), 255);
        assert_eq!(alpha(&p, 14, 10), 0);
        // Diagonal: 2.83 px away is in, 4.24 is out (a disc, not a box).
        assert_eq!(alpha(&p, 12, 12), 255);
        assert_eq!(alpha(&p, 13, 13), 0);
        // Grown pixels take the edge's colour.
        assert_eq!(p.data()[((10 * 21 + 13) * 4) as usize], 255);
        // Its rim is partly clear, so the solid part reaches 3.6 px out.
        matte_resize(&mut p, -2.0, 1.0);
        assert_eq!(alpha(&p, 10, 10), 255);
        assert_eq!(alpha(&p, 12, 10), 0);
    }

    #[test]
    fn outline_rings_the_shape_and_keeps_it_in_front() {
        let mut p = dot(11, 11, (5, 5));
        outline(&mut p, 2.0, [0, 0, 255, 255], false, 1.0);
        assert_eq!(
            p.data()[(5 * 11 + 5) * 4..(5 * 11 + 5) * 4 + 4],
            [255, 0, 0, 255]
        );
        assert_eq!(
            p.data()[(5 * 11 + 7) * 4..(5 * 11 + 7) * 4 + 4],
            [0, 0, 255, 255]
        );
        assert_eq!(alpha(&p, 9, 5), 0);
    }

    #[test]
    fn chroma_key_removes_the_key_colour_only() {
        let mut p = Pixmap::new(2, 1).unwrap();
        p.data_mut()
            .copy_from_slice(&[0, 177, 64, 255, 200, 40, 40, 255]);
        chroma_key(
            &mut p,
            [0, 177, 64, 255],
            0.05,
            0.7,
            0.0,
            1.0,
            false,
            0.1,
            1.0,
        );
        assert_eq!(alpha(&p, 0, 0), 0);
        assert_eq!(alpha(&p, 1, 0), 255);
    }

    #[test]
    fn channel_swap_moves_red_into_blue() {
        let mut p = dot(1, 1, (0, 0));
        channel_swap(
            &mut p,
            [Channel::Blue, Channel::Green, Channel::Red, Channel::Alpha],
        );
        assert_eq!(p.data(), [0, 0, 255, 255]);
    }

    #[test]
    fn posterize_leaves_two_levels() {
        let mut p = Pixmap::new(1, 1).unwrap();
        p.data_mut().copy_from_slice(&[100, 200, 20, 255]);
        posterize(&mut p, 2.0);
        assert_eq!(p.data(), [0, 255, 0, 255]);
    }

    #[test]
    fn chromatic_aberration_splits_a_white_dot() {
        let mut p = Pixmap::new(9, 1).unwrap();
        p.data_mut()[16..20].copy_from_slice(&[255, 255, 255, 255]);
        chromatic_aberration(&mut p, 2.0, 0.0, 1.0);
        // Red reads from the right, so it shows to the dot's left.
        assert_eq!(p.data()[8..12], [255, 0, 0, 255]);
        assert_eq!(p.data()[24..28], [0, 0, 255, 255]);
        assert_eq!(p.data()[16..20], [0, 255, 0, 255]);
    }
}
