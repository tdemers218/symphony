//! The pixel work for the Height Map filter (symphony_core::height):
//! heights from a custom map, the outline, or the depth model; then the
//! height, its normals, or the artwork lit across it.
//!
//! Estimate never holds up a render. A picture's estimate runs on the
//! model's own thread; until it lands, the render shows Inflate and
//! `assist_generation` moves on when it does, so the Camera view renders
//! again. Exports wait for every estimate (`wait_for_assist`).

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use symphony_core::height::{HeightMap, HeightOutput, HeightSource};
use tiny_skia::Pixmap;

/// Moves on whenever an estimate lands: part of the Camera view's render
/// key, so it shows the new heights.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn assist_generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// An estimate is being worked out: keep checking for it to land.
pub fn assist_pending() -> bool {
    PENDING
        .lock()
        .ok()
        .and_then(|p| p.as_ref().map(|p| !p.is_empty()))
        .unwrap_or(false)
}

/// Exports running: while any is, renders wait for estimates instead of
/// showing Inflate. A count, not a per-thread flag, because an export
/// renders its frames across every core.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Make renders wait for estimates while `f` runs (an export).
pub fn wait_for_assist<T>(f: impl FnOnce() -> T) -> T {
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            WAITING.fetch_sub(1, Ordering::Relaxed);
        }
    }
    WAITING.fetch_add(1, Ordering::Relaxed);
    let _done = Done;
    f()
}

#[cfg(feature = "assisted")]
type Estimate = symphony_assist::DepthMap;
#[cfg(not(feature = "assisted"))]
type Estimate = ();

/// Estimates by picture, newest last; and pictures being estimated.
static CACHE: Mutex<Vec<(u64, Arc<Estimate>)>> = Mutex::new(Vec::new());
static PENDING: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
const CACHE_SIZE: usize = 96;

fn fingerprint(image: &Pixmap) -> u64 {
    let mut h: u64 =
        0xcbf2_9ce4_8422_2325 ^ (u64::from(image.width()) << 32) ^ u64::from(image.height());
    for b in image.data() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn cached(key: u64) -> Option<Arc<Estimate>> {
    let cache = CACHE.lock().ok()?;
    cache
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, e)| e.clone())
}

#[cfg(feature = "assisted")]
fn store(key: u64, e: Estimate) {
    if let Ok(mut cache) = CACHE.lock() {
        cache.retain(|(k, _)| *k != key);
        cache.push((key, Arc::new(e)));
        if cache.len() > CACHE_SIZE {
            cache.remove(0);
        }
    }
}

/// The picture's straight colour over black, as the model reads it.
#[cfg(feature = "assisted")]
fn rgb_of(image: &Pixmap) -> Vec<u8> {
    image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

/// The estimate for this picture: from the cache, or now when exporting,
/// or None (asked for in the background) while it's being worked out or
/// when AI is off.
fn estimate(image: &Pixmap) -> Option<Arc<Estimate>> {
    #[cfg(not(feature = "assisted"))]
    {
        let _ = image;
        None
    }
    #[cfg(feature = "assisted")]
    {
        let model = symphony_assist::depth_model();
        if !symphony_assist::ready(model) {
            return None;
        }
        // Another model guesses differently: its own cache entries.
        let key = fingerprint(image)
            ^ model.file.bytes().fold(0u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
            });
        if let Some(e) = cached(key) {
            return Some(e);
        }
        let (w, h) = (image.width() as usize, image.height() as usize);
        if WAITING.load(Ordering::Relaxed) > 0 {
            let e = symphony_assist::estimate_depth(&rgb_of(image), w, h).ok()?;
            store(key, e);
            return cached(key);
        }
        let mut pending = PENDING.lock().ok()?;
        let pending = pending.get_or_insert_with(HashSet::new);
        // A few at a time: scrubbing shouldn't queue every frame.
        if pending.len() < 3 && pending.insert(key) {
            let rgb = rgb_of(image);
            std::thread::spawn(move || {
                if let Ok(e) = symphony_assist::estimate_depth(&rgb, w, h) {
                    store(key, e);
                    GENERATION.fetch_add(1, Ordering::Relaxed);
                }
                if let Ok(mut p) = PENDING.lock() {
                    if let Some(p) = p.as_mut() {
                        p.remove(&key);
                    }
                }
            });
        }
        None
    }
}

/// Distance to the nearest clear pixel, in pixels.
fn inside_distance(image: &Pixmap) -> Vec<f32> {
    let clear: Vec<bool> = image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3] < 128)
        .collect();
    crate::stylize::distance(&clear, image.width() as usize, image.height() as usize).0
}

/// Heights from the outline: a dome (Inflate) or a flat top with sloped
/// edges (Bevel), rising over `reach` pixels.
fn from_outline(image: &Pixmap, reach: f32, dome: bool) -> Vec<f32> {
    let reach = reach.max(0.5);
    inside_distance(image)
        .into_iter()
        .map(|d| {
            let t = (d / reach).min(1.0);
            if dome {
                // A quarter circle: steep at the edge, flat on top.
                (1.0 - (1.0 - t) * (1.0 - t)).sqrt()
            } else {
                t
            }
        })
        .collect()
}

