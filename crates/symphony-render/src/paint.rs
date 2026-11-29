//! Pixel paint: what pixel brushes leave in a drawing. Painted pixels sit
//! in square tiles on a fixed grid, each tile a picture in `Scene::media`
//! (`Drawing::paint`), so they save with the project like imported
//! pictures, and undo swaps tile lists instead of copying pixels.
//!
//! A pixel stroke is a textured stroke (tip, grain, spacing, dynamics),
//! stamped once into the tiles under it in its colour. A tile changed by
//! a stroke gets a new key from its contents. Until its PNG is written
//! (on a worker thread), the pixels are held in memory, so the drawing
//! shows the paint at once and the UI never waits on the disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use symphony_core::doc::Scene;
use symphony_core::math::Affine;
use symphony_core::stroke::{PlacedImage, Stroke};
use tiny_skia::Pixmap;

/// A tile's side, in pixels.
pub const TILE: u32 = 256;
/// Pixels per drawing unit: twice the stage's own resolution, so paint
/// stays crisp zoomed in and in exports above HD.
pub const SCALE: f32 = 2.0;
/// A tile's side, in drawing units.
pub const TILE_UNITS: f32 = TILE as f32 / SCALE;

/// Where tile `t` sits in the drawing: left, top, width, height.
pub fn tile_rect(t: [i32; 2]) -> [f32; 4] {
    [
        t[0] as f32 * TILE_UNITS,
        t[1] as f32 * TILE_UNITS,
        TILE_UNITS,
        TILE_UNITS,
    ]
}

/// The grid cell a paint tile is in.
pub fn tile_of(img: &PlacedImage) -> [i32; 2] {
    [
        (img.rect[0] / TILE_UNITS).round() as i32,
        (img.rect[1] / TILE_UNITS).round() as i32,
    ]
}

/// A tile's key: FNV-1a of its pixels (the same hash imports use).
pub fn key_of(pix: &Pixmap) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in pix.data() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The file a tile is saved as, in the media folder.
pub fn file_name(key: u64) -> String {
    format!("{key:016x}.png")
}

pub fn is_blank(pix: &Pixmap) -> bool {
    pix.data().as_chunks::<4>().0.iter().all(|p| p[3] == 0)
}

/// Pixels not on disk yet (or never: mid-gesture tiles), by media key.
static HELD: Mutex<Option<HashMap<u64, Arc<Pixmap>>>> = Mutex::new(None);

/// Show these pixels for `key` until `release`.
pub fn hold(key: u64, pix: Arc<Pixmap>) {
    if let Ok(mut held) = HELD.lock() {
        held.get_or_insert_with(HashMap::new).insert(key, pix);
    }
}

pub fn release(key: u64) {
    if let Ok(mut held) = HELD.lock() {
        if let Some(held) = held.as_mut() {
            held.remove(&key);
        }
    }
}

pub(crate) fn held(key: u64) -> Option<Arc<Pixmap>> {
    HELD.lock().ok()?.as_ref()?.get(&key).cloned()
}

/// A tile's pixels to paint on: its current ones, or a clear tile.
pub fn tile_pixels(scene: &Scene, tile: Option<&PlacedImage>) -> Option<Pixmap> {
    match tile.and_then(|t| crate::decoded_image(scene, t.media)) {
        Some(pix) if pix.width() == TILE && pix.height() == TILE => Some((*pix).clone()),
        _ => Pixmap::new(TILE, TILE),
    }
}

/// Stamp `stroke` (a textured stroke) into the tiles under it, in its
/// colour. Returns the tiles it changed, with their new pixels.
pub fn bake(scene: &Scene, paint: &[PlacedImage], stroke: &Stroke) -> Vec<([i32; 2], Pixmap)> {
    let Some(tex) = stroke.texture else {
        return Vec::new();
    };
    let Some((lo, hi)) = symphony_vector::bounds(stroke) else {
        return Vec::new();
    };
    let pad = stroke.max_width.max(stroke.min_width) + 2.0;
    let clip = [
        ((lo[0] - pad) * SCALE).floor() as i32,
        ((lo[1] - pad) * SCALE).floor() as i32,
        ((hi[0] + pad) * SCALE).ceil() as i32,
        ((hi[1] + pad) * SCALE).ceil() as i32,
    ];
    let tip = tex.tip.and_then(|k| scene.textures.get(&k));
    let grain = tex.grain.and_then(|k| scene.textures.get(&k));
    let m = Affine::scale(SCALE, SCALE);
    let Some(cov) = symphony_vector::stamp::rasterize(stroke, &tex, tip, grain, m, clip) else {
        return Vec::new();
    };
    let [r, g, b, alpha] = scene.swatch_rgba(stroke.swatch);
    let tiles = covered_tiles([
        cov.x,
        cov.y,
        cov.x + cov.width as i32,
        cov.y + cov.height as i32,
    ]);
    let mut out = Vec::new();
    for t in tiles {
        let existing = paint.iter().find(|p| tile_of(p) == t);
        let Some(mut pix) = tile_pixels(scene, existing) else {
            continue;
        };
        let (ox, oy) = (t[0] * TILE as i32, t[1] * TILE as i32);
        let mut changed = false;
        let data = pix.data_mut();
        for row in 0..TILE as i32 {
            let cy = oy + row - cov.y;
            if cy < 0 || cy >= cov.height as i32 {
                continue;
            }
            for col in 0..TILE as i32 {
                let cx = ox + col - cov.x;
                if cx < 0 || cx >= cov.width as i32 {
                    continue;
                }
                let coverage = u32::from(cov.data[(cy * cov.width as i32 + cx) as usize]);
                let a = (coverage * u32::from(alpha) + 127) / 255;
                if a == 0 {
                    continue;
                }
                changed = true;
                let i = ((row * TILE as i32 + col) * 4) as usize;
                // Premultiplied source-over, as textured strokes land.
                let inv = 255 - a;
                for (k, src) in [r, g, b].into_iter().enumerate() {
                    data[i + k] = ((u32::from(src) * a + u32::from(data[i + k]) * inv) / 255) as u8;
                }
                data[i + 3] = (a + u32::from(data[i + 3]) * inv / 255) as u8;
            }
        }
        if changed {
            out.push((t, pix));
        }
    }
    out
}

