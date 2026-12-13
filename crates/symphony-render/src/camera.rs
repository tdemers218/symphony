//! The Camera node's light and look (symphony_core::camera), applied to
//! the finished frame: exposure and white balance, glow and halation, lens
//! softness and colour fringes, what film or VHS does to a picture, grain
//! and vignette. Random parts are seeded by the frame, so every render of
//! a frame is the same and each frame differs from the next, as on film.

// The picture is kept as parallel planes, one a channel, and the passes
// step through pixels and channels by index across them.
#![expect(
    clippy::needless_range_loop,
    reason = "indexes run across parallel colour planes"
)]

use crate::distort::blur_floats;
use symphony_core::camera::{CameraSettings, Medium};
use tiny_skia::Pixmap;

/// A repeatable random number from 0 to 1 for these inputs.
fn noise(a: u32, b: u32, c: u32) -> f32 {
    let mut h =
        a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b) ^ c.wrapping_mul(0xc2b2_ae35);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// The picture as straight (not premultiplied) colour, one plane a
/// channel, so blurs and shifts work per channel.
struct Planes {
    w: usize,
    h: usize,
    rgb: [Vec<f32>; 3],
    alpha: Vec<f32>,
}

impl Planes {
    fn from(image: &Pixmap) -> Self {
        let (w, h) = (image.width() as usize, image.height() as usize);
        let n = w * h;
        let mut rgb = [vec![0.0; n], vec![0.0; n], vec![0.0; n]];
        let mut alpha = vec![0.0; n];
        for (i, px) in image.data().as_chunks::<4>().0.iter().enumerate() {
            let a = f32::from(px[3]) / 255.0;
            alpha[i] = a;
            if a > 0.0 {
                for k in 0..3 {
                    rgb[k][i] = f32::from(px[k]) / 255.0 / a;
                }
            }
        }
        Planes { w, h, rgb, alpha }
    }

    fn write(&self, image: &mut Pixmap) {
        for (i, px) in image
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let a = self.alpha[i].clamp(0.0, 1.0);
            for k in 0..3 {
                px[k] = (self.rgb[k][i].clamp(0.0, 1.0) * a * 255.0).round() as u8;
            }
            px[3] = (a * 255.0).round() as u8;
        }
    }

    /// `plane` read at (x, y), between pixels, clamped to the edges.
    fn sample(&self, plane: &[f32], x: f32, y: f32) -> f32 {
        let x = x.clamp(0.0, (self.w - 1) as f32);
        let y = y.clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| plane[y * self.w + x];
        let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
        let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
        top + (bottom - top) * ty
    }

    fn luma(&self, i: usize) -> f32 {
        0.2126 * self.rgb[0][i] + 0.7152 * self.rgb[1][i] + 0.0722 * self.rgb[2][i]
    }
}

