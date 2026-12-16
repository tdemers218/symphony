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
    use symphony_core::stroke::Medium;
    if scene.settings.pixel_art.on && stroke.texture.is_none_or(|t| t.medium == Medium::Ink) {
        return bake_cells(scene, paint, stroke);
    }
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
    let Some(mut cov) = symphony_vector::stamp::rasterize(stroke, &tex, tip, grain, m, clip) else {
        return Vec::new();
    };
    let strength = tex.strength.clamp(0., 1.);
    match tex.medium {
        Medium::Smear => return smear(scene, paint, stroke, &cov, strength),
        Medium::Wash | Medium::Bloom => wash(&mut cov, strength, tex.medium == Medium::Bloom),
        _ => {}
    }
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

/// The art pixels (cells `size` drawing units square) a line through
/// `points` covers, one pixel wide, in order and without repeats. With
/// `perfect`, an L-shaped corner loses its middle pixel, as pixel
/// artists draw lines (Aseprite's pixel-perfect mode).
pub fn line_cells(points: &[[f32; 2]], size: f32, perfect: bool) -> Vec<[i32; 2]> {
    let cell = |p: [f32; 2]| [(p[0] / size).floor() as i32, (p[1] / size).floor() as i32];
    let mut out: Vec<[i32; 2]> = Vec::new();
    let push = |c: [i32; 2], out: &mut Vec<[i32; 2]>| {
        if out.last() != Some(&c) {
            out.push(c);
        }
    };
    let Some(&first) = points.first() else {
        return out;
    };
    push(cell(first), &mut out);
    for w in points.windows(2) {
        // Bresenham from cell to cell.
        let (a, b) = (cell(w[0]), cell(w[1]));
        let (dx, dy) = ((b[0] - a[0]).abs(), -(b[1] - a[1]).abs());
        let (sx, sy) = ((b[0] - a[0]).signum(), (b[1] - a[1]).signum());
        let (mut x, mut y, mut err) = (a[0], a[1], dx + dy);
        loop {
            push([x, y], &mut out);
            if [x, y] == b {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }
    if perfect {
        let mut kept: Vec<[i32; 2]> = Vec::with_capacity(out.len());
        for (i, &c) in out.iter().enumerate() {
            if let (Some(&prev), Some(&next)) = (kept.last(), out.get(i + 1)) {
                let touches =
                    |p: [i32; 2], q: [i32; 2]| (p[0] - q[0]).abs() + (p[1] - q[1]).abs() == 1;
                let diagonal = (prev[0] - next[0]).abs() == 1 && (prev[1] - next[1]).abs() == 1;
                if diagonal && touches(prev, c) && touches(c, next) {
                    continue;
                }
            }
            kept.push(c);
        }
        out = kept;
    }
    out
}

/// A pixel-art stroke: whole cells in its colour, hard-edged, as wide as
/// the brush in cells (at least one).
fn bake_cells(scene: &Scene, paint: &[PlacedImage], stroke: &Stroke) -> Vec<([i32; 2], Pixmap)> {
    let art = scene.settings.pixel_art;
    let size = art.size.max(1) as f32;
    let pts: Vec<[f32; 2]> = stroke.points.iter().map(|p| [p.x, p.y]).collect();
    // As wide as the brush's widest point, in whole cells.
    let width = stroke
        .points
        .iter()
        .map(|p| stroke.point_width(p))
        .fold(0.0f32, f32::max);
    let n = ((width / size).round() as i32).max(1);
    let line = line_cells(&pts, size, art.perfect && n == 1);
    let mut cells = std::collections::BTreeSet::new();
    let (lo, hi) = (-(n - 1) / 2, n / 2);
    for c in line {
        for dy in lo..=hi {
            for dx in lo..=hi {
                cells.insert([c[0] + dx, c[1] + dy]);
            }
        }
    }
    fill_cells(scene, paint, &cells, scene.swatch_rgba(stroke.swatch), size)
}

/// Fill `cells` (each `size` drawing units square) with a flat colour.
fn fill_cells(
    scene: &Scene,
    paint: &[PlacedImage],
    cells: &std::collections::BTreeSet<[i32; 2]>,
    [r, g, b, alpha]: [u8; 4],
    size: f32,
) -> Vec<([i32; 2], Pixmap)> {
    if cells.is_empty() {
        return Vec::new();
    }
    let side = size * SCALE;
    let span = |c: i32| {
        (
            (c as f32 * side).round() as i32,
            ((c + 1) as f32 * side).round() as i32,
        )
    };
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for c in cells {
        let (a, b) = span(c[0]);
        let (u, v) = span(c[1]);
        (x0, x1, y0, y1) = (x0.min(a), x1.max(b), y0.min(u), y1.max(v));
    }
    let a = u32::from(alpha);
    let mut out = Vec::new();
    for t in covered_tiles([x0, y0, x1, y1]) {
        let existing = paint.iter().find(|p| tile_of(p) == t);
        let Some(mut pix) = tile_pixels(scene, existing) else {
            continue;
        };
        let (ox, oy) = (t[0] * TILE as i32, t[1] * TILE as i32);
        let data = pix.data_mut();
        let mut changed = false;
        for c in cells {
            let (cx0, cx1) = span(c[0]);
            let (cy0, cy1) = span(c[1]);
            for py in cy0.max(oy)..cy1.min(oy + TILE as i32) {
                for px in cx0.max(ox)..cx1.min(ox + TILE as i32) {
                    let i = (((py - oy) * TILE as i32 + (px - ox)) * 4) as usize;
                    // Source-over at full coverage: no soft edges.
                    let inv = 255 - a;
                    for (k, src) in [r, g, b].into_iter().enumerate() {
                        data[i + k] =
                            ((u32::from(src) * a + u32::from(data[i + k]) * inv) / 255) as u8;
                    }
                    data[i + 3] = (a + u32::from(data[i + 3]) * inv / 255) as u8;
                    changed = true;
                }
            }
        }
        if changed {
            out.push((t, pix));
        }
    }
    out
}

/// Pixel art's eraser: clears whole cells (`size` drawing units square)
/// whose middle the eraser covers, or the cell under it when it's smaller
/// than one.
pub fn erase_cells(pix: &mut Pixmap, t: [i32; 2], discs: &[([f32; 2], f32)], size: f32) -> bool {
    let side = size * SCALE;
    let (ox, oy) = (t[0] * TILE as i32, t[1] * TILE as i32);
    let mut cells = std::collections::BTreeSet::new();
    for &(c, r) in discs {
        let (cx, cy) = ((c[0] / size).floor() as i32, (c[1] / size).floor() as i32);
        cells.insert([cx, cy]);
        let reach = (r / size).ceil() as i32;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let mid = [
                    (cx + dx) as f32 * size + size / 2.0,
                    (cy + dy) as f32 * size + size / 2.0,
                ];
                if (mid[0] - c[0]).hypot(mid[1] - c[1]) <= r {
                    cells.insert([cx + dx, cy + dy]);
                }
            }
        }
    }
    let data = pix.data_mut();
    let mut changed = false;
    for c in cells {
        let (x0, x1) = (
            (c[0] as f32 * side).round() as i32,
            ((c[0] + 1) as f32 * side).round() as i32,
        );
        let (y0, y1) = (
            (c[1] as f32 * side).round() as i32,
            ((c[1] + 1) as f32 * side).round() as i32,
        );
        for py in y0.max(oy)..y1.min(oy + TILE as i32) {
            for px in x0.max(ox)..x1.min(ox + TILE as i32) {
                let i = (((py - oy) * TILE as i32 + (px - ox)) * 4) as usize;
                if data[i + 3] != 0 {
                    data[i..i + 4].fill(0);
                    changed = true;
                }
            }
        }
    }
    changed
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

// Water spreads through the stamped footprint. Neighbour exchange is
// conservative before deposition and uses the whole coverage, so tile
// edges cannot act as dams. A dry rim traps more pigment in a bloom.
pub fn wash(c: &mut symphony_vector::stamp::Coverage, water: f32, bloom: bool) {
    let w = c.width as usize;
    let mut mobile = c.data.clone();
    let mut next = mobile.clone();
    let passes = if bloom { 8 } else { 3 };
    for _ in 0..passes {
        for (i, v) in mobile.iter().copied().enumerate() {
            if c.data[i] == 0 {
                continue;
            }
            let mut flux = 0.;
            for j in [
                i.wrapping_sub(w),
                i + w,
                if i % w > 0 { i - 1 } else { i },
                if i % w + 1 < w { i + 1 } else { i },
            ] {
                if c.data.get(j).copied().unwrap_or(0) > 0 {
                    flux += mobile[j] as f32 - v as f32;
                }
            }
            next[i] = (v as f32 + flux * water * 0.22).round() as u8;
        }
        std::mem::swap(&mut mobile, &mut next);
    }
    for (i, d) in c.data.iter_mut().enumerate() {
        let wet = mobile[i] as f32 / 255.;
        let x = c.x.wrapping_add((i % w) as i32) as u32;
        let y = c.y.wrapping_add((i / w) as i32) as u32;
        let h = x.wrapping_mul(0x85ebca6b) ^ y.wrapping_mul(0xc2b2ae35);
        let paper = (h.wrapping_mul(0x7feb352d) >> 24) as f32 / 255.;
        let rim = if bloom { 1.65 * wet * (1. - wet) } else { 0. };
        *d = (255. * (wet * (1. - water * 0.65) + water * rim) * (1. - paper * water * 0.26)) as u8;
    }
}

// Move premultiplied paint along successive short sections of the path.
// A snapshot for each dab prevents read-after-write streaks. The same
// drawing-space grid spans all touched tiles, including negative ones.
fn smear(
    scene: &Scene,
    paint: &[PlacedImage],
    stroke: &Stroke,
    c: &symphony_vector::stamp::Coverage,
    strength: f32,
) -> Vec<([i32; 2], Pixmap)> {
    if paint.is_empty() || strength <= 0. {
        return Vec::new();
    }
    let w = c.width as usize;
    let mut pixels = vec![[0u8; 4]; c.data.len()];
    let mut tiles = Vec::new();
    for t in covered_tiles([c.x, c.y, c.x + c.width as i32, c.y + c.height as i32]) {
        let Some(pix) = tile_pixels(scene, paint.iter().find(|p| tile_of(p) == t)) else {
            continue;
        };
        let ox = t[0] * TILE as i32 - c.x;
        let oy = t[1] * TILE as i32 - c.y;
        let mut used = false;
        for y in oy.max(0)..(oy + TILE as i32).min(c.height as i32) {
            for x in ox.max(0)..(ox + TILE as i32).min(c.width as i32) {
                let i = y as usize * w + x as usize;
                if c.data[i] > 0 {
                    used = true;
                    let j = ((y - oy) * TILE as i32 + x - ox) as usize * 4;
                    pixels[i].copy_from_slice(&pix.data()[j..j + 4]);
                }
            }
        }
        if used {
            tiles.push((t, pix, ox, oy));
        }
    }
    let mut changes = Vec::new();
    let Some(start) = stroke.points.first() else {
        return vec![];
    };
    let mut prev = (start.x * SCALE - c.x as f32, start.y * SCALE - c.y as f32);
    for pt in stroke.points.iter().skip(1) {
        let end = (pt.x * SCALE - c.x as f32, pt.y * SCALE - c.y as f32);
        let r = (stroke.point_width(pt) * SCALE * 0.5).clamp(1., 1024.);
        let dist = (end.0 - prev.0).hypot(end.1 - prev.1);
        if dist < 1. {
            continue;
        }
        let steps = (dist / (r * 0.32).max(1.)).ceil().clamp(1., 8192.) as usize;
        let dx = (end.0 - prev.0) / steps as f32;
        let dy = (end.1 - prev.1) / steps as f32;
        for _ in 0..steps {
            prev.0 += dx;
            prev.1 += dy;
            for y in ((prev.1 - r) as i32).max(0)..((prev.1 + r).ceil() as i32).min(c.height as i32)
            {
                for x in
                    ((prev.0 - r) as i32).max(0)..((prev.0 + r).ceil() as i32).min(c.width as i32)
                {
                    let i = y as usize * w + x as usize;
                    let sx = x - dx.round() as i32;
                    let sy = y - dy.round() as i32;
                    if sx < 0 || sy < 0 || sx >= c.width as i32 || sy >= c.height as i32 {
                        continue;
                    }
                    let j = sy as usize * w + sx as usize;
                    if c.data[i] == 0 || c.data[j] == 0 || pixels[i] == pixels[j] {
                        continue;
                    }
                    let q = ((x as f32 - prev.0).powi(2) + (y as f32 - prev.1).powi(2)) / (r * r);
                    if q >= 1. {
                        continue;
                    }
                    let f = strength * (1. - q) * c.data[i] as f32 / 255.;
                    let out: [u8; 4] = std::array::from_fn(|k| {
                        (pixels[i][k] as f32 * (1. - f) + pixels[j][k] as f32 * f).round() as u8
                    });
                    changes.push((i, out));
                }
            }
            for (i, out) in changes.drain(..) {
                pixels[i] = out;
            }
        }
    }
    let mut result = Vec::new();
    for (t, mut pix, ox, oy) in tiles {
        let mut dirty = false;
        for y in oy.max(0)..(oy + TILE as i32).min(c.height as i32) {
            for x in ox.max(0)..(ox + TILE as i32).min(c.width as i32) {
                let i = y as usize * w + x as usize;
                if c.data[i] == 0 {
                    continue;
                }
                let j = ((y - oy) * TILE as i32 + x - ox) as usize * 4;
                if pix.data()[j..j + 4] != pixels[i] {
                    pix.data_mut()[j..j + 4].copy_from_slice(&pixels[i]);
                    dirty = true
                }
            }
        }
        if dirty {
            result.push((t, pix))
        }
    }
    result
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

#[cfg(test)]
mod pixel_art_tests {
    use super::*;

    #[test]
    fn a_diagonal_line_steps_one_cell_at_a_time() {
        let cells = line_cells(&[[0.5, 0.5], [30.5, 18.5]], 6.0, false);
        assert_eq!(cells.first(), Some(&[0, 0]));
        assert_eq!(cells.last(), Some(&[5, 3]));
        for w in cells.windows(2) {
            let d = ((w[1][0] - w[0][0]).abs(), (w[1][1] - w[0][1]).abs());
            assert!(d.0 <= 1 && d.1 <= 1, "a gap between {:?}", w);
        }
    }

    #[test]
    fn pixel_perfect_drops_the_corner_of_an_l() {
        // Right one, then down one: an L whose corner doubles the line.
        let l = [[0.5, 0.5], [6.5, 0.5], [6.5, 6.5]];
        let rough = line_cells(&l, 6.0, false);
        assert_eq!(rough, vec![[0, 0], [1, 0], [1, 1]]);
        let clean = line_cells(&l, 6.0, true);
        assert_eq!(clean, vec![[0, 0], [1, 1]]);
        // A straight run keeps every cell.
        assert_eq!(line_cells(&[[0.5, 0.5], [18.5, 0.5]], 6.0, true).len(), 4);
    }
}