pub fn apply(image: &mut Pixmap, hm: HeightMap, matte: Option<(&Pixmap, bool)>, scale: f32) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let alpha: Vec<f32> = image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f32::from(p[3]) / 255.0)
        .collect();
    let reach = hm.width * scale;
    let mut height = match hm.source {
        HeightSource::Inflate => from_outline(image, reach, true),
        HeightSource::Bevel => from_outline(image, reach, false),
        HeightSource::Custom => match matte {
            Some((m, inverted)) if m.width() == image.width() && m.height() == image.height() => m
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| {
                    // Brightness over black: brighter is higher.
                    let v = (0.2126 * f32::from(p[0])
                        + 0.7152 * f32::from(p[1])
                        + 0.0722 * f32::from(p[2]))
                        / 255.0;
                    if inverted {
                        1.0 - v
                    } else {
                        v
                    }
                })
                .collect(),
            _ => vec![0.0; w * h],
        },
        HeightSource::Estimate => match estimate(image) {
            #[cfg(feature = "assisted")]
            Some(e) => (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w, i / w);
                    e.at((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32)
                })
                .collect(),
            // Until the estimate lands (or with AI off): Inflate.
            _ => from_outline(image, reach, true),
        },
    };
    if hm.smooth > 0.0 {
        crate::distort::blur_floats(&mut height, w, h, hm.smooth * scale);
    }
    if hm.invert {
        for v in &mut height {
            *v = 1.0 - *v;
        }
    }
    let at = |x: usize, y: usize| height[y.min(h - 1) * w + x.min(w - 1)];
    // Steepness in render pixels: the same look at any export size.
    let k = hm.strength * 20.0 * scale;
    let normal = |x: usize, y: usize| {
        let gx = (at(x + 1, y) - at(x.saturating_sub(1), y)) * 0.5 * k;
        let gy = (at(x, y + 1) - at(x, y.saturating_sub(1))) * 0.5 * k;
        let len = (gx * gx + gy * gy + 1.0).sqrt();
        [-gx / len, -gy / len, 1.0 / len]
    };
    let (az, el) = (hm.light_angle.to_radians(), hm.light_elevation.to_radians());
    // Screen y points down, so a light from the top has negative y.
    let light = [el.cos() * az.cos(), -el.cos() * az.sin(), el.sin()];
    let colour = hm.light_colour.map(|c| f32::from(c) / 255.0);
    let ambient = hm.ambient.clamp(0.0, 1.0);
    let bands = hm.bands.round();
    for (i, px) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let a = alpha[i];
        if a <= 0.0 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let out: [f32; 3] = match hm.output {
            HeightOutput::Height => [height[i] * a; 3],
            HeightOutput::Normals => normal(x, y).map(|n| (n * 0.5 + 0.5) * a),
            HeightOutput::Shaded => {
                let n = normal(x, y);
                let mut lit = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
                if bands >= 2.0 {
                    // Flat cel bands.
                    lit = (lit * bands).floor().min(bands - 1.0) / (bands - 1.0);
                }
                let diffuse = lit * hm.intensity.max(0.0) * (1.0 - ambient) * colour[3];
                std::array::from_fn(|k| {
                    let src = f32::from(px[k]) / 255.0;
                    src * (ambient + diffuse * colour[k])
                })
            }
        };
        for k in 0..3 {
            px[k] = (out[k].clamp(0.0, a) * 255.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disc() -> Pixmap {
        let mut p = Pixmap::new(41, 41).unwrap();
        for (i, px) in p.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = ((i % 41) as f32 - 20.0, (i / 41) as f32 - 20.0);
            if x.hypot(y) < 16.0 {
                *px = [200, 200, 200, 255];
            }
        }
        p
    }

    fn grey(p: &Pixmap, x: usize, y: usize) -> u8 {
        p.data()[(y * 41 + x) * 4]
    }

    #[test]
    fn inflate_is_highest_in_the_middle() {
        let mut p = disc();
        let hm = HeightMap {
            output: HeightOutput::Height,
            width: 10.0,
            smooth: 0.0,
            ..HeightMap::default()
        };
        apply(&mut p, hm, None, 1.0);
        assert!(grey(&p, 20, 20) > grey(&p, 20, 36));
        assert_eq!(grey(&p, 0, 0), 0);
    }

    #[test]
    fn light_from_the_top_left_lights_that_side() {
        let mut p = disc();
        apply(&mut p, HeightMap::default(), None, 1.0);
        // Default light: 135°, the top left.
        assert!(grey(&p, 10, 10) > grey(&p, 30, 30));
    }

    #[test]
    fn a_custom_map_sets_the_height() {
        let mut p = disc();
        let mut map = Pixmap::new(41, 41).unwrap();
        map.fill(tiny_skia::Color::from_rgba8(128, 128, 128, 255));
        let hm = HeightMap {
            source: HeightSource::Custom,
            output: HeightOutput::Height,
            smooth: 0.0,
            ..HeightMap::default()
        };
        apply(&mut p, hm, Some((&map, false)), 1.0);
        assert_eq!(grey(&p, 20, 20), 128);
    }

    #[test]
    fn estimate_without_ai_falls_back_to_inflate() {
        let hm = HeightMap {
            source: HeightSource::Estimate,
            output: HeightOutput::Height,
            ..HeightMap::default()
        };
        let mut a = disc();
        apply(&mut a, hm, None, 1.0);
        let mut b = disc();
        apply(
            &mut b,
            HeightMap {
                source: HeightSource::Inflate,
                ..hm
            },
            None,
            1.0,
        );
        assert_eq!(a.data(), b.data());
    }
}
