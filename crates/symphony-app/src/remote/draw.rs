//! Drawing from another device (docs/plans/remote-workspace.md, tablet
//! drawing): a tablet, phone or another computer shows the current frame
//! and draws on it with its pen, finger or mouse.
//!
//! - **Picture**: the frame is rendered off the interface thread whenever
//!   the scene, the frame or the art layer changes, as a JPEG, and sent to
//!   devices that show the Draw panel. The device draws its own stroke at
//!   once under the pen, so the network never shows there; the real
//!   stroke replaces it when the next picture arrives.
//! - **Strokes**: the device sends its samples in scene units, a few at a
//!   time. They go through the same steps as a pen on this computer
//!   (pressure curve, smoothing and stabilization, thickness stencil,
//!   stroke detail) and land as one undo step, on the selected layer at
//!   the current frame. Brush, Pencil, Eraser and Paint work; any other
//!   tool draws with the Brush.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use serde_json::{json, Value};
use symphony_core::id::Id;
use symphony_core::math::Affine;
use symphony_core::stroke::{Pen, Point, Stroke, StrokeKind};
use symphony_vector::Smoother;

use crate::keymap::Action;
use crate::search::Command;
use crate::session::{Session, Stencil, Tool};

/// The longest side of the picture sent, in pixels: sharp on a tablet,
/// small enough to arrive quickly over Wi-Fi.
pub const PICTURE: u32 = 1600;

/// The stage's paper, under the artwork (theme STAGE).
const PAPER: [u8; 3] = [212, 213, 215];

/// The current frame as a picture for devices, made in the background.
#[derive(Default)]
pub struct Feed {
    /// The newest picture: what it shows (`key`), the history revision
    /// it was made at, and the JPEG, base64.
    pub shown: Option<(u64, u64, Arc<String>)>,
    job: Option<(u64, u64, Receiver<Option<String>>)>,
}