/// Apply `camera`'s light and look to `image` (premultiplied RGBA) for
/// `frame`. `scale` is output pixels per stage pixel.
pub fn apply(image: &mut Pixmap, camera: &CameraSettings, frame: u32, scale: f32) {
    if !camera.post() || image.width() < 2 || image.height() < 2 {
        return;
    }
    let (light, look) = (&camera.light, &camera.look);
    let mut p = Planes::from(image);
    let (w, h) = (p.w, p.h);
    let film = look.medium == Medium::Film;
    let vhs = look.medium == Medium::Vhs;

    // The gate: the whole picture shifts a little, a new way each frame.
    if film && look.weave > 0.0 {
        let reach = look.weave.clamp(0.0, 1.0) * 3.0 * scale;
        let dx = (noise(frame, 1, 0) - 0.5) * reach;
        let dy = (noise(frame, 2, 0) - 0.5) * reach * 1.5;
        shift(&mut p, dx, dy);
    }

    // Exposure, white balance, saturation, flicker.
    let stops = light.exposure.at(frame);
    let mut gain = if stops.is_finite() {
        2f32.powf(stops.clamp(-8.0, 8.0))
    } else {
        1.0
    };
    if film && look.flicker > 0.0 {
        gain *= 1.0 + (noise(frame, 3, 0) - 0.5) * 0.25 * look.flicker.clamp(0.0, 1.0);
    }
    let (t, tint) = (
        light.temperature.clamp(-1.0, 1.0),
        light.tint.clamp(-1.0, 1.0),
    );
    let balance = [
        gain * (1.0 + 0.25 * t) * (1.0 + 0.1 * tint),
        gain * (1.0 + 0.04 * t) * (1.0 - 0.15 * tint),
        gain * (1.0 - 0.25 * t) * (1.0 + 0.1 * tint),
    ];
    let saturation = light.saturation.clamp(0.0, 3.0);
    if balance.iter().any(|&b| (b - 1.0).abs() > 1e-4) || (saturation - 1.0).abs() > 1e-4 {
        for i in 0..w * h {
            for k in 0..3 {
                p.rgb[k][i] *= balance[k];
            }
            let y = p.luma(i);
            for k in 0..3 {
                p.rgb[k][i] = y + (p.rgb[k][i] - y) * saturation;
            }
        }
    }

    // Light that spills: glow around what's bright, and film's red halo.
    if light.glow > 0.0 || light.halation > 0.0 {
        let threshold = light.glow_threshold.clamp(0.0, 0.99);
        let bright: Vec<f32> = (0..w * h)
            .map(|i| ((p.luma(i) - threshold) / (1.0 - threshold)).max(0.0) * p.alpha[i])
            .collect();
        if light.glow > 0.0 {
            let size = light.glow_size.max(0.0) * scale;
            let amount = light.glow.clamp(0.0, 1.0) * 1.5;
            for k in 0..3 {
                let mut spill: Vec<f32> = (0..w * h).map(|i| bright[i] * p.rgb[k][i]).collect();
                blur_floats(&mut spill, w, h, size);
                for i in 0..w * h {
                    p.rgb[k][i] += spill[i] * amount;
                }
            }
        }
        if light.halation > 0.0 {
            let mut halo = bright;
            blur_floats(&mut halo, w, h, 6.0 * scale);
            let amount = light.halation.clamp(0.0, 1.0) * 0.6;
            for (k, colour) in [1.0, 0.3, 0.08].into_iter().enumerate() {
                for i in 0..w * h {
                    p.rgb[k][i] += halo[i] * colour * amount;
                }
            }
        }
    }

    // A softer lens, or fewer lines of resolution.
    if look.softness > 0.0 {
        let reach = look.softness.clamp(0.0, 1.0) * 4.0 * scale;
        for plane in &mut p.rgb {
            blur_floats(plane, w, h, reach);
        }
    }

    if vhs {
        tape(&mut p, look, frame, scale);
    }

    // Colour fringes: red spreads out from the middle, blue in.
    if look.fringe > 0.0 {
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let edge = cx.hypot(cy);
        let k = look.fringe.max(0.0) * scale / edge;
        let (red, blue) = (p.rgb[0].clone(), p.rgb[2].clone());
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                let i = y * w + x;
                p.rgb[0][i] = p.sample(&red, cx + dx * (1.0 + k), cy + dy * (1.0 + k));
                p.rgb[2][i] = p.sample(&blue, cx + dx * (1.0 - k), cy + dy * (1.0 - k));
            }
        }
    }

    if film && look.dust > 0.0 {
        dust(&mut p, look.dust, frame, scale);
    }

    // Grain: new each frame. Film's is in the brightness; tape's has colour.
    if look.grain > 0.0 {
        let amount = look.grain.clamp(0.0, 1.0) * 0.16;
        for i in 0..w * h {
            let n = noise(frame, i as u32, 7) - 0.5;
            if vhs {
                for k in 0..3 {
                    let c = noise(frame, i as u32, 11 + k as u32) - 0.5;
                    p.rgb[k][i] += (n * 0.6 + c * 0.6) * amount;
                }
            } else {
                // Grain shows most in the middle tones.
                let y = p.luma(i).clamp(0.0, 1.0);
                let n = n * amount * (0.4 + 2.4 * y * (1.0 - y));
                for k in 0..3 {
                    p.rgb[k][i] += n;
                }
            }
        }
    }

    // Darker corners.
    if light.vignette > 0.0 {
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let corner = cx.hypot(cy);
        let amount = light.vignette.clamp(0.0, 1.0);
        for y in 0..h {
            for x in 0..w {
                let r = (x as f32 - cx).hypot(y as f32 - cy) / corner;
                let t = ((r - 0.35) / 0.75).clamp(0.0, 1.0);
                let fall = 1.0 - amount * t * t * (3.0 - 2.0 * t);
                let i = y * w + x;
                for k in 0..3 {
                    p.rgb[k][i] *= fall;
                }
            }
        }
    }

    p.write(image);
}

