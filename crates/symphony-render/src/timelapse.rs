//! Time-lapse recordings: a picture of the artwork after each change,
//! stored as the part that changed. Most changes are one stroke, so a
//! frame is a small patch, and a whole picture is kept every so often so
//! replay can jump anywhere without going back to the start.
//!
//! The file is append-only: a record is written whole after the last one,
//! and a record cut short (the app stopped mid-write) is dropped the next
//! time the file is opened, so a crash loses at most one frame.
//!
//! Layout: `MAGIC`, then records. A record is its length (u32, little
//! endian), then: kind (0 whole picture, 1 patch), the picture's width and
//! height, the patch's x, y, width and height (u32 each), and the patch as
//! a PNG.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use image::{ImageEncoder, RgbaImage};

/// The recording's file name inside its folder.
pub const FILE: &str = "recording.sytl";

const MAGIC: &[u8; 8] = b"SYMTL\0\0\x01";
const HEAD: usize = 1 + 6 * 4;
/// A whole picture at least this often.
const KEY_EVERY: u32 = 120;
/// A record larger than this is damage, not a frame.
const MAX_RECORD: u32 = 256 << 20;

/// Adds frames to a recording.
pub struct Writer {
    file: File,
    last: Option<RgbaImage>,
    since_key: u32,
    frames: usize,
}

impl Writer {
    /// Open the recording at `path` to add to it, creating it if needed.
    pub fn open(path: &Path) -> io::Result<Writer> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let frames = if file.metadata()?.len() == 0 {
            file.write_all(MAGIC)?;
            0
        } else {
            let (entries, end) = scan(&mut file)?;
            // Drop a record cut short.
            file.set_len(end)?;
            entries.len()
        };
        file.seek(SeekFrom::End(0))?;
        Ok(Writer {
            file,
            // The first frame added is always a whole picture.
            last: None,
            since_key: 0,
            frames,
        })
    }

    /// Frames recorded so far.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Add `picture` if it differs from the last one. Returns whether it
    /// was added.
    pub fn add(&mut self, picture: &RgbaImage) -> io::Result<bool> {
        let (w, h) = picture.dimensions();
        let patch = match &self.last {
            Some(last) if last.dimensions() == (w, h) && self.since_key < KEY_EVERY => {
                match changed(last, picture) {
                    None => return Ok(false),
                    // Most of it changed: a whole picture costs the same.
                    Some(r)
                        if u64::from(r[2]) * u64::from(r[3]) * 2 > u64::from(w) * u64::from(h) =>
                    {
                        None
                    }
                    Some(r) => Some(r),
                }
            }
            _ => None,
        };
        let (kind, [x, y, pw, ph]) = match patch {
            Some(r) => (1u8, r),
            None => (0u8, [0, 0, w, h]),
        };
        let crop = image::imageops::crop_imm(picture, x, y, pw, ph).to_image();
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new_with_quality(
            &mut png,
            image::codecs::png::CompressionType::Default,
            image::codecs::png::FilterType::Adaptive,
        )
        .write_image(crop.as_raw(), pw, ph, image::ExtendedColorType::Rgba8)
        .map_err(io::Error::other)?;
        let mut record = Vec::with_capacity(4 + HEAD + png.len());
        record.extend_from_slice(&((HEAD + png.len()) as u32).to_le_bytes());
        record.push(kind);
        for v in [w, h, x, y, pw, ph] {
            record.extend_from_slice(&v.to_le_bytes());
        }
        record.extend_from_slice(&png);
        // One write, so a record is whole or (after a crash) cut short.
        self.file.write_all(&record)?;
        self.file.flush()?;
        self.since_key = if kind == 0 { 1 } else { self.since_key + 1 };
        self.last = Some(picture.clone());
        self.frames += 1;
        Ok(true)
    }
}

/// The smallest rectangle holding every pixel that differs, as x, y,
/// width, height.
fn changed(a: &RgbaImage, b: &RgbaImage) -> Option<[u32; 4]> {
    let (w, h) = a.dimensions();
    let row = w as usize * 4;
    let (pa, pb) = (a.as_raw(), b.as_raw());
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..h as usize {
        let (ra, rb) = (&pa[y * row..(y + 1) * row], &pb[y * row..(y + 1) * row]);
        if ra == rb {
            continue;
        }
        let pixels = || ra.as_chunks::<4>().0.iter().zip(rb.as_chunks::<4>().0);
        let first = pixels().position(|(p, q)| p != q).unwrap_or(0) as u32;
        let last = pixels().rposition(|(p, q)| p != q).unwrap_or(0) as u32;
        x0 = x0.min(first);
        x1 = x1.max(last);
        y0 = y0.min(y as u32);
        y1 = y as u32;
    }
    (x0 != u32::MAX).then(|| [x0, y0, x1 - x0 + 1, y1 - y0 + 1])
}

/// Where a frame's record is.
#[derive(Clone, Copy, Debug)]
struct Entry {
    at: u64,
    len: u32,
    key: bool,
}

/// Every whole record after the header, and where the last one ends.
fn scan(file: &mut File) -> io::Result<(Vec<Entry>, u64)> {
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(0))?;
    let mut magic = [0u8; 8];
    file.read_exact(&mut magic)
        .map_err(|_| io::Error::other("This isn't a Symphony time-lapse."))?;
    if &magic != MAGIC {
        return Err(io::Error::other("This isn't a Symphony time-lapse."));
    }
    let mut entries = Vec::new();
    let mut at = MAGIC.len() as u64;
    let mut head = [0u8; 5];
    while at + 4 + HEAD as u64 <= size {
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head)?;
        let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        if (len as usize) < HEAD || len > MAX_RECORD || at + 4 + u64::from(len) > size {
            break;
        }
        entries.push(Entry {
            at: at + 4,
            len,
            key: head[4] == 0,
        });
        at += 4 + u64::from(len);
    }
    Ok((entries, at))
}