/// What the picture depends on: the scene and its changes, the frame and
/// whether sketches show at full strength.
pub fn scene_key(s: &Session) -> u64 {
    let text = format!(
        "{}:{}:{}:{}",
        s.key,
        s.history.revision(),
        s.frame,
        s.sketch_opacity()
    );
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Feed {
    /// Take a finished picture, and start the next one if the scene moved
    /// on. One render at a time; `wake` repaints when it's ready.
    pub fn update(&mut self, s: &Session, wake: &Arc<dyn Fn() + Send + Sync>) {
        if let Some((key, rev, rx)) = &self.job {
            match rx.try_recv() {
                Ok(picture) => {
                    if let Some(p) = picture {
                        self.shown = Some((*key, *rev, Arc::new(p)));
                    }
                    self.job = None;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.job = None,
            }
        }
        let key = scene_key(s);
        if self.shown.as_ref().is_some_and(|(k, ..)| *k == key) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let doc = s.doc.clone();
        let (frame, sketch) = (s.frame, s.sketch_opacity());
        let wake = wake.clone();
        std::thread::spawn(move || {
            let _ = tx.send(picture(&doc, frame, sketch));
            wake();
        });
        self.job = Some((key, s.history.revision(), rx));
    }
}

/// Render `frame` on the paper and encode it as a base64 JPEG.
fn picture(doc: &symphony_core::doc::Scene, frame: u32, sketch: f32) -> Option<String> {
    let (w, h) = (doc.settings.width.max(1), doc.settings.height.max(1));
    let k = (PICTURE as f32 / w.max(h) as f32).min(1.0);
    let size = |v: u32| ((v as f32 * k).round() as u32).max(1);
    let img = symphony_render::render_frame_with(doc, frame, size(w), size(h), Some(sketch))?;
    let mut rgb = image::RgbImage::new(img.width(), img.height());
    for (out, px) in rgb.pixels_mut().zip(img.pixels()) {
        let a = u16::from(px[3]);
        for c in 0..3 {
            // Straight colour over the paper.
            out[c] = ((u16::from(px[c]) * a + u16::from(PAPER[c]) * (255 - a) + 127) / 255) as u8;
        }
    }
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
        .encode_image(&rgb)
        .ok()?;
    Some(super::seal::to_url(&bytes))
}

/// The Draw panel's state, without the picture: the stage's size, where
/// strokes go, and the tool.
pub fn state(s: &Session) -> Value {
    let layer = s.selected;
    let tool = match s.tool {
        Tool::Pencil => "pencil",
        Tool::Eraser => "eraser",
        Tool::Paint => "paint",
        _ => "brush",
    };
    let settings = match s.tool {
        Tool::Pencil => s.pencil,
        _ => s.brush,
    };
    let size = if s.tool == Tool::Eraser {
        s.eraser.max_width
    } else {
        settings.max_width
    };
    let colour = s.doc.palette.get(s.swatch).map_or([0, 0, 0, 255], |sw| {
        [sw.rgb[0], sw.rgb[1], sw.rgb[2], sw.opacity]
    });
    json!({
        "w": s.doc.settings.width,
        "h": s.doc.settings.height,
        "frame": s.frame,
        "length": s.length(),
        "layer": s.layer_name(layer),
        "locked": s.doc.column(layer).is_some_and(|c| c.locked),
        "empty": s.doc.exposed(layer, s.frame).is_none(),
        "tool": tool,
        "size": size,
        "colour": colour,
        "rev": s.history.revision(),
        "undo": s.history.undo_name(),
        "redo": s.history.redo_name(),
    })
}

/// A stroke or an erase in progress from a device.
#[derive(Default)]
pub struct DevicePen {
    active: Option<Active>,
    erasing: Option<Erasing>,
}

struct Active {
    layer: usize,
    frame: u32,
    to_local: Affine,
    smoother: Smoother,
    min_step: f32,
    stroke: Stroke,
    stencil: Option<Stencil>,
}

struct Erasing {
    targets: Vec<(Id, Affine)>,
    last: Option<symphony_vector::cut::Disc>,
    unit: f32,
}

/// One sample from a device: scene position, pressure 0 to 1, tilt.
#[derive(Clone, Copy)]
struct Sample {
    x: f32,
    y: f32,
    pressure: f32,
    tilt: [f32; 2],
}

fn samples(action: &Value) -> Vec<Sample> {
    let Some(list) = action.get("pts").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|p| {
            let n = |i: usize| p.get(i).and_then(Value::as_f64).map(|v| v as f32);
            let s = Sample {
                x: n(0)?,
                y: n(1)?,
                pressure: n(2).unwrap_or(1.0).clamp(0.0, 1.0),
                tilt: [n(3).unwrap_or(0.0), n(4).unwrap_or(0.0)],
            };
            (s.x.is_finite() && s.y.is_finite()).then_some(s)
        })
        .take(512)
        .collect()
}

fn scale_of(m: Affine) -> f32 {
    (m.a * m.d - m.b * m.c).abs().sqrt()
}

impl DevicePen {
    /// A device's action in the Draw panel. Strokes and erasing happen
    /// here; undo, redo, frames and tools come back as the desktop's own
    /// commands.
    pub fn act(&mut self, s: &mut Session, action: &Value) -> Option<Command> {
        let t = action.get("t")?.as_str()?;
        let simple = |a: Action| Some(Command::Action(a));
        match t {
            "undo" => return simple(Action::Undo),
            "redo" => return simple(Action::Redo),
            "previous" => return simple(Action::PrevFrame),
            "next" => return simple(Action::NextFrame),
            "tool" => {
                return simple(match action.get("tool")?.as_str()? {
                    "brush" => Action::ToolBrush,
                    "pencil" => Action::ToolPencil,
                    "eraser" => Action::ToolEraser,
                    "paint" => Action::ToolPaint,
                    _ => return None,
                })
            }
            _ => {}
        }
        // Scene units per point on the device's screen, for sizes that
        // follow the zoom and for the smoothing step.
        let px = action
            .get("px")
            .and_then(Value::as_f64)
            .map_or(1.0, |v| v as f32)
            .clamp(0.01, 100.0);
        let points = samples(action);
        match t {
            "down" => {
                self.cancel(s);
                let first = *points.first()?;
                let eraser = action.get("eraser").and_then(Value::as_bool) == Some(true);
                self.down(s, first, px, eraser);
                for p in &points[1..] {
                    self.moved(s, *p);
                }
            }
            "move" => {
                for p in points {
                    self.moved(s, p);
                }
            }
            "up" => {
                for p in &points {
                    self.moved(s, *p);
                }
                self.up(s);
            }
            "cancel" => self.cancel(s),
            _ => {}
        }
        None
    }

    fn down(&mut self, s: &mut Session, at: Sample, px: f32, eraser: bool) {
        let (layer, frame) = (s.selected, s.frame);
        if s.doc.column(layer).is_some_and(|c| c.locked) {
            return;
        }
        let Some(node) = s.doc.layers.get(layer).map(|l| l.node) else {
            return;
        };
        let Ok(world) = s.doc.graph.world_transform(node, frame) else {
            return;
        };
        let Some(to_local) = world.inverse() else {
            return;
        };
        let unit = if s.size_follows_zoom { px } else { 1.0 };
        let local_px = px / scale_of(world).max(1e-6);
        let (lx, ly) = to_local.apply(at.x, at.y);
        if eraser || s.tool == Tool::Eraser {
            let drawings: Vec<Id> = if s.erase_all_frames {
                s.element_drawings(layer).into_iter().map(|d| d.0).collect()
            } else {
                s.doc.exposed(layer, frame).into_iter().collect()
            };
            self.erasing = Some(Erasing {
                targets: drawings.into_iter().map(|d| (d, to_local)).collect(),
                last: None,
                unit,
            });
            self.erase(s, at);
            return;
        }
        if s.tool == Tool::Paint {
            s.paint_at(layer, frame, lx, ly, local_px);
            return;
        }
        let pencil = s.tool == Tool::Pencil;
        let settings = if pencil { s.pencil } else { s.brush };
        let kind = if pencil {
            StrokeKind::Pencil
        } else {
            StrokeKind::Brush
        };
        if let (Some(tex), StrokeKind::Brush) = (settings.texture, kind) {
            for k in [tex.tip, tex.grain].into_iter().flatten() {
                crate::brush_import::ensure_texture(&mut s.doc, k);
            }
        }
        let p = point(lx, ly, at, s.pressure_gamma);
        let mut smoother = Smoother::new(settings.smoothing)
            .with_stabilization(settings.stabilization.radius() * local_px)
            .with_corner_preservation(settings.preserve_corners);
        let first = smoother.push(p, 0.0).unwrap_or(p);
        let k = unit / scale_of(world).max(1e-6);
        self.active = Some(Active {
            layer,
            frame,
            to_local,
            smoother,
            min_step: 0.5 * local_px,
            stroke: Stroke {
                id: s.doc.ids.fresh(),
                kind,
                art: s.art,
                swatch: s.swatch,
                min_width: settings.min_width * k,
                max_width: settings.max_width * k,
                points: vec![first],
                tips: settings.tips,
                texture: settings.texture.filter(|_| kind == StrokeKind::Brush),
                shape: Vec::new(),
            },
            stencil: settings.stencil,
        });
    }

    fn moved(&mut self, s: &mut Session, at: Sample) {
        if self.erasing.is_some() {
            self.erase(s, at);
            return;
        }
        let gamma = s.pressure_gamma;
        if let Some(a) = self.active.as_mut() {
            let (x, y) = a.to_local.apply(at.x, at.y);
            if let Some(p) = a.smoother.push(point(x, y, at, gamma), a.min_step) {
                a.stroke.points.push(p);
            }
        }
    }

    fn up(&mut self, s: &mut Session) {
        if self.erasing.take().is_some() {
            s.end_gesture();
        }
        let Some(mut a) = self.active.take() else {
            return;
        };
        if let Some(p) = a.smoother.finish() {
            a.stroke.points.push(p);
        }
        if let Some(st) = &a.stencil {
            crate::session::apply_stencil(&mut a.stroke.points, st);
        }
        let tolerance_px = (1.0 - s.stroke_detail).clamp(0.0, 0.9) * 3.0;
        let span = a.stroke.max_width - a.stroke.min_width;
        a.stroke.points = symphony_vector::curve::simplify(
            &a.stroke.points,
            tolerance_px * a.min_step * 2.0,
            span,
        );
        if a.stroke.points.is_empty() {
            return;
        }
        if crate::views::camera::pixel_stroke(s, &a.stroke) {
            s.paint_stroke(a.layer, a.frame, a.stroke);
        } else {
            s.commit_stroke(a.layer, a.frame, a.stroke);
        }
    }

    /// Drop a stroke in progress (a second finger landed: it was a
    /// gesture, not a stroke). An erase so far is kept, as one step.
    fn cancel(&mut self, s: &mut Session) {
        self.active = None;
        if self.erasing.take().is_some() {
            s.end_gesture();
        }
    }

    /// Erase from the last stamp to `at`, discs along the way.
    fn erase(&mut self, s: &mut Session, at: Sample) {
        let Some(e) = self.erasing.as_mut() else {
            return;
        };
        let radius = (s.eraser.width_at_pressure(symphony_vector::pressure_curve(
            at.pressure,
            s.pressure_gamma,
        )) * 0.5
            * e.unit)
            .max(0.01);
        let here = ([at.x, at.y], radius);
        let mut discs = Vec::new();
        if let Some((p, r)) = e.last {
            let len = (at.x - p[0]).hypot(at.y - p[1]);
            let step = (radius.min(r) * 0.5).max(0.01);
            let n = ((len / step).ceil() as usize).min(2000);
            for i in 0..n {
                let t = i as f32 / n as f32;
                discs.push((
                    [p[0] + (at.x - p[0]) * t, p[1] + (at.y - p[1]) * t],
                    r + (radius - r) * t,
                ));
            }
        }
        discs.push(here);
        e.last = Some(here);
        for (d, to_local) in e.targets.clone() {
            let k = scale_of(to_local);
            let local: Vec<symphony_vector::cut::Disc> = discs
                .iter()
                .map(|(c, r)| {
                    let (x, y) = to_local.apply(c[0], c[1]);
                    ([x, y], r * k)
                })
                .collect();
            s.erase(d, &local);
        }
    }
}

fn point(x: f32, y: f32, at: Sample, gamma: f32) -> Point {
    Point {
        x,
        y,
        pressure: symphony_vector::pressure_curve(at.pressure, gamma),
        width_offset: 0.0,
        pen: Pen::from_tilt(at.tilt[0], at.tilt[1], 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(pen: &mut DevicePen, s: &mut Session, v: Value) -> Option<Command> {
        pen.act(s, &v)
    }

    /// A stroke from a device lands on the selected layer as one undo
    /// step, where the samples say in the scene.
    #[test]
    fn a_device_stroke_lands_in_the_drawing() {
        let mut s = Session::new_scene();
        s.tool = Tool::Brush;
        let mut pen = DevicePen::default();
        let before = s.history.undo_len();
        act(
            &mut pen,
            &mut s,
            json!({"t":"down","px":1.0,"pts":[[-100.0,0.0,0.5,0.0,0.0]]}),
        );
        for i in 1..20 {
            let x = -100.0 + i as f64 * 10.0;
            act(
                &mut pen,
                &mut s,
                json!({"t":"move","px":1.0,"pts":[[x, i as f64 * 2.0, 0.6]]}),
            );
        }
        act(
            &mut pen,
            &mut s,
            json!({"t":"up","px":1.0,"pts":[[100.0,40.0,0.6]]}),
        );
        assert_eq!(s.history.undo_len(), before + 1);
        let d = s.doc.exposed(s.selected, s.frame).expect("a drawing");
        let stroke = s.doc.drawings[&d].strokes.last().expect("a stroke").clone();
        assert!(stroke.points.len() >= 2);
        // Back in the scene, the stroke starts where the device's did.
        let node = s.doc.layers[s.selected].node;
        let world = s.doc.graph.world_transform(node, s.frame).unwrap();
        let (x, y) = world.apply(stroke.points[0].x, stroke.points[0].y);
        assert!((x + 100.0).abs() < 2.0 && y.abs() < 2.0, "{x}, {y}");
    }

    #[test]
    fn a_cancelled_stroke_leaves_nothing() {
        let mut s = Session::new_scene();
        s.tool = Tool::Brush;
        let mut pen = DevicePen::default();
        let before = s.history.undo_len();
        act(&mut pen, &mut s, json!({"t":"down","pts":[[0.0,0.0,1.0]]}));
        act(&mut pen, &mut s, json!({"t":"move","pts":[[50.0,0.0,1.0]]}));
        act(&mut pen, &mut s, json!({"t":"cancel"}));
        act(&mut pen, &mut s, json!({"t":"up","pts":[]}));
        assert_eq!(s.history.undo_len(), before);
    }

    #[test]
    fn undo_frames_and_tools_are_the_desktops_commands() {
        let mut s = Session::new_scene();
        let mut pen = DevicePen::default();
        assert_eq!(
            act(&mut pen, &mut s, json!({"t":"undo"})),
            Some(Command::Action(Action::Undo))
        );
        assert_eq!(
            act(&mut pen, &mut s, json!({"t":"tool","tool":"eraser"})),
            Some(Command::Action(Action::ToolEraser))
        );
        assert_eq!(
            act(&mut pen, &mut s, json!({"t":"tool","tool":"nope"})),
            None
        );
    }

    #[test]
    fn the_picture_follows_the_scene() {
        let mut s = Session::new_scene();
        let a = scene_key(&s);
        s.frame += 1;
        let b = scene_key(&s);
        assert_ne!(a, b);
        s.frame -= 1;
        assert_eq!(scene_key(&s), a);
        let pic = picture(&s.doc, 1, 0.5).expect("renders");
        assert!(super::super::seal::from_url(&pic).is_some_and(|b| b.starts_with(&[0xff, 0xd8])));
    }
}