/// Move the whole picture by (`dx`, `dy`) pixels, edges held.
fn shift(p: &mut Planes, dx: f32, dy: f32) {
    let old = p.rgb.clone();
    let alpha = p.alpha.clone();
    for y in 0..p.h {
        for x in 0..p.w {
            let (sx, sy) = (x as f32 - dx, y as f32 - dy);
            let i = y * p.w + x;
            for k in 0..3 {
                p.rgb[k][i] = p.sample(&old[k], sx, sy);
            }
            p.alpha[i] = p.sample(&alpha, sx, sy);
        }
    }
}

/// What a video tape does: colour smears sideways (tape keeps far less
/// colour than brightness), rows jitter, a band of noise rolls through
/// with the head-switching tear at the bottom, and scanlines.
fn tape(p: &mut Planes, look: &symphony_core::camera::Look, frame: u32, scale: f32) {
    let (w, h) = (p.w, p.h);
    // To brightness and two colour differences (YUV).
    let mut yuv = [vec![0.0; w * h], vec![0.0; w * h], vec![0.0; w * h]];
    for i in 0..w * h {
        let y = p.luma(i);
        yuv[0][i] = y;
        yuv[1][i] = p.rgb[2][i] - y;
        yuv[2][i] = p.rgb[0][i] - y;
    }
    // The colour smears to the right and softens along each row.
    if look.bleed > 0.0 {
        let bleed = look.bleed.clamp(0.0, 1.0);
        let reach = (bleed * 28.0 * scale).round().max(1.0) as usize;
        let lag = bleed * 8.0 * scale;
        for plane in &mut yuv[1..] {
            let mut row = vec![0.0; w];
            for y in 0..h {
                let line = &mut plane[y * w..(y + 1) * w];
                // A trailing average: colour carries on past an edge.
                let mut sum = 0.0;
                for x in 0..w {
                    sum += line[x];
                    if x >= reach {
                        sum -= line[x - reach];
                    }
                    row[x] = sum / (x.min(reach - 1) + 1) as f32;
                }
                for x in 0..w {
                    let from = (x as f32 - lag).clamp(0.0, (w - 1) as f32);
                    let (a, t) = (from.floor() as usize, from.fract());
                    let b = (a + 1).min(w - 1);
                    line[x] = row[a] + (row[b] - row[a]) * t;
                }
            }
        }
    }
    // Rows jitter; a noisy band rolls down; the bottom rows tear.
    let tracking = look.tracking.clamp(0.0, 1.0);
    let band_at = (frame as f32 * 0.037 + noise(frame / 24, 5, 0)).fract() * h as f32;
    let band = h as f32 * 0.06;
    let tear = (h as f32 * 0.025).max(2.0);
    let mut rows = [vec![0.0; w], vec![0.0; w], vec![0.0; w]];
    for y in 0..h {
        let near_band = 1.0 - ((y as f32 - band_at).abs() / band).min(1.0);
        let in_tear = y as f32 > h as f32 - tear;
        let mut offset = (noise(frame, y as u32 / 2, 9) - 0.5) * tracking * 6.0 * scale;
        offset += near_band * tracking * 14.0 * scale * (noise(frame, y as u32, 10) - 0.3);
        if in_tear {
            offset += tracking.max(0.2) * 24.0 * scale;
        }
        if offset.abs() > 0.01 {
            for (k, row) in rows.iter_mut().enumerate() {
                for (x, out) in row.iter_mut().enumerate() {
                    *out = p.sample(&yuv[k], x as f32 - offset, y as f32);
                }
                yuv[k][y * w..(y + 1) * w].copy_from_slice(row);
            }
        }
        // White specks along the band.
        if near_band > 0.0 && tracking > 0.0 {
            for x in 0..w {
                if noise(frame, (y * w + x) as u32, 12) < near_band * tracking * 0.08 {
                    yuv[0][y * w + x] = 0.85 + 0.15 * noise(frame, x as u32, 13);
                }
            }
        }
    }
    // Scanlines: a darker row every so often, kept to whole pixels.
    let lines = look.scanlines.clamp(0.0, 1.0);
    let period = (3.0 * scale).round().max(2.0) as usize;
    for y in 0..h {
        let dark = if lines > 0.0 && y % period == 0 {
            1.0 - 0.4 * lines
        } else {
            1.0
        };
        for x in 0..w {
            let i = y * w + x;
            let luma = yuv[0][i] * dark;
            let (u, v) = (yuv[1][i] * dark, yuv[2][i] * dark);
            let r = luma + v;
            let b = luma + u;
            let g = (luma - 0.2126 * r - 0.0722 * b) / 0.7152;
            p.rgb[0][i] = r;
            p.rgb[1][i] = g;
            p.rgb[2][i] = b;
        }
    }
}

