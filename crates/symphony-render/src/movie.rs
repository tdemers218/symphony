//! Movie export: H.264 video in an MP4 file, encoded with Cisco's OpenH264
//! binary. Like Harmony, Symphony never ships the codec. The user downloads
//! Cisco's own binary separately (see docs/CODECS.md), and this module loads
//! it from the path it's given. `openh264` refuses any file whose SHA-256
//! isn't a known Cisco build.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use mp4::{
    AvcConfig, FourCC, MediaConfig, Mp4Config, Mp4Sample, Mp4Writer, TrackConfig, TrackType,
};
use openh264::encoder::{
    BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, RateControlMode, UsageType,
};
use openh264::formats::{RgbaSliceU8, YUVBuffer};
use openh264::OpenH264API;
use symphony_core::doc::Scene;

/// H.264 NAL unit types we care about.
const NAL_IDR: u8 = 5;
const NAL_SPS: u8 = 7;
const NAL_PPS: u8 = 8;

/// Split an Annex B byte stream into NAL units without their start codes.
pub fn split_annex_b(stream: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut units = Vec::with_capacity(starts.len());
    for (k, &s) in starts.iter().enumerate() {
        let mut end = starts.get(k + 1).map_or(stream.len(), |next| next - 3);
        // A 4-byte start code leaves one zero at the end of the previous unit.
        while end > s && stream[end - 1] == 0 {
            end -= 1;
        }
        if end > s {
            units.push(&stream[s..end]);
        }
    }
    units
}

pub fn output_frame_count(source_frames: u32, source_fps: f32, output_fps: f32) -> u32 {
    (f64::from(source_frames) * f64::from(output_fps) / f64::from(source_fps.max(1.0)))
        .round()
        .max(1.0) as u32
}

/// Encode frames `first..=last` of `scene` at `w` x `h` into an MP4 at
/// `out`, keeping each frame in `ck` (and reusing ones kept from an
/// unfinished export). Returns how many were reused.
#[allow(clippy::too_many_arguments)]
pub fn export_mp4(
    scene: &Scene,
    codec: &Path,
    out: &Path,
    ck: &crate::checkpoint::Checkpoint,
    sketch: Option<f32>,
    first: u32,
    last: u32,
    w: u32,
    h: u32,
    movie_fps: Option<f32>,
    cancel: &AtomicBool,
    progress: &dyn Fn(u32, u32),
) -> Result<u32, String> {
    // 4:2:0 video needs even sizes.
    let (w, h) = ((w & !1).max(2), (h & !1).max(2));
    let source_fps = scene.settings.fps.max(1.0);
    let fps = movie_fps.unwrap_or(source_fps);
    if !source_fps.is_finite() || !fps.is_finite() || !(1.0..=120.0).contains(&fps) {
        return Err("Choose a valid movie frame rate.".into());
    }
    let mut movie = Mp4Encoder::new(codec, out, w, h, fps)?;
    let total = output_frame_count(last - first + 1, source_fps, fps);

    let frames: Vec<u32> = (0..total)
        .map(|i| {
            let offset = (f64::from(i) * f64::from(source_fps) / f64::from(fps)).floor() as u32;
            first.saturating_add(offset).min(last)
        })
        .collect();
    // Frames render ahead across the cores while this thread encodes.
    // Colour conversion happens there too.
    let to_yuv = |img: image::RgbaImage| to_yuv(img.as_raw(), w, h);
    let reused = crate::in_order(
        scene,
        &frames,
        w,
        h,
        sketch,
        ck,
        cancel,
        to_yuv,
        |i, f, yuv| {
            movie
                .push(&yuv)
                .map_err(|e| format!("Couldn't encode frame {f} ({e})."))?;
            progress(i as u32 + 1, total);
            Ok(())
        },
    )?;
    movie.finish()?;
    Ok(reused)
}

/// RGBA pixels (`w` x `h`, even sizes) as the codec's YUV.
pub fn to_yuv(rgba: &[u8], w: u32, h: u32) -> YUVBuffer {
    YUVBuffer::from_rgb_source(RgbaSliceU8::new(rgba, (w as usize, h as usize)))
}

/// An H.264 MP4 being written a frame at a time: movie export and
/// time-lapse export both use it.
pub struct Mp4Encoder {
    encoder: Encoder,
    file: Option<BufWriter<File>>,
    writer: Option<Mp4Writer<BufWriter<File>>>,
    size: [u32; 2],
    timescale: u32,
    frames: u64,
}

/// Timescale ticks per frame, so fractional rates (23.976) stay close.
const TICKS_PER_FRAME: u32 = 100;