/// The tiles a pixel rectangle [x0, y0, x1, y1) touches.
pub fn covered_tiles(px: [i32; 4]) -> Vec<[i32; 2]> {
    let t = TILE as i32;
    let (x0, y0) = (px[0].div_euclid(t), px[1].div_euclid(t));
    let (x1, y1) = ((px[2] - 1).div_euclid(t), (px[3] - 1).div_euclid(t));
    let mut out = Vec::new();
    // A bounded grid: a runaway rectangle can't allocate forever.
    for ty in y0..=y1.min(y0 + 256) {
        for tx in x0..=x1.min(x0 + 256) {
            out.push([tx, ty]);
        }
    }
    out
}

/// Clear tile `t`'s pixels under discs (centre and radius in drawing
/// units), with a soft one-pixel edge. Returns whether anything changed.
pub fn erase(pix: &mut Pixmap, t: [i32; 2], discs: &[([f32; 2], f32)]) -> bool {
    let (ox, oy) = (t[0] * TILE as i32, t[1] * TILE as i32);
    let data = pix.data_mut();
    let mut changed = false;
    for &(c, r) in discs {
        let (cx, cy, r) = (c[0] * SCALE, c[1] * SCALE, r * SCALE);
        let x0 = ((cx - r - 1.0).floor() as i32 - ox).max(0);
        let x1 = ((cx + r + 1.0).ceil() as i32 - ox).min(TILE as i32);
        let y0 = ((cy - r - 1.0).floor() as i32 - oy).max(0);
        let y1 = ((cy + r + 1.0).ceil() as i32 - oy).min(TILE as i32);
        for row in y0..y1 {
            for col in x0..x1 {
                let (px, py) = ((ox + col) as f32 + 0.5, (oy + row) as f32 + 0.5);
                let d = (px - cx).hypot(py - cy);
                let cut = (r - d + 0.5).clamp(0.0, 1.0);
                if cut <= 0.0 {
                    continue;
                }
                let i = ((row * TILE as i32 + col) * 4) as usize;
                if data[i + 3] == 0 {
                    continue;
                }
                changed = true;
                let keep = 1.0 - cut;
                for v in &mut data[i..i + 4] {
                    *v = (f32::from(*v) * keep).round() as u8;
                }
            }
        }
    }
    changed
}

/// Tiles waiting to be written, and a signal when that reaches zero.
static WRITING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// Write tiles as PNG files into `dir` on a worker thread. Each stays held
/// in memory until its file is there.
pub fn write(dir: PathBuf, tiles: Vec<(u64, Arc<Pixmap>)>) {
    if tiles.is_empty() {
        return;
    }
    if let Ok(mut n) = WRITING.0.lock() {
        *n += tiles.len();
    }
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(&dir);
        for (key, pix) in tiles {
            let path = dir.join(file_name(key));
            let written = path.is_file() || write_png(&path, &pix);
            if written {
                crate::remember_image(path, pix);
                release(key);
            }
            if let Ok(mut n) = WRITING.0.lock() {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    WRITING.1.notify_all();
                }
            }
        }
    });
}

fn write_png(path: &Path, pix: &Pixmap) -> bool {
    let Ok(bytes) = pix.encode_png() else {
        return false;
    };
    // Write beside it and rename, so a crash never leaves half a tile.
    let part = path.with_extension("png.part");
    std::fs::write(&part, bytes).is_ok() && std::fs::rename(&part, path).is_ok()
}

/// Wait until every tile is on disk (before a save copies the media).
pub fn flush() {
    let Ok(mut n) = WRITING.0.lock() else {
        return;
    };
    while *n > 0 {
        match WRITING.1.wait(n) {
            Ok(next) => n = next,
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_their_grid_cells() {
        assert_eq!(
            tile_of(&PlacedImage {
                media: 0,
                rect: tile_rect([-2, 3]),
            }),
            [-2, 3]
        );
        assert_eq!(covered_tiles([0, 0, 256, 256]), vec![[0, 0]]);
        assert_eq!(covered_tiles([-1, 0, 257, 1]).len(), 3);
    }

    #[test]
    fn erasing_clears_under_the_disc_only() {
        let mut pix = Pixmap::new(TILE, TILE).unwrap();
        pix.fill(tiny_skia::Color::BLACK);
        // A disc at drawing (10, 10), radius 5: pixels (20, 20), radius 10.
        assert!(erase(&mut pix, [0, 0], &[([10.0, 10.0], 5.0)]));
        let at = |x: u32, y: u32| pix.data()[((y * TILE + x) * 4 + 3) as usize];
        assert_eq!(at(20, 20), 0);
        assert_eq!(at(100, 100), 255);
        assert!(!is_blank(&pix));
    }

    #[test]
    fn keys_follow_the_pixels() {
        let a = Pixmap::new(TILE, TILE).unwrap();
        let mut b = a.clone();
        assert_eq!(key_of(&a), key_of(&b));
        b.fill(tiny_skia::Color::WHITE);
        assert_ne!(key_of(&a), key_of(&b));
    }
}
