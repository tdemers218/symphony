//! Assisted tools (docs/AI-POLICY.md): small trained models that help with
//! a chore and never make art. Each one:
//!
//! - runs here, on the processor, and never sends anything anywhere;
//! - is downloaded only when the artist asks, from its own publisher,
//!   checked against a pinned SHA-256, and can be removed again;
//! - does nothing while Preferences → AI-free → **Use no AI** is on
//!   (`set_enabled(false)`), which is the default.
//!
//! Symphony ships no model files. The app tells this crate where models
//! live (`set_dir`) and whether AI is allowed (`set_enabled`).

// Copied whole from candle: its larger model sizes stay unused (their
// weights are non-commercial, so only Small is offered).
#[allow(dead_code)]
mod depth_anything_v2;
mod dinov2;

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

/// A model Symphony can download.
#[derive(Debug)]
pub struct ModelInfo {
    pub title: &'static str,
    /// What it does, in a line.
    pub purpose: &'static str,
    /// Where it's used.
    pub used_by: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub page: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
    pub licence: &'static str,
    pub hardware: &'static str,
}

/// Depth Anything V2 Small (Yang et al., 2024), from its authors' own
/// Hugging Face page. Apache-2.0: the larger sizes are non-commercial, so
/// only Small is offered.
pub const DEPTH: ModelInfo = ModelInfo {
    title: "Depth Anything V2 Small",
    purpose: "Guesses how near each part of a picture is, for Height Map's Estimate.",
    used_by: "Height Map → Source → Estimate",
    file: "depth_anything_v2_vits.pth",
    url: "https://huggingface.co/depth-anything/Depth-Anything-V2-Small/resolve/main/depth_anything_v2_vits.pth",
    page: "https://huggingface.co/depth-anything/Depth-Anything-V2-Small",
    sha256: "715fade13be8f229f8a70cc02066f656f2423a59effd0579197bbf57860e1378",
    bytes: 99_218_434,
    licence: "Apache-2.0",
    hardware: "Runs on the processor; about a second a frame, once per picture.",
};

pub const MODELS: [&ModelInfo; 1] = [&DEPTH];

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Where downloaded models live.
pub fn set_dir(dir: PathBuf) {
    if let Ok(mut d) = DIR.lock() {
        *d = Some(dir);
    }
}

/// Whether assisted tools may run: false while **Use no AI** is on.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn path(model: &ModelInfo) -> Option<PathBuf> {
    DIR.lock().ok()?.as_ref().map(|d| d.join(model.file))
}

pub fn installed(model: &ModelInfo) -> bool {
    path(model).is_some_and(|p| p.is_file())
}

/// Allowed and downloaded: the tool can run.
pub fn ready(model: &ModelInfo) -> bool {
    enabled() && installed(model)
}

/// Download `model` from its publisher into the models folder, reporting
/// bytes done through `done`; `cancel` stops it. The file only appears
/// once its SHA-256 matches. Blocking: run it on a worker thread.
pub fn download(model: &ModelInfo, done: &AtomicU64, cancel: &AtomicBool) -> Result<(), String> {
    use sha2::Digest;
    use std::time::Duration;
    let target = path(model).ok_or("There's no folder to keep models in.")?;
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Couldn't make the models folder ({e})."))?;
    }
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(30 * 60)))
            .build(),
    );
    let response = agent
        .get(model.url)
        .header("User-Agent", "Symphony")
        .call()
        .map_err(|e| format!("Couldn't download the model ({e}). Check your connection."))?;
    let mut body = response.into_body().into_reader();
    let part = target.with_extension("part");
    let mut out =
        std::fs::File::create(&part).map_err(|e| format!("Couldn't save the model ({e})."))?;
    let mut hash = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = std::fs::remove_file(&part);
            return Err("Download stopped.".into());
        }
        let n = body
            .read(&mut buf)
            .map_err(|e| format!("The download broke off ({e}). Try again."))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("Couldn't save the model ({e})."))?;
        total += n as u64;
        done.store(total, Ordering::Relaxed);
    }
    drop(out);
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != model.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(
            "The downloaded model isn't the expected file, so it wasn't kept. Try again later."
                .into(),
        );
    }
    std::fs::rename(&part, &target).map_err(|e| format!("Couldn't save the model ({e})."))
}