impl Mp4Encoder {
    /// Start a movie at `out`. Sizes must be even (4:2:0 video).
    pub fn new(codec: &Path, out: &Path, w: u32, h: u32, fps: f32) -> Result<Self, String> {
        if !w.is_multiple_of(2) || !h.is_multiple_of(2) || w == 0 || h == 0 {
            return Err("A movie needs an even width and height.".into());
        }
        if !fps.is_finite() || !(1.0..=120.0).contains(&fps) {
            return Err("Choose a valid movie frame rate.".into());
        }
        let api = OpenH264API::from_blob_path(codec).map_err(|e| {
            format!(
                "Couldn't load the OpenH264 codec ({e}). Download it again in Preferences > Video."
            )
        })?;
        // Animation is flat colour with sharp lines, so aim for a generous
        // rate. (OpenH264 only accepts its real-time usage modes; screen
        // content suits flat colour best.)
        let bps = ((w * h) as f32 * fps * 0.12) as u32;
        let config = EncoderConfig::new()
            .max_frame_rate(FrameRate::from_hz(fps))
            .bitrate(BitRate::from_bps(bps.max(500_000)))
            .rate_control_mode(RateControlMode::Quality)
            .usage_type(UsageType::ScreenContentRealTime)
            .adaptive_quantization(false)
            .background_detection(false)
            .skip_frames(false)
            .intra_frame_period(IntraFramePeriod::from_num_frames((fps * 2.0).round() as u32));
        let encoder = Encoder::with_api_config(api, config)
            .map_err(|e| format!("The codec wouldn't start ({e})."))?;
        let file =
            File::create(out).map_err(|e| format!("Couldn't create {} ({e}).", out.display()))?;
        Ok(Mp4Encoder {
            encoder,
            file: Some(BufWriter::new(file)),
            writer: None,
            size: [w, h],
            timescale: (fps * TICKS_PER_FRAME as f32).round() as u32,
            frames: 0,
        })
    }

    /// Add the next frame.
    pub fn push(&mut self, yuv: &YUVBuffer) -> Result<(), String> {
        let stream = self
            .encoder
            .encode(yuv)
            .map_err(|e| e.to_string())?
            .to_vec();
        let (mut sps, mut pps, mut sample, mut key) = (None, None, Vec::new(), false);
        for nal in split_annex_b(&stream) {
            match nal[0] & 0x1f {
                NAL_SPS => sps = Some(nal.to_vec()),
                NAL_PPS => pps = Some(nal.to_vec()),
                t => {
                    key |= t == NAL_IDR;
                    sample.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                    sample.extend_from_slice(nal);
                }
            }
        }
        if self.writer.is_none() {
            let (Some(sps), Some(pps), Some(file)) = (sps, pps, self.file.take()) else {
                return Err("The codec didn't start the video properly.".into());
            };
            let config = Mp4Config {
                major_brand: FourCC::from(*b"isom"),
                minor_version: 512,
                compatible_brands: [b"isom", b"iso2", b"avc1", b"mp41"]
                    .iter()
                    .map(|b| FourCC::from(**b))
                    .collect(),
                timescale: 1000,
            };
            let mut wr = Mp4Writer::write_start(file, &config)
                .map_err(|e| format!("Couldn't start the movie file ({e})."))?;
            let [w, h] = self.size;
            wr.add_track(&TrackConfig {
                track_type: TrackType::Video,
                timescale: self.timescale,
                language: "und".into(),
                media_conf: MediaConfig::AvcConfig(AvcConfig {
                    width: w as u16,
                    height: h as u16,
                    seq_param_set: sps,
                    pic_param_set: pps,
                }),
            })
            .map_err(|e| format!("Couldn't add the video track ({e})."))?;
            self.writer = Some(wr);
        }
        if !sample.is_empty() {
            let s = Mp4Sample {
                start_time: self.frames * u64::from(TICKS_PER_FRAME),
                duration: TICKS_PER_FRAME,
                rendering_offset: 0,
                is_sync: key,
                bytes: sample.into(),
            };
            if let Some(wr) = self.writer.as_mut() {
                wr.write_sample(1, &s)
                    .map_err(|e| format!("Couldn't write a frame ({e})."))?;
            }
        }
        self.frames += 1;
        Ok(())
    }

    /// Close the movie file.
    pub fn finish(self) -> Result<(), String> {
        let Some(mut wr) = self.writer else {
            return Ok(());
        };
        wr.write_end()
            .map_err(|e| format!("Couldn't finish the movie file ({e})."))?;
        let file = wr
            .into_writer()
            .into_inner()
            .map_err(|e| format!("Couldn't finish the movie file ({}).", e.error()))?;
        file.sync_all()
            .map_err(|e| format!("Couldn't finish the movie file ({e})."))
    }
}

#[cfg(test)]
mod tests {
    use super::split_annex_b;

    #[test]
    fn splits_three_and_four_byte_start_codes() {
        let s = [
            0, 0, 0, 1, 0x67, 9, 9, 0, 0, 1, 0x68, 8, 0, 0, 0, 1, 0x65, 7, 7,
        ];
        let units = split_annex_b(&s);
        assert_eq!(
            units,
            vec![&[0x67, 9, 9][..], &[0x68, 8][..], &[0x65, 7, 7][..]]
        );
    }
}