/// A few specks of dust and the odd hair on the film, different each
/// frame, dark as dirt on a print.
fn dust(p: &mut Planes, amount: f32, frame: u32, scale: f32) {
    let (w, h) = (p.w as f32, p.h as f32);
    let amount = amount.clamp(0.0, 1.0);
    let specks = (amount * 14.0 * noise(frame, 20, 0)).round() as u32;
    let mut darken = |x: f32, y: f32, r: f32, strength: f32| {
        let reach = r.ceil() as i32 + 1;
        for oy in -reach..=reach {
            for ox in -reach..=reach {
                let (px, py) = (x.round() as i32 + ox, y.round() as i32 + oy);
                if px < 0 || py < 0 || px >= p.w as i32 || py >= p.h as i32 {
                    continue;
                }
                let d = (px as f32 - x).hypot(py as f32 - y);
                let cover = (r - d + 0.5).clamp(0.0, 1.0) * strength;
                if cover > 0.0 {
                    let i = py as usize * p.w + px as usize;
                    for k in 0..3 {
                        p.rgb[k][i] *= 1.0 - cover;
                    }
                }
            }
        }
    };
    for s in 0..specks {
        let x = noise(frame, 21, s) * w;
        let y = noise(frame, 22, s) * h;
        let r = (0.6 + 2.2 * noise(frame, 23, s).powi(3)) * scale.max(0.5);
        darken(x, y, r, 0.55 + 0.4 * noise(frame, 24, s));
    }
    // Now and then a hair: a thin curl.
    if noise(frame, 25, 0) < amount * 0.35 {
        let (x0, y0) = (noise(frame, 26, 0) * w, noise(frame, 27, 0) * h);
        let length = (40.0 + 80.0 * noise(frame, 28, 0)) * scale;
        let turn = (noise(frame, 29, 0) - 0.5) * 6.0;
        let mut a = noise(frame, 30, 0) * std::f32::consts::TAU;
        let (mut x, mut y) = (x0, y0);
        let steps = (length / 0.7).max(1.0) as u32;
        for _ in 0..steps {
            darken(x, y, 0.45 * scale.max(0.6), 0.6);
            a += turn / steps as f32 * 2.0;
            x += a.cos() * 0.7;
            y += a.sin() * 0.7;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphony_core::anim::Value;
    use symphony_core::camera::Preset;

    fn grey(w: u32, h: u32, v: u8) -> Pixmap {
        let mut pix = Pixmap::new(w, h).unwrap();
        pix.fill(tiny_skia::Color::from_rgba8(v, v, v, 255));
        pix
    }

    fn mean(pix: &Pixmap) -> f32 {
        let d = pix.data();
        d.chunks(4).map(|c| f32::from(c[1])).sum::<f32>() / (d.len() / 4) as f32
    }

    #[test]
    fn default_settings_leave_the_picture_alone() {
        let mut pix = grey(32, 18, 128);
        let before = pix.clone();
        apply(&mut pix, &CameraSettings::default(), 1, 1.0);
        assert_eq!(pix, before);
    }

    #[test]
    fn one_stop_more_doubles_the_light() {
        let mut camera = CameraSettings::default();
        camera.light.exposure = Value::Constant(1.0);
        let mut pix = grey(16, 16, 60);
        apply(&mut pix, &camera, 1, 1.0);
        assert!((mean(&pix) - 120.0).abs() < 2.0, "{}", mean(&pix));
    }

    #[test]
    fn warmer_light_is_more_orange() {
        let mut camera = CameraSettings::default();
        camera.light.temperature = 1.0;
        let mut pix = grey(8, 8, 128);
        apply(&mut pix, &camera, 1, 1.0);
        let px = &pix.data()[..4];
        assert!(px[0] > px[1] && px[1] > px[2], "{px:?}");
    }

    #[test]
    fn a_vignette_darkens_the_corners_not_the_middle() {
        let mut camera = CameraSettings::default();
        camera.light.vignette = 1.0;
        let mut pix = grey(64, 36, 200);
        apply(&mut pix, &camera, 1, 1.0);
        let at = |x: usize, y: usize| pix.data()[(y * 64 + x) * 4];
        assert_eq!(at(32, 18), 200);
        assert!(at(0, 0) < 120, "{}", at(0, 0));
    }

    #[test]
    fn glow_spills_light_around_a_bright_spot() {
        let mut camera = CameraSettings::default();
        camera.light.glow = 1.0;
        camera.light.glow_size = 8.0;
        let mut pix = grey(64, 64, 0);
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        pix.fill_rect(
            tiny_skia::Rect::from_xywh(28.0, 28.0, 8.0, 8.0).unwrap(),
            &paint,
            tiny_skia::Transform::identity(),
            None,
        );
        apply(&mut pix, &camera, 1, 1.0);
        // Beside the spot, once black, now lit.
        assert!(pix.data()[(32 * 64 + 40) * 4] > 20);
    }

    #[test]
    fn film_and_tape_change_from_frame_to_frame_and_repeat_exactly() {
        for preset in [Preset::EightMm, Preset::Vhs] {
            let mut camera = CameraSettings::default();
            preset.apply(&mut camera);
            let render = |frame| {
                let mut pix = grey(96, 54, 140);
                apply(&mut pix, &camera, frame, 0.05);
                pix
            };
            assert_eq!(render(3), render(3), "{}", preset.title());
            assert_ne!(render(3), render(4), "{}", preset.title());
        }
    }

    #[test]
    fn tape_smears_colour_to_the_right() {
        let mut camera = CameraSettings::default();
        camera.look.medium = Medium::Vhs;
        camera.look.bleed = 1.0;
        let mut pix = grey(64, 4, 128);
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(255, 0, 0, 255);
        pix.fill_rect(
            tiny_skia::Rect::from_xywh(16.0, 0.0, 8.0, 4.0).unwrap(),
            &paint,
            tiny_skia::Transform::identity(),
            None,
        );
        apply(&mut pix, &camera, 1, 1.0);
        let red = |x: usize| {
            let px = &pix.data()[(64 + x) * 4..(64 + x) * 4 + 4];
            i32::from(px[0]) - i32::from(px[1])
        };
        // Past the right edge there's red; before the left edge, none.
        assert!(red(28) > 10, "{}", red(28));
        assert!(red(12) < 5, "{}", red(12));
    }
}