/// Delete a downloaded model (and forget it if it's loaded).
pub fn remove(model: &ModelInfo) -> Result<(), String> {
    if std::ptr::eq(model, &DEPTH) {
        send(Job::Forget);
    }
    match path(model) {
        Some(p) if p.exists() => {
            std::fs::remove_file(p).map_err(|e| format!("Couldn't remove the model ({e})."))
        }
        _ => Ok(()),
    }
}

/// Work for the model thread.
enum Job {
    Depth {
        rgb: Vec<u8>,
        w: usize,
        h: usize,
        reply: std::sync::mpsc::Sender<Result<DepthMap, String>>,
    },
    /// Let go of the loaded model (it was removed).
    Forget,
}

/// The model lives on one thread of its own: candle's layers can't move
/// between threads, and one estimate at a time keeps memory bounded.
static WORKER: Mutex<Option<std::sync::mpsc::Sender<Job>>> = Mutex::new(None);

fn send(job: Job) {
    let Ok(mut worker) = WORKER.lock() else {
        return;
    };
    let tx = worker.get_or_insert_with(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let _ = std::thread::Builder::new()
            .name("symphony-assist".into())
            .spawn(move || {
                let mut model = None;
                for job in rx {
                    match job {
                        Job::Forget => model = None,
                        Job::Depth { rgb, w, h, reply } => {
                            let _ = reply.send(run_depth(&mut model, &rgb, w, h));
                        }
                    }
                }
            });
        tx
    });
    let _ = tx.send(job);
}

/// The side the model sees: 518 pixels, 37 patches of 14.
const SIDE: usize = 518;

/// A depth guess at the model's own size (stretched over the picture):
/// 0 is the farthest part, 1 the nearest.
#[derive(Clone, Debug)]
pub struct DepthMap {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f32>,
}

impl DepthMap {
    /// The depth at `(u, v)`, each 0 to 1 across the picture, blending the
    /// four nearest values.
    pub fn at(&self, u: f32, v: f32) -> f32 {
        let (w, h) = (self.width as isize, self.height as isize);
        let fx = u * self.width as f32 - 0.5;
        let fy = v * self.height as f32 - 0.5;
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let get =
            |x: isize, y: isize| self.values[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
        let top = get(x0, y0) + (get(x0 + 1, y0) - get(x0, y0)) * tx;
        let bottom = get(x0, y0 + 1) + (get(x0 + 1, y0 + 1) - get(x0, y0 + 1)) * tx;
        top + (bottom - top) * ty
    }
}

/// How near each part of a `w` x `h` straight-RGB picture (3 bytes a
/// pixel) is. Fails when AI is off or the model isn't downloaded. Blocks
/// until the model thread is done, about a second on a laptop's
/// processor: call it from a worker thread.
pub fn estimate_depth(rgb: &[u8], w: usize, h: usize) -> Result<DepthMap, String> {
    if !enabled() {
        return Err("AI is off (Preferences → AI-free → Use no AI).".into());
    }
    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        return Err("The picture is empty.".into());
    }
    let (reply, answer) = std::sync::mpsc::channel();
    send(Job::Depth {
        rgb: rgb[..w * h * 3].to_vec(),
        w,
        h,
        reply,
    });
    answer
        .recv()
        .map_err(|_| "The depth model stopped.".to_string())?
}