/// A recording, read back.
pub struct Recording {
    file: File,
    entries: Vec<Entry>,
    canvas: Option<RgbaImage>,
    /// The frame `canvas` shows.
    at: Option<usize>,
}

impl Recording {
    pub fn open(path: &Path) -> io::Result<Recording> {
        let mut file = File::open(path)?;
        let (entries, _) = scan(&mut file)?;
        Ok(Recording {
            file,
            entries,
            canvas: None,
            at: None,
        })
    }

    /// How many frames it holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The picture at frame `i` (counting from 0). Going forward only
    /// applies the frames between; going back starts from the whole
    /// picture before it.
    pub fn frame(&mut self, i: usize) -> io::Result<&RgbaImage> {
        if i >= self.entries.len() {
            return Err(io::Error::other("No such frame."));
        }
        let key = self.entries[..=i]
            .iter()
            .rposition(|e| e.key)
            .ok_or_else(|| io::Error::other("The recording is damaged."))?;
        let from = match self.at {
            Some(at) if at >= key && at <= i && self.canvas.is_some() => at + 1,
            _ => key,
        };
        for k in from..=i {
            self.apply(k)?;
            self.at = Some(k);
        }
        self.canvas
            .as_ref()
            .ok_or_else(|| io::Error::other("The recording is damaged."))
    }

    fn apply(&mut self, k: usize) -> io::Result<()> {
        let e = self.entries[k];
        let mut bytes = vec![0u8; e.len as usize];
        self.file.seek(SeekFrom::Start(e.at))?;
        self.file.read_exact(&mut bytes)?;
        let num = |i: usize| {
            let o = 1 + i * 4;
            u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
        };
        let [w, h, x, y, pw, ph] = [num(0), num(1), num(2), num(3), num(4), num(5)];
        let patch = image::load_from_memory_with_format(&bytes[HEAD..], image::ImageFormat::Png)
            .map_err(io::Error::other)?
            .to_rgba8();
        if patch.dimensions() != (pw, ph) || x.saturating_add(pw) > w || y.saturating_add(ph) > h {
            return Err(io::Error::other("The recording is damaged."));
        }
        if e.key {
            self.canvas = Some(patch);
            return Ok(());
        }
        let canvas = match &mut self.canvas {
            Some(c) if c.dimensions() == (w, h) => c,
            _ => return Err(io::Error::other("The recording is damaged.")),
        };
        image::imageops::replace(canvas, &patch, i64::from(x), i64::from(y));
        Ok(())
    }
}

/// Which of `total` frames to show for a replay of `count` frames: evenly
/// spread, always ending on the last.
pub fn condensed(total: usize, count: usize) -> Vec<usize> {
    if total <= count || count < 2 {
        return (0..total).collect();
    }
    (0..count).map(|i| i * (total - 1) / (count - 1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, dots: &[(u32, u32)]) -> RgbaImage {
        let mut p = RgbaImage::from_pixel(w, h, image::Rgba([255, 255, 255, 255]));
        for &(x, y) in dots {
            p.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
        }
        p
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("symphony-timelapse-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(FILE)
    }

    #[test]
    fn frames_come_back_as_recorded_in_any_order() {
        let path = temp("order");
        let pictures: Vec<_> = (0..300u32)
            .map(|i| {
                picture(
                    64,
                    48,
                    &(0..=i % 60).map(|k| (k, (i / 60) * 9)).collect::<Vec<_>>(),
                )
            })
            .collect();
        let mut w = Writer::open(&path).unwrap();
        for p in &pictures {
            w.add(p).unwrap();
        }
        let mut r = Recording::open(&path).unwrap();
        assert_eq!(r.len(), pictures.len());
        for i in [0, 5, 299, 10, 130, 129, 250, 0] {
            assert_eq!(r.frame(i).unwrap(), &pictures[i], "frame {i}");
        }
    }

    #[test]
    fn an_unchanged_picture_adds_nothing_and_a_stroke_is_a_small_patch() {
        let path = temp("small");
        let mut w = Writer::open(&path).unwrap();
        let blank = picture(400, 300, &[]);
        assert!(w.add(&blank).unwrap());
        let whole = std::fs::metadata(&path).unwrap().len();
        assert!(!w.add(&blank).unwrap());
        assert!(w.add(&picture(400, 300, &[(10, 10), (12, 11)])).unwrap());
        let patch = std::fs::metadata(&path).unwrap().len() - whole;
        assert!(patch < 200, "a 3x2 change took {patch} bytes");
    }

    #[test]
    fn recording_carries_on_after_reopening_and_a_cut_short_frame_is_dropped() {
        let path = temp("reopen");
        let a = picture(32, 32, &[(1, 1)]);
        let b = picture(32, 32, &[(1, 1), (5, 5)]);
        Writer::open(&path).unwrap().add(&a).unwrap();
        // A crash mid-write: half a record at the end.
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&[200, 0, 0, 0, 1, 2, 3]).unwrap();
        drop(f);
        let mut w = Writer::open(&path).unwrap();
        assert_eq!(w.frames(), 1);
        w.add(&b).unwrap();
        let mut r = Recording::open(&path).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r.frame(1).unwrap(), &b);
    }

    #[test]
    fn a_condensed_replay_spreads_evenly_and_ends_on_the_last_frame() {
        assert_eq!(condensed(5, 10), vec![0, 1, 2, 3, 4]);
        let c = condensed(1000, 4);
        assert_eq!(c, vec![0, 333, 666, 999]);
    }
}