fn run_depth(
    model: &mut Option<depth_anything_v2::DepthAnythingV2>,
    rgb: &[u8],
    w: usize,
    h: usize,
) -> Result<DepthMap, String> {
    use candle::{DType, Device, Module, Tensor};
    let device = Device::Cpu;
    if model.is_none() {
        let file = path(&DEPTH)
            .filter(|p| p.is_file())
            .ok_or("The depth model isn't downloaded (Preferences → AI-free).")?;
        let vb = candle_nn::VarBuilder::from_pth(&file, DType::F32, &device)
            .map_err(|e| format!("Couldn't read the depth model ({e})."))?;
        let encoder = dinov2::vit_small(vb.pp("pretrained"))
            .map_err(|e| format!("Couldn't load the depth model ({e})."))?;
        let loaded = depth_anything_v2::DepthAnythingV2::new(
            std::sync::Arc::new(encoder),
            depth_anything_v2::DepthAnythingV2Config::vit_small(),
            vb,
        )
        .map_err(|e| format!("Couldn't load the depth model ({e})."))?;
        *model = Some(loaded);
    }
    let model = model.as_ref().ok_or("The depth model didn't load.")?;
    // Squeezed to 518 x 518 and normalised as the model was trained
    // (ImageNet mean and spread).
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const STD: [f32; 3] = [0.229, 0.224, 0.225];
    let mut input = vec![0f32; 3 * SIDE * SIDE];
    for y in 0..SIDE {
        let sy = ((y as f32 + 0.5) * h as f32 / SIDE as f32).min(h as f32 - 1.0) as usize;
        for x in 0..SIDE {
            let sx = ((x as f32 + 0.5) * w as f32 / SIDE as f32).min(w as f32 - 1.0) as usize;
            let i = (sy * w + sx) * 3;
            for c in 0..3 {
                input[c * SIDE * SIDE + y * SIDE + x] =
                    (f32::from(rgb[i + c]) / 255.0 - MEAN[c]) / STD[c];
            }
        }
    }
    let run = || -> candle::Result<DepthMap> {
        let t = Tensor::from_vec(input, (1, 3, SIDE, SIDE), &device)?;
        let depth = model.forward(&t)?;
        let (_, _, dh, dw) = depth.dims4()?;
        let flat = depth
            .flatten_all()?
            .to_dtype(DType::F32)?
            .to_vec1::<f32>()?;
        let (lo, hi) = flat
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        let span = (hi - lo).max(1e-6);
        Ok(DepthMap {
            width: dw,
            height: dh,
            values: flat.iter().map(|v| (v - lo) / span).collect(),
        })
    };
    run().map_err(|e| format!("The depth model failed ({e})."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_runs_while_ai_is_off() {
        set_enabled(false);
        assert!(estimate_depth(&[0; 12], 2, 2).is_err());
        assert!(!ready(&DEPTH));
    }

    /// Runs the real model when one is at $SYMPHONY_DEPTH_MODEL (it isn't
    /// in the repository), on the binary PPM at $SYMPHONY_DEPTH_IMAGE,
    /// writing the depth next to it as a PGM to look at. The picture's
    /// bottom (the near floor) must come out nearer than its top.
    #[test]
    #[ignore]
    fn the_real_model_sees_the_floor_come_nearer() {
        let (Some(file), Some(image)) = (
            std::env::var_os("SYMPHONY_DEPTH_MODEL").map(PathBuf::from),
            std::env::var_os("SYMPHONY_DEPTH_IMAGE").map(PathBuf::from),
        ) else {
            return;
        };
        set_dir(file.parent().unwrap().to_path_buf());
        set_enabled(true);
        let bytes = std::fs::read(&image).unwrap();
        let header: Vec<&[u8]> = bytes.splitn(5, |b| b.is_ascii_whitespace()).collect();
        let w: usize = std::str::from_utf8(header[1]).unwrap().parse().unwrap();
        let h: usize = std::str::from_utf8(header[2]).unwrap().parse().unwrap();
        let rgb = &bytes[bytes.len() - w * h * 3..];
        let depth = estimate_depth(rgb, w, h).unwrap();
        let full: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                depth.at((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32)
            })
            .collect();
        let mut pgm = format!("P5 {w} {h} 255\n").into_bytes();
        pgm.extend(full.iter().map(|v| (v * 255.0) as u8));
        std::fs::write(image.with_extension("depth.pgm"), pgm).unwrap();
        let row = |y: usize| full[y * w..(y + 1) * w].iter().sum::<f32>() / w as f32;
        assert!(row(h - 2) > row(2), "bottom {} top {}", row(h - 2), row(2));
    }
}
