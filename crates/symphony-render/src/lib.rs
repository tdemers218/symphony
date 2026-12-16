//! CPU rendering (ENGINEERING E10.2): a scene frame becomes an RGBA image.
//! Camera, export, and render tests share this graph and projection.
//!
//! Export runs on a background thread with progress and cancel (E5.2).

mod blurs;
mod camera;
pub mod checkpoint;
pub mod code;
mod distort;
mod effects;
mod filters;
mod height;
pub mod movie;
mod noise;
pub mod paint;
mod stylize;
pub mod timelapse;

pub use tiny_skia::Pixmap;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use height::{assist_generation, assist_pending, wait_for_assist};
use image::RgbaImage;
use symphony_core::doc::Scene;
use symphony_core::graph::{BlurMode, Effect, RenderCommand, RenderItem};
use symphony_core::id::Id;
use symphony_core::math::Affine;
use symphony_core::stroke::{ArtLayer, StrokeKind};
use symphony_vector::tessellate;
use tiny_skia::{FillRule, Paint, PathBuilder, PixmapPaint, Transform};

/// Render `frame` at `width` x `height` pixels (the scene's aspect is
/// kept; the stage fills the image). Background is white paper.
pub fn render_frame(scene: &Scene, frame: u32, width: u32, height: u32) -> Option<RgbaImage> {
    render_frame_with(scene, frame, width, height, None)
}

/// [`render_frame`], with the Sketch art layer drawn at `sketch` opacity
/// (None leaves sketches out, as exports do by default).
pub fn render_frame_with(
    scene: &Scene,
    frame: u32,
    width: u32,
    height: u32,
    sketch: Option<f32>,
) -> Option<RgbaImage> {
    let mut pixmap = render_display(scene, frame, width, height, true, None, sketch)?;
    paint_bars(&mut pixmap, &scene.settings);
    RgbaImage::from_raw(pixmap.width(), pixmap.height(), pixmap.take())
}

/// Temporary drawing-space transform for the Select tool's live preview.
#[derive(Clone, Copy)]
pub struct StrokePreview<'a> {
    pub drawing: Id,
    pub strokes: &'a [Id],
    pub transform: Affine,
}

/// One drawing's artwork fitted into a `side` x `side` square with a small
/// margin, on transparent paper (premultiplied RGBA), for thumbnails such
/// as the Node view's hover preview. None when the drawing is empty.
pub fn render_drawing_thumbnail(
    scene: &Scene,
    node: symphony_core::graph::NodeId,
    column: symphony_core::id::Id,
    drawing: symphony_core::id::Id,
    frame: u32,
    side: u32,
) -> Option<Pixmap> {
    render_drawing_thumbnails(scene, &[(node, column, drawing)], frame, side)
}

/// Fit several drawings to the same bounds, composited in layer order.
pub fn render_drawing_thumbnails(
    scene: &Scene,
    drawings: &[(symphony_core::graph::NodeId, Id, Id)],
    frame: u32,
    side: u32,
) -> Option<Pixmap> {
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for (_, _, drawing) in drawings {
        let Some(d) = scene.drawings.get(drawing) else {
            continue;
        };
        if let Some(image) = d.image {
            let [x, y, width, height] = image.rect;
            lo = [lo[0].min(x), lo[1].min(y)];
            hi = [hi[0].max(x + width), hi[1].max(y + height)];
        }
        for st in &d.strokes {
            if let Some((a, b)) = symphony_vector::bounds(st) {
                lo = [lo[0].min(a[0]), lo[1].min(a[1])];
                hi = [hi[0].max(b[0]), hi[1].max(b[1])];
            }
        }
        for fill in &d.fills {
            for c in &fill.contours {
                for p in c {
                    lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                    hi = [hi[0].max(p[0]), hi[1].max(p[1])];
                }
            }
        }
    }
    if !(lo[0] < hi[0] || lo[1] < hi[1]) {
        return None;
    }
    let side = side.clamp(8, 1024);
    let mut pix = Pixmap::new(side, side)?;
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0);
    let k = side as f32 * 0.86 / span;
    let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let fit = Affine::translate(side as f32 / 2.0, side as f32 / 2.0)
        .compose(Affine::scale(k, k))
        .compose(Affine::translate(-centre[0], -centre[1]));
    // paint_drawing applies the camera's projection; cancel it so the
    // drawing is shown as drawn.
    let project = scene.project_plane(frame, 0.0)?;
    let view = fit.compose(project.inverse()?);
    for &(node, column, drawing) in drawings.iter().rev() {
        let item = RenderItem {
            node,
            column,
            drawing,
            transform: Affine::IDENTITY,
            image_transform: None,
            depth: 0.0,
            matte_pass: false,
            warp: None,
        };
        paint_drawing(&mut pix, scene, frame, view, item, None, None);
    }
    Some(pix)
}

/// Render the Display graph as a premultiplied RGBA stage with transparent paper.
pub fn render_camera(
    scene: &Scene,
    frame: u32,
    width: u32,
    height: u32,
    preview: Option<StrokePreview<'_>>,
) -> Option<Pixmap> {
    render_camera_with(scene, frame, width, height, preview, None)
}

/// [`render_camera`], with the Sketch art layer at `sketch` opacity.
pub fn render_camera_with(
    scene: &Scene,
    frame: u32,
    width: u32,
    height: u32,
    preview: Option<StrokePreview<'_>>,
    sketch: Option<f32>,
) -> Option<Pixmap> {
    let mut pix = render_display(scene, frame, width, height, false, preview, sketch)?;
    paint_bars(&mut pix, &scene.settings);
    Some(pix)
}

/// The camera frame's black bars, over everything: the frame minus the
/// (rounded) picture opening, filled black.
pub fn paint_bars(pix: &mut Pixmap, settings: &symphony_core::doc::Settings) {
    let (sw, sh) = (settings.width.max(1) as f32, settings.height.max(1) as f32);
    let Some(outline) = settings.bars.outline(sw, sh) else {
        return;
    };
    let k = pix.width() as f32 / sw;
    let (cx, cy) = (pix.width() as f32 / 2.0, pix.height() as f32 / 2.0);
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_rect(
        tiny_skia::Rect::from_xywh(0.0, 0.0, pix.width() as f32, pix.height() as f32).unwrap(),
    );
    for (i, p) in outline.iter().enumerate() {
        let (x, y) = (cx + p[0] * k, cy + p[1] * k);
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(tiny_skia::Color::BLACK);
        paint.anti_alias = true;
        pix.fill_path(
            &path,
            &paint,
            tiny_skia::FillRule::EvenOdd,
            tiny_skia::Transform::identity(),
            None,
        );
    }
}

fn render_display(
    scene: &Scene,
    frame: u32,
    width: u32,
    height: u32,
    white_paper: bool,
    preview: Option<StrokePreview<'_>>,
    sketch: Option<f32>,
) -> Option<Pixmap> {
    let (width, height) = (width.max(1), height.max(1));
    let mut paper = Pixmap::new(width, height)?;
    // The camera's light and look work on the whole picture, paper too.
    if white_paper || scene.camera.post() {
        paper.fill(tiny_skia::Color::WHITE);
    }
    let k = width as f32 / scene.settings.width.max(1) as f32 * scene.camera_scale(frame);
    // Scene units have their origin at the stage centre, y down.
    let view =
        Affine::translate(width as f32 / 2.0, height as f32 / 2.0).compose(Affine::scale(k, k));
    let commands = scene
        .graph
        .render_commands(scene.display, &scene.xsheet, frame)
        .unwrap_or_default();
    let focus = DepthBlur::new(scene, frame, &commands, width);
    // Artwork out of focus waits here, with its blur, until something else
    // comes: neighbours that blur alike blur once, together.
    let mut blurred: Option<(Pixmap, f32)> = None;
    let mut layers = vec![paper];
    for command in commands {
        let radius = match (&command, &focus) {
            (RenderCommand::Drawing(item), Some(focus)) => focus.radius(scene, frame, item.depth),
            _ => 0.0,
        };
        if let Some((_, r)) = &blurred {
            if (r - radius).abs() >= 0.5 || !matches!(command, RenderCommand::Drawing(_)) {
                let (image, r) = blurred.take()?;
                focus.as_ref()?.land(layers.last_mut()?, image, r);
            }
        }
        let current = layers.last_mut()?;
        match command {
            RenderCommand::Drawing(item) if radius >= 0.5 => {
                let (image, _) = match &mut blurred {
                    Some(pending) => pending,
                    None => blurred.insert((Pixmap::new(width, height)?, radius)),
                };
                paint_drawing(image, scene, frame, view, item, preview, sketch)
            }
            RenderCommand::Drawing(item) => {
                paint_drawing(current, scene, frame, view, item, preview, sketch)
            }
            RenderCommand::Gradient(gradient) => effects::gradient(current, gradient),
            RenderCommand::BeginEffect => {
                // Bound temporary raster storage, including blur scratch space.
                let bytes = current.data().len().checked_mul(layers.len() + 2)?;
                if bytes > 512 * 1024 * 1024 {
                    return None;
                }
                layers.push(Pixmap::new(width, height)?);
            }
            RenderCommand::EndMask { inverted } => {
                let matte = layers.pop()?;
                let mut image = layers.pop()?;
                effects::mask(&mut image, &matte, inverted);
                layers.last_mut()?.draw_pixmap(
                    0,
                    0,
                    image.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            RenderCommand::EndFilter { filter, matte } => {
                let matte = match matte {
                    Some(inverted) => Some((layers.pop()?, inverted)),
                    None => None,
                };
                let mut image = layers.pop()?;
                match (filter, matte) {
                    // Refract bends through its matte, and a custom
                    // Height Map reads it, instead of being limited by it.
                    (f, Some((matte, inverted))) if f.reads_matte() => {
                        filters::apply_reading(&mut image, f, (&matte, inverted), k)
                    }
                    (_, Some((matte, inverted))) => {
                        let mut filtered = image.clone();
                        filters::apply(&mut filtered, filter, k);
                        filters::mix(&mut image, &filtered, &matte, inverted);
                    }
                    (_, None) => filters::apply(&mut image, filter, k),
                }
                match filters::landing(filter) {
                    Some(mode) => effects::blend(layers.last_mut()?, &image, mode, 1.0),
                    None => layers.last_mut()?.draw_pixmap(
                        0,
                        0,
                        image.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    ),
                }
            }
            RenderCommand::EndCode { code, frame, more } => {
                // Pushed in port order, so they come off last first.
                let mut pics: [Option<Pixmap>; 3] = Default::default();
                for (slot, on) in pics.iter_mut().zip(more).rev() {
                    if on {
                        *slot = Some(layers.pop()?);
                    }
                }
                let image = layers.pop()?;
                let out = code::run(
                    &code,
                    &image,
                    [pics[0].as_ref(), pics[1].as_ref(), pics[2].as_ref()],
                    frame,
                    scene.settings.fps,
                    k,
                )
                .unwrap_or(image);
                layers.last_mut()?.draw_pixmap(
                    0,
                    0,
                    out.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            RenderCommand::EndTrail { samples, falloff } => {
                let mut trail = Vec::with_capacity(usize::from(samples));
                for _ in 0..samples {
                    trail.push(layers.pop()?);
                }
                // Popped oldest first; the blend wants newest first.
                trail.reverse();
                if let Some(image) = blurs::trail(&trail, falloff) {
                    layers.last_mut()?.draw_pixmap(
                        0,
                        0,
                        image.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    );
                }
            }
            RenderCommand::EndBlur {
                radius,
                mode,
                matte,
            } => {
                let matte = if matte { Some(layers.pop()?) } else { None };
                let mut image = layers.pop()?;
                match (mode, &matte) {
                    (
                        BlurMode::Variable {
                            black_radius,
                            keep_inside,
                        },
                        Some(matte),
                    ) => blurs::variable(&mut image, matte, black_radius, radius, keep_inside, k),
                    (_, Some(matte)) => {
                        // A matte limits where the blur shows, as on
                        // Harmony's blur nodes.
                        let mut blurred = image.clone();
                        effects::blur(&mut blurred, radius, mode, k);
                        filters::mix(&mut image, &blurred, matte, false);
                    }
                    (_, None) => effects::blur(&mut image, radius, mode, k),
                }
                layers.last_mut()?.draw_pixmap(
                    0,
                    0,
                    image.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            RenderCommand::EndEffect(Effect::Blend { mode, amount }) => {
                let image = layers.pop()?;
                effects::blend(layers.last_mut()?, &image, mode, amount);
            }
            RenderCommand::EndEffect(effect) => {
                let mut image = layers.pop()?;
                if let Effect::Texture {
                    pattern: symphony_core::graph::Surface::Image(key),
                    ..
                } = effect
                {
                    effects::apply_with_texture(&mut image, effect, k, scene.textures.get(&key));
                } else {
                    effects::apply(&mut image, effect, k);
                }
                layers.last_mut()?.draw_pixmap(
                    0,
                    0,
                    image.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
    }
    if let (Some((image, r)), Some(focus)) = (blurred, &focus) {
        focus.land(layers.last_mut()?, image, r);
    }
    let mut picture = layers.pop()?;
    camera::apply(
        &mut picture,
        &scene.camera,
        frame,
        width as f32 / scene.settings.width.max(1) as f32,
    );
    Some(picture)
}

/// The Camera's depth of field for one frame: which depth is in focus and
/// how much the rest blurs (symphony_core::camera::DepthOfField).
struct DepthBlur<'a> {
    dof: &'a symphony_core::camera::DepthOfField,
    /// The focused plane's distance from the camera.
    focus: f32,
    zoom: f32,
    width: f32,
    /// An anamorphic lens: blur this much taller than wide.
    squeeze: f32,
}

impl<'a> DepthBlur<'a> {
    fn new(scene: &'a Scene, frame: u32, commands: &[RenderCommand], width: u32) -> Option<Self> {
        let dof = &scene.camera.focus;
        if !dof.on {
            return None;
        }
        let depth = dof.focus_depth(frame, |node| {
            commands.iter().find_map(|c| match c {
                RenderCommand::Drawing(item) if item.node == node => Some(item.depth),
                _ => None,
            })
        });
        Some(DepthBlur {
            dof,
            focus: scene.distance_to_plane(frame, depth),
            zoom: scene.camera_scale(frame),
            width: width as f32,
            squeeze: scene.camera.lens.squeeze(),
        })
    }

    /// The blur radius, in output pixels, for artwork at `depth`.
    fn radius(&self, scene: &Scene, frame: u32, depth: f32) -> f32 {
        let distance = scene.distance_to_plane(frame, depth);
        self.dof.blur(frame, distance, self.focus, self.zoom) * self.width
    }

    /// Blur `image` by `radius` and lay it over `onto`.
    fn land(&self, onto: &mut Pixmap, image: Pixmap, radius: f32) {
        let blur = |image: &mut Pixmap| match self.dof.bokeh {
            Some(lens) => blurs::bokeh(image, radius, lens, 1.0),
            None => effects::blur(image, radius, BlurMode::Gaussian, 1.0),
        };
        let smooth = PixmapPaint {
            quality: tiny_skia::FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        if self.squeeze > 1.01 {
            // Stretch wide, blur round, squeeze back: oval blur and bokeh,
            // taller than wide, as an anamorphic lens makes.
            let wide_w = (image.width() as f32 * self.squeeze).ceil() as u32;
            let Some(mut wide) = Pixmap::new(wide_w, image.height()) else {
                return;
            };
            wide.draw_pixmap(
                0,
                0,
                image.as_ref(),
                &smooth,
                Transform::from_scale(self.squeeze, 1.0),
                None,
            );
            blur(&mut wide);
            onto.draw_pixmap(
                0,
                0,
                wide.as_ref(),
                &smooth,
                Transform::from_scale(1.0 / self.squeeze, 1.0),
                None,
            );
            return;
        }
        let mut image = image;
        blur(&mut image);
        onto.draw_pixmap(
            0,
            0,
            image.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
}

/// Decoded imported images, by file, shared by every render (premultiplied,
/// ready to draw). Kept to a memory budget; least recently used go first.
static IMAGES: std::sync::Mutex<Vec<(std::path::PathBuf, std::sync::Arc<Pixmap>)>> =
    std::sync::Mutex::new(Vec::new());
const IMAGE_BUDGET: usize = 768 * 1024 * 1024;

/// Keep already-decoded pixels for the file at `path` (a paint tile just
/// written), so the next draw doesn't read it back.
pub(crate) fn remember_image(path: std::path::PathBuf, pix: std::sync::Arc<Pixmap>) {
    if let Ok(mut cache) = IMAGES.lock() {
        cache.retain(|(p, _)| *p != path);
        cache.push((path, pix));
        let mut total: usize = cache.iter().map(|(_, p)| p.data().len()).sum();
        while total > IMAGE_BUDGET && cache.len() > 1 {
            total -= cache.remove(0).1.data().len();
        }
    }
}

/// An imported image, decoded once (premultiplied RGBA).
pub fn decoded_image(scene: &Scene, key: u64) -> Option<std::sync::Arc<Pixmap>> {
    // Paint tiles whose file isn't written yet.
    if let Some(pix) = paint::held(key) {
        return Some(pix);
    }
    let path = scene.media_path(key)?;
    if let Ok(mut cache) = IMAGES.lock() {
        if let Some(i) = cache.iter().position(|(p, _)| *p == path) {
            let hit = cache.remove(i);
            let pix = hit.1.clone();
            cache.push(hit);
            return Some(pix);
        }
    }
    let rgba = image::open(&path).ok()?.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let mut pix = Pixmap::new(w, h)?;
    for (dst, src) in pix.pixels_mut().iter_mut().zip(rgba.pixels()) {
        let [r, g, b, a] = src.0;
        *dst = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    let pix = std::sync::Arc::new(pix);
    if let Ok(mut cache) = IMAGES.lock() {
        cache.push((path, pix.clone()));
        let mut total: usize = cache.iter().map(|(_, p)| p.data().len()).sum();
        while total > IMAGE_BUDGET && cache.len() > 1 {
            total -= cache.remove(0).1.data().len();
        }
    }
    Some(pix)
}

fn paint_image(
    pix: &mut Pixmap,
    scene: &Scene,
    img: symphony_core::stroke::PlacedImage,
    m: Affine,
    sharp: bool,
) {
    let Some(src) = decoded_image(scene, img.media) else {
        return;
    };
    let [x, y, w, h] = img.rect;
    let (sx, sy) = (
        w / src.width().max(1) as f32,
        h / src.height().max(1) as f32,
    );
    let place = m
        .compose(Affine::translate(x, y))
        .compose(Affine::scale(sx, sy));
    let t = Transform::from_row(place.a, place.b, place.c, place.d, place.tx, place.ty);
    // Pixel art keeps its pixels' hard edges at any scale.
    let paint = PixmapPaint {
        quality: if sharp {
            tiny_skia::FilterQuality::Nearest
        } else {
            tiny_skia::FilterQuality::Bilinear
        },
        ..PixmapPaint::default()
    };
    pix.draw_pixmap(0, 0, src.as_ref().as_ref(), &paint, t, None);
}

fn paint_drawing(
    pix: &mut Pixmap,
    scene: &Scene,
    frame: u32,
    view: Affine,
    item: RenderItem,
    preview: Option<StrokePreview<'_>>,
    sketch: Option<f32>,
) {
    let Some(d) = scene.drawings.get(&item.drawing) else {
        return;
    };
    let Some(project) = scene.project_plane(frame, item.depth) else {
        return;
    };
    let viewport = view.compose(project);
    let facing = item
        .image_transform
        .filter(|_| item.warp.is_none())
        .map(|_| viewport.compose(item.transform));
    let m = viewport.compose(item.image_transform.unwrap_or(item.transform));
    // For dynamic colours: the frame, and how far the pegs turn the drawing.
    let pose = Pose {
        frame,
        rotation: symphony_core::dynamics::turn_of(project.compose(item.transform)),
    };
    // An imported image sits under everything else in the drawing.
    if let Some(img) = d.image {
        let transform = item
            .warp
            .as_deref()
            .and_then(|warp| warp.raster_transform())
            .map_or(m, |raster| view.compose(project).compose(raster));
        paint_image(pix, scene, img, transform, false);
    }
    // Pixel paint, over the picture and under the lines.
    if !d.paint.is_empty() {
        let transform = item
            .warp
            .as_deref()
            .and_then(|warp| warp.raster_transform())
            .map_or(m, |raster| view.compose(project).compose(raster));
        for tile in &d.paint {
            paint_image(pix, scene, *tile, transform, scene.settings.pixel_art.on);
        }
    }
    // Under Mesh Warps: draw the drawing bent (pictures aren't bent).
    let bent;
    let (d, m) = match item.warp.as_deref() {
        Some(warp) => {
            bent = symphony_vector::bend::drawing(d, warp);
            (&bent, view.compose(project).compose(warp.outer()))
        }
        None => (d, m),
    };
    // Art layers back to front; within each, paint under ink.
    let moving = preview.filter(|p| p.drawing == item.drawing);
    for art in ArtLayer::STACK {
        // The sketch: left out, or drawn on its own and laid down faded
        // as a whole (overlapping rough lines don't build up darker).
        let mut sketch_layer: Option<Pixmap> = None;
        if art == ArtLayer::Sketch {
            let has_sketch =
                d.strokes.iter().any(|st| st.art == art) || d.fills.iter().any(|f| f.art == art);
            if sketch.is_none() || !has_sketch {
                continue;
            }
            sketch_layer = Pixmap::new(pix.width(), pix.height());
            if sketch_layer.is_none() {
                continue;
            }
        }
        let target: &mut Pixmap = match sketch_layer.as_mut() {
            Some(layer) => layer,
            None => &mut *pix,
        };
        for fill in d.fills.iter().filter(|f| f.art == art) {
            // Selected zones follow the Select tool's live preview.
            let m = match moving {
                Some(p) if p.strokes.contains(&fill.id) => m.compose(p.transform),
                _ => m,
            };
            let mut pb = PathBuilder::new();
            for c in &fill.contours {
                for (k, p) in c.iter().enumerate() {
                    let (x, y) = m.apply(p[0], p[1]);
                    if k == 0 {
                        pb.move_to(x, y);
                    } else {
                        pb.line_to(x, y);
                    }
                }
                pb.close();
            }
            let Some(path) = pb.finish() else { continue };
            let [r, g, b, alpha] = fill_rgba(scene, fill, pose);
            let mut paint = Paint::default();
            paint.set_color_rgba8(r, g, b, alpha);
            paint.anti_alias = true;
            target.fill_path(
                &path,
                &paint,
                FillRule::EvenOdd,
                Transform::identity(),
                None,
            );
        }
        paint_strokes(
            target,
            scene,
            d,
            art,
            m,
            facing,
            preview.filter(|p| p.drawing == item.drawing),
            pose,
        );
        if let Some(layer) = sketch_layer {
            let paint = PixmapPaint {
                opacity: sketch.unwrap_or(1.0).clamp(0.0, 1.0),
                ..Default::default()
            };
            pix.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
        }
    }
}

/// Smallest gap between line points when rendering, in pixels. The
/// curve is smooth between them and anti-aliasing blends edges, so finer
/// steps only add triangles to fill.
const RASTER_STEP: f32 = 1.0;

/// Ink for one art layer. Invisible strokes only bound paint zones.
// The drawing, where it goes, and what to draw it with: splitting these
// up would only move the same eight values into a struct used once.
#[allow(clippy::too_many_arguments)]
fn paint_strokes(
    pix: &mut Pixmap,
    scene: &Scene,
    d: &symphony_core::stroke::Drawing,
    art: ArtLayer,
    m: Affine,
    facing: Option<Affine>,
    preview: Option<StrokePreview<'_>>,
    pose: Pose,
) {
    {
        // Stamp every textured stroke at once across the cores, then lay
        // them down in order (the picture is the same as one at a time).
        let stamped: std::collections::HashMap<
            symphony_core::id::Id,
            symphony_vector::stamp::Coverage,
        > = {
            use rayon::prelude::*;
            let clip = [0, 0, pix.width() as i32, pix.height() as i32];
            d.strokes
                .par_iter()
                .filter(|s| s.art == art && s.kind != StrokeKind::Invisible)
                .filter_map(|st| {
                    let tex = st.texture.filter(|t| !t.vector)?;
                    let m = match preview {
                        Some(p) if p.strokes.contains(&st.id) => m.compose(p.transform),
                        _ => m,
                    };
                    let (st, m) = symphony_vector::projected_stroke(st, m, facing);
                    let tip = tex.tip.and_then(|k| scene.textures.get(&k));
                    let grain = tex.grain.and_then(|k| scene.textures.get(&k));
                    symphony_vector::stamp::rasterize(&st, &tex, tip, grain, m, clip)
                        .map(|c| (st.id, c))
                })
                .collect()
        };
        for st in d
            .strokes
            .iter()
            .filter(|s| s.art == art && s.kind != StrokeKind::Invisible)
        {
            let m = match preview {
                Some(p) if p.strokes.contains(&st.id) => m.compose(p.transform),
                _ => m,
            };
            if st.texture.is_some_and(|texture| !texture.vector) {
                if let Some(c) = stamped.get(&st.id) {
                    let (projected, m) = symphony_vector::projected_stroke(st, m, facing);
                    match varying_paint(scene, projected.as_ref(), pose) {
                        Some(paint) => {
                            let inv = m.inverse().unwrap_or(Affine::IDENTITY);
                            composite_coverage_with(pix, c, |x, y| {
                                let (u, v) = inv.apply(x as f32 + 0.5, y as f32 + 0.5);
                                paint.at([u, v])
                            })
                        }
                        None => {
                            let colour = stroke_rgba(scene, st, pose);
                            composite_coverage_with(pix, c, |_, _| colour)
                        }
                    }
                }
                continue;
            }
            let (projected, m) = symphony_vector::projected_stroke(st, m, facing);
            let st = projected.as_ref();
            if let Some(tex) = st.texture.filter(|t| t.vector) {
                // A vector brush: its merged stamp shapes, filled solid.
                let tip = tex.tip.and_then(|k| scene.textures.get(&k));
                let shapes = symphony_vector::stamped::vector_brush_shapes(st, &tex, tip);
                let mut pb = PathBuilder::new();
                for shape in &shapes {
                    for ring in shape {
                        for (i, &[x, y]) in ring.iter().enumerate() {
                            let (x, y) = m.apply(x, y);
                            if i == 0 {
                                pb.move_to(x, y);
                            } else {
                                pb.line_to(x, y);
                            }
                        }
                        pb.close();
                    }
                }
                if let Some(path) = pb.finish() {
                    fill_stroke(pix, scene, st, &path, m, FillRule::EvenOdd, pose);
                }
                continue;
            }
            let mesh = tessellate(st, m, RASTER_STEP);
            if mesh.indices.is_empty() {
                continue;
            }
            // One path per stroke with non-zero fill: overlapping triangles
            // merge into one shape, so there are no seams between them.
            let mut pb = PathBuilder::new();
            for t in mesh.indices.as_chunks::<3>().0 {
                let (a, b, c) = (
                    mesh.vertices[t[0] as usize],
                    mesh.vertices[t[1] as usize],
                    mesh.vertices[t[2] as usize],
                );
                // Wind every triangle the same way so non-zero fill unions them.
                let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                let (b, c) = if cross < 0.0 { (c, b) } else { (b, c) };
                pb.move_to(a[0], a[1]);
                pb.line_to(b[0], b[1]);
                pb.line_to(c[0], c[1]);
                pb.close();
            }
            let Some(path) = pb.finish() else { continue };
            fill_stroke(pix, scene, st, &path, m, FillRule::Winding, pose);
        }
    }
}

/// What dynamic colours need from where a drawing is shown.
#[derive(Clone, Copy, Debug, Default)]
struct Pose {
    frame: u32,
    /// How far the drawing's pegs turn it, degrees.
    rotation: f32,
}

/// A dynamic swatch's paint for a stroke, when its colour changes along
/// the stroke (a single colour goes through `stroke_rgba`).
fn varying_paint(
    scene: &Scene,
    st: &symphony_core::stroke::Stroke,
    pose: Pose,
) -> Option<symphony_core::dynamics::StrokePaint> {
    let sw = scene.palette.get(st.swatch)?;
    let dynamics = sw
        .dynamics
        .as_deref()
        .filter(|d| d.is_active() && d.varies_along())?;
    Some(symphony_core::dynamics::StrokePaint::new(
        st,
        sw.rgba(),
        dynamics,
        st.swatch,
        pose.frame,
        pose.rotation,
    ))
}

/// A stroke's colour when it's one colour all along: the swatch's, or the
/// one its dynamics give this stroke.
fn stroke_rgba(scene: &Scene, st: &symphony_core::stroke::Stroke, pose: Pose) -> [u8; 4] {
    let base = scene.swatch_rgba(st.swatch);
    match scene
        .palette
        .get(st.swatch)
        .and_then(|sw| sw.dynamics.as_deref())
        .filter(|d| d.is_active())
    {
        Some(d) => symphony_core::dynamics::StrokePaint::new(
            st,
            base,
            d,
            st.swatch,
            pose.frame,
            pose.rotation,
        )
        .constant()
        .unwrap_or(base),
        None => base,
    }
}

/// A fill's colour: one per paint zone.
fn fill_rgba(scene: &Scene, fill: &symphony_core::stroke::Fill, pose: Pose) -> [u8; 4] {
    let base = scene.swatch_rgba(fill.swatch);
    let Some(d) = scene
        .palette
        .get(fill.swatch)
        .and_then(|sw| sw.dynamics.as_deref())
        .filter(|d| d.is_active())
    else {
        return base;
    };
    let ring = fill.contours.first().map(Vec::as_slice).unwrap_or(&[]);
    let n = ring.len().max(1) as f32;
    let centre = ring
        .iter()
        .fold([0.0, 0.0], |c, p| [c[0] + p[0] / n, c[1] + p[1] / n]);
    symphony_core::dynamics::fill_colour(
        base,
        d,
        fill.id,
        fill.swatch,
        centre,
        pose.frame,
        pose.rotation,
    )
}

/// Fill a stroke's shape: in one colour, or, when its dynamic colour
/// changes along it, each pixel in the colour of the nearest part of the
/// line (the shape's coverage comes from the same antialiased fill).
fn fill_stroke(
    pix: &mut Pixmap,
    scene: &Scene,
    st: &symphony_core::stroke::Stroke,
    path: &tiny_skia::Path,
    m: Affine,
    rule: FillRule,
    pose: Pose,
) {
    if let Some(varying) = varying_paint(scene, st, pose) {
        let b = path.bounds();
        let x0 = (b.left().floor() as i32).max(0);
        let y0 = (b.top().floor() as i32).max(0);
        let x1 = (b.right().ceil() as i32 + 1).min(pix.width() as i32);
        let y1 = (b.bottom().ceil() as i32 + 1).min(pix.height() as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let Some(mut mask) = Pixmap::new(w, h) else {
            return;
        };
        let mut white = Paint::default();
        white.set_color_rgba8(255, 255, 255, 255);
        white.anti_alias = true;
        mask.fill_path(
            path,
            &white,
            rule,
            Transform::from_translate(-x0 as f32, -y0 as f32),
            None,
        );
        let coverage = symphony_vector::stamp::Coverage {
            x: x0,
            y: y0,
            width: w,
            height: h,
            data: mask
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[3])
                .collect(),
        };
        let inv = m.inverse().unwrap_or(Affine::IDENTITY);
        composite_coverage_with(pix, &coverage, |x, y| {
            let (u, v) = inv.apply(x as f32 + 0.5, y as f32 + 0.5);
            varying.at([u, v])
        });
        return;
    }
    let [r, g, b, alpha] = stroke_rgba(scene, st, pose);
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, alpha);
    paint.anti_alias = true;
    pix.fill_path(path, &paint, rule, Transform::identity(), None);
}

/// Lay coverage down (source-over), each pixel in `colour(x, y)`: the
/// stroke's colour, or its dynamic colour there. The colour's own alpha
/// (the swatch's opacity) multiplies the coverage.
fn composite_coverage_with(
    pix: &mut Pixmap,
    c: &symphony_vector::stamp::Coverage,
    colour: impl Fn(i32, i32) -> [u8; 4],
) {
    let (width, height) = (pix.width() as i32, pix.height() as i32);
    let data = pix.data_mut();
    for row in 0..c.height as i32 {
        for col in 0..c.width as i32 {
            let coverage = c.data[(row * c.width as i32 + col) as usize] as u32;
            if coverage == 0 {
                continue;
            }
            let (x, y) = (c.x + col, c.y + row);
            if x < 0 || y < 0 || x >= width || y >= height {
                continue;
            }
            let [r, g, b, alpha] = colour(x, y);
            let a = (coverage * u32::from(alpha) + 127) / 255;
            if a == 0 {
                continue;
            }
            let i = ((y * width + x) * 4) as usize;
            // Premultiplied source-over.
            let inv = 255 - a;
            for (k, src) in [r, g, b].into_iter().enumerate() {
                data[i + k] = ((src as u32 * a + data[i + k] as u32 * inv) / 255) as u8;
            }
            data[i + 3] = (a + data[i + 3] as u32 * inv / 255) as u8;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// One PNG per frame: name_0001.png, ...
    PngSequence,
    AnimatedGif,
    /// H.264 in MP4, through Cisco's OpenH264 binary (`ExportJob::codec`).
    Mp4Movie,
}

#[derive(Clone, Debug)]
pub struct ExportJob {
    pub format: Format,
    /// For a PNG sequence, the first file's path (the frame number is added).
    pub path: PathBuf,
    pub first: u32,
    pub last: u32,
    /// Output size as a fraction of the scene resolution (1.0, 0.5, ...).
    pub scale: f32,
    /// Path to Cisco's OpenH264 binary, for movies.
    pub codec: Option<PathBuf>,
    /// MP4 rate override. Resamples the scene in time when set.
    pub movie_fps: Option<f32>,
    /// Draw the Sketch art layer too (left out by default).
    pub include_sketch: bool,
}

/// How an export went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exported {
    /// Frames kept from an earlier export of the same scene that didn't
    /// finish (a crash, a full disk, Cancel), so not rendered again.
    pub reused: u32,
}

/// Run an export. `progress` gets (done, total). Stops early, cleanly, when
/// `cancel` is set. Errors are plain sentences (DESIGN D10.3).
///
/// Nothing finished is ever lost (see [`checkpoint`]): each frame is kept
/// on disk as soon as it's rendered, and exporting the same scene again
/// to the same place continues from there.
pub fn export(
    scene: &Scene,
    job: &ExportJob,
    cancel: &AtomicBool,
    progress: &dyn Fn(u32, u32),
) -> Result<Exported, String> {
    // Height Map estimates are worked out for every frame, not shown as
    // Inflate while they're pending.
    wait_for_assist(|| export_frames(scene, job, cancel, progress))
}

fn export_frames(
    scene: &Scene,
    job: &ExportJob,
    cancel: &AtomicBool,
    progress: &dyn Fn(u32, u32),
) -> Result<Exported, String> {
    let (w, h) = (
        ((scene.settings.width as f32 * job.scale).round() as u32).max(1),
        ((scene.settings.height as f32 * job.scale).round() as u32).max(1),
    );
    let (first, last) = (job.first.max(1), job.last.max(job.first.max(1)));
    let total = last - first + 1;
    // Sketches show at full strength when included (frames made with and
    // without them are told apart when resuming).
    let sketch = job.include_sketch.then_some(1.0);
    let sketch_tag = if job.include_sketch { " | sketch" } else { "" };
    match job.format {
        Format::PngSequence => {
            let key = checkpoint::fingerprint(scene, w, h) + sketch_tag;
            let ck = checkpoint::Checkpoint::sequence(&job.path, &key, w, h)?;
            let frames: Vec<u32> = (first..=last).collect();
            // The frames are the output: they're written (and compressed)
            // across the cores as they render, so there's nothing to do in
            // order but count.
            let reused = in_order(
                scene,
                &frames,
                w,
                h,
                sketch,
                &ck,
                cancel,
                |_| (),
                |i, _, ()| {
                    progress(i as u32 + 1, total);
                    Ok(())
                },
            )?;
            ck.finish();
            Ok(Exported { reused })
        }
        Format::Mp4Movie => {
            let codec = job.codec.as_deref().ok_or(
                "Movie export needs the OpenH264 codec. Download it in Preferences > Video.",
            )?;
            // 4:2:0 video needs even sizes.
            let (w, h) = ((w & !1).max(2), (h & !1).max(2));
            let key = checkpoint::fingerprint(scene, w, h) + sketch_tag;
            let ck = checkpoint::Checkpoint::folder(&job.path, &key, w, h)?;
            let part = checkpoint::with_suffix(&job.path, ".part");
            let reused = movie::export_mp4(
                scene,
                codec,
                &part,
                &ck,
                sketch,
                first,
                last,
                w,
                h,
                job.movie_fps,
                cancel,
                progress,
            )?;
            finish_file(&part, &job.path)?;
            ck.finish();
            Ok(Exported { reused })
        }
        Format::AnimatedGif => {
            let (gw, gh) = (
                u16::try_from(w).map_err(|_| "GIFs can be at most 65535 pixels wide.")?,
                u16::try_from(h).map_err(|_| "GIFs can be at most 65535 pixels tall.")?,
            );
            let key = checkpoint::fingerprint(scene, w, h) + sketch_tag;
            let ck = checkpoint::Checkpoint::folder(&job.path, &key, w, h)?;
            let part = checkpoint::with_suffix(&job.path, ".part");
            let file = std::fs::File::create(&part)
                .map_err(|e| format!("Couldn't create {} ({e}).", part.display()))?;
            let mut enc = gif::Encoder::new(std::io::BufWriter::new(file), gw, gh, &[])
                .map_err(|e| format!("Couldn't start the GIF ({e})."))?;
            enc.set_repeat(gif::Repeat::Infinite)
                .map_err(|e| e.to_string())?;
            let delay = (100.0 / scene.settings.fps.max(1.0)).round() as u16;
            let frames: Vec<u32> = (first..=last).collect();
            // Reducing each frame to 256 colours and compressing it are the
            // slow parts; both happen across the cores, ahead of writing.
            let prepare = |img: RgbaImage| {
                let mut raw = img.into_raw();
                let mut frame = gif::Frame::from_rgba_speed(gw, gh, &mut raw, GIF_SPEED);
                frame.delay = delay;
                frame.dispose = gif::DisposalMethod::Background;
                frame.make_lzw_pre_encoded();
                frame
            };
            let reused = in_order(
                scene,
                &frames,
                w,
                h,
                sketch,
                &ck,
                cancel,
                prepare,
                |i, _, frame| {
                    enc.write_lzw_pre_encoded_frame(&frame)
                        .map_err(|e| format!("Couldn't write the GIF ({e})."))?;
                    progress(i as u32 + 1, total);
                    Ok(())
                },
            )?;
            let unfinished = |e: String| format!("Couldn't finish the GIF ({e}).");
            let file: std::fs::File = enc
                .into_inner()
                .map_err(|e| unfinished(e.to_string()))?
                .into_inner()
                .map_err(|e| unfinished(e.error().to_string()))?;
            file.sync_all().map_err(|e| unfinished(e.to_string()))?;
            drop(file);
            finish_file(&part, &job.path)?;
            ck.finish();
            Ok(Exported { reused })
        }
    }
}

/// A finished movie or GIF takes its real name only once it's whole.
fn finish_file(part: &Path, out: &Path) -> Result<(), String> {
    std::fs::rename(part, out).map_err(|e| {
        format!(
            "Couldn't name the finished file {} ({e}). It is complete at {}.",
            out.display(),
            part.display()
        )
    })
}

/// Frames rendered at once while exporting: one per core, fewer for huge
/// frames so a batch stays within about 256 MB.
fn batch_len(w: u32, h: u32) -> usize {
    let frame = (w as usize * h as usize * 4).max(1);
    rayon::current_num_threads()
        .min((256usize << 20) / frame)
        .max(1)
}

/// GIF colour reduction speed (1 best .. 30 fastest), as before.
const GIF_SPEED: i32 = 10;

/// Render `frames` (or take them from `ck`, kept from an unfinished
/// export), keep each in `ck`, `prepare` it, and hand them to `each` in
/// order (index, frame, prepared). Batches render, save and prepare ahead
/// across the cores on another thread while `each` runs (writing a movie
/// or GIF has to go in order on one thread). Returns how many frames were
/// reused from `ck`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn in_order<T: Send>(
    scene: &Scene,
    frames: &[u32],
    w: u32,
    h: u32,
    sketch: Option<f32>,
    ck: &checkpoint::Checkpoint,
    cancel: &AtomicBool,
    prepare: impl Fn(RgbaImage) -> T + Sync,
    mut each: impl FnMut(usize, u32, T) -> Result<(), String>,
) -> Result<u32, String> {
    use rayon::prelude::*;
    use std::collections::HashMap;
    use std::sync::atomic::AtomicU32;
    let batch = batch_len(w, h);
    let reused = AtomicU32::new(0);
    let kept = AtomicU32::new(0);
    let one = |f: u32| -> Result<RgbaImage, String> {
        if let Some(img) = ck.load(f) {
            reused.fetch_add(1, Ordering::Relaxed);
            kept.fetch_add(1, Ordering::Relaxed);
            return Ok(img);
        }
        let img = render_frame_with(scene, f, w, h, sketch).ok_or("Couldn't render a frame.")?;
        ck.save(f, &img)?;
        kept.fetch_add(1, Ordering::Relaxed);
        Ok(img)
    };
    let stopped = || {
        format!(
            "Export cancelled. The {} frames done are kept: export again to continue.",
            kept.load(Ordering::Relaxed)
        )
    };
    let result = std::thread::scope(|scope| {
        // One batch waiting while the next renders: at most three batches
        // of images exist at once.
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<Result<T, String>>>(1);
        let (prepare, one) = (&prepare, &one);
        scope.spawn(move || {
            for chunk in frames.chunks(batch) {
                if cancel.load(Ordering::SeqCst) {
                    break;
                }
                // A movie at a higher rate repeats frames: each is made
                // once (two threads must never write the same file).
                let mut unique = chunk.to_vec();
                unique.sort_unstable();
                unique.dedup();
                let images: HashMap<u32, Result<RgbaImage, String>> =
                    unique.par_iter().map(|&f| (f, one(f))).collect();
                let prepared = chunk
                    .par_iter()
                    .map(|f| images[f].clone().map(prepare))
                    .collect();
                if tx.send(prepared).is_err() {
                    break;
                }
            }
        });
        let mut i = 0;
        for prepared in rx {
            for item in prepared {
                if cancel.load(Ordering::SeqCst) {
                    return Err(stopped());
                }
                each(i, frames[i], item?)?;
                i += 1;
            }
        }
        if i < frames.len() {
            return Err(stopped());
        }
        Ok(())
    });
    result.map(|()| reused.load(Ordering::Relaxed))
}

/// `shot.png` + frame 7 -> `shot_0007.png`.
pub fn numbered(path: &Path, frame: u32) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "frame".into());
    let dir = path.parent().unwrap_or(Path::new("."));
    dir.join(format!("{stem}_{frame:04}.png"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphony_core::doc::Settings;
    use symphony_core::history::{Edit, History};
    use symphony_core::stroke::{Point, Stroke, StrokeKind};

    fn scene_with_line() -> Scene {
        let mut s = Scene::new(Settings {
            width: 200,
            height: 100,
            fps: 12.0,
            length: 3,
            ..Default::default()
        });
        let mut h = History::default();
        let snap = s.make_layer("Drawing", 0);
        h.apply(&mut s, "Add layer", vec![Edit::AddLayer(Box::new(snap))]);
        let col = s.layers[0].column;
        let d = s.make_drawing(col);
        let did = d.id;
        let swatch = s.palette.swatches[0].id;
        let st = Stroke {
            id: s.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 10.0,
            max_width: 10.0,
            points: vec![
                Point {
                    x: -50.0,
                    y: 0.0,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                },
                Point {
                    x: 50.0,
                    y: 0.0,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                },
            ],
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        let cells = Edit::splice(&s, col, 1, 0, vec![Some(did), Some(did), Some(did)]).unwrap();
        h.apply(
            &mut s,
            "Draw",
            vec![
                Edit::AddDrawing { drawing: d },
                cells,
                Edit::AddStroke {
                    drawing: did,
                    stroke: st,
                },
            ],
        );
        s
    }

    #[test]
    fn renders_textured_strokes_with_their_grain() {
        let mut s = scene_with_line();
        // Grain: alternating black and white columns, one pixel each.
        s.textures.insert(
            1,
            symphony_core::stroke::Texture {
                width: 2,
                height: 1,
                pixels: vec![0, 255],
            },
        );
        let d = *s.drawings.keys().next().unwrap();
        s.drawings.get_mut(&d).unwrap().strokes[0].texture =
            Some(symphony_core::stroke::StrokeTexture {
                tip: None,
                grain: Some(1),
                spacing: 0.1,
                opacity: 1.0,
                angle: 0.0,
                follow: false,
                grain_scale: 1.0,
                flow: 1.0,
                hardness: 1.0,
                opacity_by_pressure: [1.0; 4],
                ..Default::default()
            });
        let img = render_frame(&s, 1, 200, 100).unwrap();
        let row: Vec<u8> = (90..110).map(|x| img.get_pixel(x, 50).0[0]).collect();
        let ink = s.palette.swatches[0].rgb[0];
        assert!(row.contains(&255), "paper shows through the grain: {row:?}");
        assert!(row.contains(&ink), "ink where the grain is white: {row:?}");
    }

    #[test]
    fn mask_keeps_or_cuts_alpha_and_converted_drawing_stays_hidden_in_composite() {
        use symphony_core::graph::{Effect, NodeKind};
        let mut scene = scene_with_line();
        let image = scene.layers[0].node;
        let mut stroke = scene.drawings[&scene.exposed(0, 1).unwrap()].strokes[0].clone();
        stroke.id = scene.ids.fresh();
        stroke.points[0].x = -8.0;
        stroke.points[1].x = 8.0;
        let mut history = History::default();
        let layer = scene.make_layer("Matte", 1);
        history.apply(
            &mut scene,
            "Add layer",
            vec![Edit::AddLayer(Box::new(layer))],
        );
        let layer = scene.layers[1];
        let mut drawing = scene.make_drawing(layer.column);
        drawing.strokes.push(stroke);
        let cells = Edit::splice(&scene, layer.column, 1, 0, vec![Some(drawing.id)]).unwrap();
        history.apply(
            &mut scene,
            "Draw matte",
            vec![Edit::AddDrawing { drawing }, cells],
        );
        history.apply(
            &mut scene,
            "Convert to mask drawing",
            vec![Edit::SetDrawingMatte {
                id: layer.node,
                before: false,
                after: true,
            }],
        );
        let mask = scene
            .graph
            .add("Mask", NodeKind::Effect(Effect::Mask { inverted: false }));
        assert!(scene.graph.can_connect_to(layer.node, mask, 1));
        assert!(!scene.graph.can_connect_to(layer.node, mask, 0));
        scene.graph.connect(image, mask, 0);
        scene.graph.connect(layer.node, mask, 1);
        scene.graph.connect(mask, scene.composite, 0);

        let keep = render_camera(&scene, 1, 200, 100, None).unwrap();
        assert_eq!(keep.pixel(100, 50).unwrap().alpha(), 255);
        assert_eq!(keep.pixel(140, 50).unwrap().alpha(), 0);
        scene.graph.node_mut(mask).unwrap().kind =
            NodeKind::Effect(Effect::Mask { inverted: true });
        let cut = render_camera(&scene, 1, 200, 100, None).unwrap();
        assert_eq!(cut.pixel(100, 50).unwrap().alpha(), 0);
        assert_eq!(cut.pixel(140, 50).unwrap().alpha(), 255);

        history.undo(&mut scene);
        assert_eq!(scene.graph.input(mask, 1), Some(layer.node));
        assert!(scene.exposed(1, 1).is_some());
        assert_eq!(
            render_camera(&scene, 1, 200, 100, None)
                .unwrap()
                .pixel(100, 50)
                .unwrap()
                .alpha(),
            255
        );
    }

    #[test]
    fn camera_and_export_render_posed_artwork_without_bone_controls() {
        use symphony_core::{anim::Value, graph::NodeKind, rig::Bone};
        let mut scene = scene_with_line();
        let layer = scene.layers[0];
        let root = scene
            .graph
            .add("Skeleton", NodeKind::Skeleton(Default::default()));
        let upper = scene.graph.add(
            "Upper",
            NodeKind::Bone(Bone {
                origin: [-50.0, 0.0],
                length: 50.0,
                ..Bone::default()
            }),
        );
        let lower = scene.graph.add(
            "Lower",
            NodeKind::Bone(Bone {
                length: 50.0,
                rotation: Value::Constant(90.0),
                bend_radius: 12.0,
                ..Bone::default()
            }),
        );
        scene.graph.connect(root, upper, 0);
        scene.graph.connect(upper, lower, 0);
        scene.graph.connect(lower, layer.peg, 0);
        let camera = render_camera(&scene, 1, 200, 100, None).unwrap();
        let export = render_frame(&scene, 1, 200, 100).unwrap();
        assert_eq!(camera.pixel(75, 50).unwrap().alpha(), 255);
        assert_eq!(camera.pixel(100, 78).unwrap().alpha(), 255);
        assert_eq!(camera.pixel(128, 50).unwrap().alpha(), 0);
        assert_eq!(camera.pixel(80, 72).unwrap().alpha(), 0);
        assert_eq!(&export[(100, 78)].0[..3], &scene.palette.swatches[0].rgb);

        scene.graph.disconnect_inputs(layer.peg);
        scene.graph.connect(upper, layer.peg, 0);
        let export_with_empty_lower = render_frame(&scene, 1, 200, 100).unwrap();
        assert_eq!(export_with_empty_lower[(100, 78)].0, [255; 4]);
    }

    #[test]
    fn camera_pan_moves_foreground_faster_than_background() {
        use symphony_core::anim::Value;
        use symphony_core::graph::NodeKind;
        let mut scene = scene_with_line();
        let near = scene.layers[0];
        let drawing = scene.exposed(0, 1).unwrap();
        let near_stroke = &mut scene.drawings.get_mut(&drawing).unwrap().strokes[0];
        near_stroke.points[0].x = -10.0;
        near_stroke.points[1].x = 10.0;
        for point in &mut near_stroke.points {
            point.y = -12.0;
        }
        let mut far_stroke = near_stroke.clone();
        far_stroke.id = scene.ids.fresh();
        for point in &mut far_stroke.points {
            point.y = 48.0;
        }

        let mut history = History::default();
        let layer = scene.make_layer("Far", 1);
        history.apply(
            &mut scene,
            "Add layer",
            vec![Edit::AddLayer(Box::new(layer))],
        );
        let far = scene.layers[1];
        let mut drawing = scene.make_drawing(far.column);
        drawing.strokes.push(far_stroke);
        let cells = Edit::splice(&scene, far.column, 1, 0, vec![Some(drawing.id)]).unwrap();
        history.apply(
            &mut scene,
            "Add drawing",
            vec![Edit::AddDrawing { drawing }, cells],
        );
        for (node, z) in [(near.peg, -100.0), (far.peg, 200.0)] {
            let NodeKind::Peg(peg) = &mut scene.graph.node_mut(node).unwrap().kind else {
                unreachable!()
            };
            peg.z = Value::Constant(z);
        }

        let centre = |image: &Pixmap, row| {
            let ink: Vec<_> = (0..image.width())
                .filter(|&x| image.pixel(x, row).unwrap().alpha() > 200)
                .collect();
            (ink.first().unwrap() + ink.last().unwrap() + 1) as f32 * 0.5
        };
        let before = render_camera(&scene, 1, 200, 100, None).unwrap();
        scene.camera_motion.x = Value::Constant(20.0);
        let after = render_camera(&scene, 1, 200, 100, None).unwrap();
        assert_eq!(centre(&before, 26) - centre(&after, 26), 40.0);
        assert_eq!(centre(&before, 74) - centre(&after, 74), 10.0);

        let exported = render_frame(&scene, 1, 200, 100).unwrap();
        let ink = scene.palette.swatches[0].rgb;
        assert_eq!(&exported[(60, 26)].0[..3], &ink);
        assert_eq!(&exported[(90, 74)].0[..3], &ink);
    }

    /// A line on the stage (y -12) and one on a layer `far_z` units behind
    /// it (y 48), for depth tests.
    fn near_and_far(far_z: f32) -> (Scene, symphony_core::doc::Layer, symphony_core::doc::Layer) {
        use symphony_core::anim::Value;
        use symphony_core::graph::NodeKind;
        let mut scene = scene_with_line();
        let near = scene.layers[0];
        let drawing = scene.exposed(0, 1).unwrap();
        let near_stroke = &mut scene.drawings.get_mut(&drawing).unwrap().strokes[0];
        near_stroke.points[0].x = -10.0;
        near_stroke.points[1].x = 10.0;
        for point in &mut near_stroke.points {
            point.y = -12.0;
        }
        let mut far_stroke = near_stroke.clone();
        far_stroke.id = scene.ids.fresh();
        for point in &mut far_stroke.points {
            point.y = 48.0;
        }
        let mut history = History::default();
        let layer = scene.make_layer("Far", 1);
        history.apply(
            &mut scene,
            "Add layer",
            vec![Edit::AddLayer(Box::new(layer))],
        );
        let far = scene.layers[1];
        let mut drawing = scene.make_drawing(far.column);
        drawing.strokes.push(far_stroke);
        let cells = Edit::splice(&scene, far.column, 1, 0, vec![Some(drawing.id)]).unwrap();
        history.apply(
            &mut scene,
            "Add drawing",
            vec![Edit::AddDrawing { drawing }, cells],
        );
        let NodeKind::Peg(peg) = &mut scene.graph.node_mut(far.peg).unwrap().kind else {
            unreachable!()
        };
        peg.z = Value::Constant(far_z);
        (scene, near, far)
    }

    /// How spread out the ink is down column `x`: rows with some ink.
    fn inked_rows(image: &Pixmap, x: u32, rows: std::ops::Range<u32>) -> usize {
        rows.filter(|&y| image.pixel(x, y).unwrap().alpha() > 8)
            .count()
    }

    #[test]
    fn depth_of_field_blurs_what_is_out_of_focus() {
        use symphony_core::camera::FocusOn;
        let (mut scene, _, far) = near_and_far(200.0);
        let sharp = render_camera(&scene, 1, 400, 200, None).unwrap();
        scene.camera.focus.on = true;
        let stage = render_camera(&scene, 1, 400, 200, None).unwrap();
        // The stage's line stays as it was; the far one spreads.
        assert_eq!(
            inked_rows(&stage, 200, 50..105),
            inked_rows(&sharp, 200, 50..105)
        );
        let far_sharp = inked_rows(&sharp, 200, 120..180);
        assert!(inked_rows(&stage, 200, 120..180) > far_sharp + 4);
        // Focus on the far layer: it's sharp now, and the stage blurs.
        scene.camera.focus.focus = FocusOn::Layer(far.node);
        let pulled = render_camera(&scene, 1, 400, 200, None).unwrap();
        assert_eq!(inked_rows(&pulled, 200, 120..180), far_sharp);
        assert!(inked_rows(&pulled, 200, 50..105) > inked_rows(&sharp, 200, 50..105) + 4);
        // A smaller aperture blurs less.
        scene.camera.focus.focus = FocusOn::Stage;
        scene.camera.focus.aperture = symphony_core::anim::Value::Constant(16.0);
        let narrow = render_camera(&scene, 1, 400, 200, None).unwrap();
        assert!(inked_rows(&narrow, 200, 120..180) < inked_rows(&stage, 200, 120..180));
    }

    #[test]
    fn the_camera_look_reaches_exports() {
        let mut scene = scene_with_line();
        let plain = render_frame(&scene, 1, 160, 90).unwrap();
        symphony_core::camera::Preset::Vhs.apply(&mut scene.camera);
        let taped = render_frame(&scene, 1, 160, 90).unwrap();
        assert_ne!(plain, taped);
        assert_eq!(taped, render_frame(&scene, 1, 160, 90).unwrap());
    }

    #[test]
    fn field_of_view_changes_the_framing_without_changing_image_size() {
        let mut scene = scene_with_line();
        let standard = render_camera(&scene, 1, 200, 100, None).unwrap();
        scene.camera_fov = symphony_core::anim::Value::Constant(90.0);
        let wide = render_camera(&scene, 1, 200, 100, None).unwrap();
        assert_eq!(standard.width(), wide.width());
        assert_eq!(standard.height(), wide.height());
        assert_eq!(standard.pixel(58, 50).unwrap().alpha(), 255);
        assert_eq!(wide.pixel(58, 50).unwrap().alpha(), 0);
        assert_eq!(wide.pixel(100, 50).unwrap().alpha(), 255);
    }

    /// A dynamic swatch: a gradient runs along the line, from the swatch's
    /// colour at its start to the other colour at its end, and a per-stroke
    /// hue keeps the stroke one colour.
    #[test]
    fn dynamic_colours_change_along_a_line() {
        use symphony_core::dynamics::{Behaviour, Dynamics};
        let mut scene = scene_with_line();
        let swatch = scene.drawings.values().next().unwrap().strokes[0].swatch;
        let sw = scene.palette.get_mut(swatch).unwrap();
        sw.rgb = [20, 40, 200];
        let mut gradient = Behaviour::gradient([230, 60, 30]);
        gradient.amount = 1.0;
        sw.dynamics = Some(Box::new(Dynamics {
            behaviours: vec![gradient],
            ..Default::default()
        }));
        let image = render_camera(&scene, 1, 200, 100, None).unwrap();
        // The line runs across the middle row, from left to right.
        let row: Vec<[u8; 4]> = (0..200)
            .filter_map(|x| image.pixel(x, 50))
            .map(|p| [p.red(), p.green(), p.blue(), p.alpha()])
            .filter(|p| p[3] == 255)
            .collect();
        assert!(row.len() > 40, "{}", row.len());
        let (first, last) = (row[1], row[row.len() - 2]);
        assert!(first[2] > first[0] + 80, "start {first:?}");
        assert!(last[0] > last[2] + 80, "end {last:?}");
        // One colour per stroke: the same everywhere on the line.
        let sw = scene.palette.get_mut(swatch).unwrap();
        sw.dynamics = Some(Box::new(Dynamics {
            behaviours: vec![Behaviour::hue_per_stroke()],
            ..Default::default()
        }));
        let image = render_camera(&scene, 1, 200, 100, None).unwrap();
        let solid: std::collections::HashSet<[u8; 4]> = (0..200)
            .filter_map(|x| image.pixel(x, 50))
            .map(|p| [p.red(), p.green(), p.blue(), p.alpha()])
            .filter(|p| p[3] == 255)
            .collect();
        assert_eq!(solid.len(), 1, "{solid:?}");
    }

    #[test]
    fn swatch_opacity_limits_textured_brush_coverage() {
        let mut scene = scene_with_line();
        let drawing = scene.drawings.values_mut().next().unwrap();
        let stroke = &mut drawing.strokes[0];
        stroke.texture = Some(symphony_core::stroke::StrokeTexture {
            tip: None,
            grain: None,
            spacing: 0.1,
            opacity: 1.0,
            angle: 0.0,
            follow: false,
            grain_scale: 1.0,
            flow: 1.0,
            hardness: 1.0,
            opacity_by_pressure: [0.0, 0.33, 0.66, 1.0],
            ..Default::default()
        });
        let brush_swatch = scene.palette.get_mut(stroke.swatch).unwrap();
        brush_swatch.opacity = 128;
        let image = render_camera(&scene, 1, 200, 100, None).unwrap();
        assert_eq!(
            image.pixels().iter().map(|pixel| pixel.alpha()).max(),
            Some(128)
        );
    }

    /// The order in docs/plans/colour-system.md: brush opacity caps the
    /// dabs' coverage, the swatch's own opacity multiplies it, and layer
    /// transparency and blending come last (effects.rs tests those).
    #[test]
    fn brush_opacity_and_colour_opacity_multiply() {
        let mut scene = scene_with_line();
        let drawing = scene.drawings.values_mut().next().unwrap();
        let stroke = &mut drawing.strokes[0];
        stroke.texture = Some(symphony_core::stroke::StrokeTexture {
            tip: None,
            grain: None,
            spacing: 0.1,
            opacity: 0.5,
            flow: 1.0,
            hardness: 1.0,
            opacity_by_pressure: [1.0; 4],
            ..Default::default()
        });
        let swatch = stroke.swatch;
        scene.palette.get_mut(swatch).unwrap().opacity = 128;
        let image = render_camera(&scene, 1, 200, 100, None).unwrap();
        let most = image.pixels().iter().map(|p| p.alpha()).max().unwrap();
        // 0.5 x 128/255 of full coverage: a quarter.
        assert!((63..=65).contains(&most), "{most}");
    }

    #[test]
    fn renders_ink_on_paper() {
        let s = scene_with_line();
        let img = render_frame(&s, 1, 200, 100).unwrap();
        let [r, g, b] = s.palette.swatches[0].rgb;
        assert_eq!(
            img.get_pixel(100, 50).0,
            [r, g, b, 255],
            "centre of the line is ink"
        );
        assert_eq!(
            img.get_pixel(100, 10).0,
            [255, 255, 255, 255],
            "above it is paper"
        );
    }

    #[test]
    fn renders_effect_chain_with_gradient_behind_the_drawing() {
        use symphony_core::graph::{Effect, Gradient, NodeKind};

        let mut scene = scene_with_line();
        let drawing = scene.layers[0].node;
        let gradient = scene.graph.add(
            "Gradient",
            NodeKind::Gradient(Gradient {
                start: [240, 20, 10, 255],
                end: [10, 20, 240, 255],
                angle: 0.0,
            }),
        );
        let opacity = scene
            .graph
            .add("Opacity", NodeKind::Effect(Effect::Opacity { amount: 0.0 }));
        let blur = scene.graph.add(
            "Box Blur",
            NodeKind::Effect(Effect::Blur {
                radius: 16.0,
                mode: symphony_core::graph::BlurMode::Box,
            }),
        );
        let grain = scene.graph.add(
            "Grain",
            NodeKind::Effect(Effect::Grain {
                amount: 0.25,
                seed: 42,
            }),
        );
        scene.graph.connect(drawing, opacity, 0);
        scene.graph.connect(opacity, blur, 0);
        scene.graph.connect(blur, scene.composite, 0);
        scene.graph.connect(gradient, scene.composite, 1);
        let background = render_frame(&scene, 1, 200, 100).unwrap();
        assert!(background[(5, 50)][0] > background[(5, 50)][2]);
        assert!(background[(195, 50)][0] < background[(195, 50)][2]);

        scene.graph.node_mut(opacity).unwrap().enabled = false;
        let blurred = render_frame(&scene, 1, 200, 100).unwrap();
        assert_ne!(blurred[(100, 45)], background[(100, 45)]);
        assert_eq!(blurred[(100, 10)], background[(100, 10)]);

        scene.graph.connect(scene.composite, grain, 0);
        scene.graph.connect(grain, scene.display, 0);
        let textured = render_frame(&scene, 1, 200, 100).unwrap();
        assert_ne!(textured, blurred);
        assert_eq!(textured, render_frame(&scene, 1, 200, 100).unwrap());
    }

    #[test]
    fn a_code_node_runs_the_artists_code_with_its_settings() {
        use symphony_core::graph::{CodeNode, Gradient, NodeKind};
        let mut scene = scene_with_line();
        let gradient = scene.graph.add(
            "Gradient",
            NodeKind::Gradient(Gradient {
                start: [200, 40, 10, 255],
                end: [200, 40, 10, 255],
                angle: 0.0,
            }),
        );
        let source = "uniform float amount = 1.0; // 0..1
            vec4 pixel(vec2 uv) {
                vec4 c = sample(uv);
                c.rgb = mix(c.rgb, 1.0 - c.rgb, amount);
                return c;
            }";
        let code = scene.graph.add(
            "Invert",
            NodeKind::Code(Box::new(CodeNode {
                source: source.into(),
                ..Default::default()
            })),
        );
        scene.graph.disconnect_inputs(scene.composite);
        scene.graph.connect(gradient, code, 0);
        scene.graph.connect(code, scene.composite, 0);
        let img = render_frame(&scene, 1, 40, 20).unwrap();
        assert_eq!(img[(20, 10)].0, [55, 215, 245, 255], "inverted");
        // Its setting, as Node Properties sets it.
        if let Some(NodeKind::Code(c)) = scene.graph.node_mut(code).map(|n| &mut n.kind) {
            c.values.insert("amount".into(), [0.0; 4]);
        }
        let img = render_frame(&scene, 1, 40, 20).unwrap();
        assert_eq!(img[(20, 10)].0, [200, 40, 10, 255], "amount 0 leaves it");
        // Keyed: 0 on frame 1, 1 on frame 3, so halfway on frame 2.
        if let Some(NodeKind::Code(c)) = scene.graph.node_mut(code).map(|n| &mut n.kind) {
            c.set("amount", [0.0; 4], 1, true);
            c.set("amount", [1.0; 4], 3, true);
        }
        let img = render_frame(&scene, 3, 40, 20).unwrap();
        assert_eq!(
            img[(20, 10)].0,
            [55, 215, 245, 255],
            "keyed to 1 on frame 3"
        );
        let img = render_frame(&scene, 2, 40, 20).unwrap();
        assert_eq!(img[(20, 10)].0[1], 128, "halfway between keys");
        if let Some(NodeKind::Code(c)) = scene.graph.node_mut(code).map(|n| &mut n.kind) {
            c.keys.clear();
            c.values.insert("amount".into(), [0.0; 4]);
        }
        // Code with a mistake lets the picture through.
        if let Some(NodeKind::Code(c)) = scene.graph.node_mut(code).map(|n| &mut n.kind) {
            c.source = "vec4 pixel(vec2 uv) { return oops; }".into();
        }
        let img = render_frame(&scene, 1, 40, 20).unwrap();
        assert_eq!(img[(20, 10)].0, [200, 40, 10, 255]);
    }

    #[test]
    fn a_filter_changes_only_what_its_matte_covers() {
        use symphony_core::graph::{Gradient, NodeKind};
        let mut scene = scene_with_line();
        let line = scene.layers[0].node;
        let gradient = scene.graph.add(
            "Gradient",
            NodeKind::Gradient(Gradient {
                start: [240, 20, 10, 255],
                end: [240, 20, 10, 255],
                angle: 0.0,
            }),
        );
        let grey = scene.graph.add(
            "Greyscale",
            NodeKind::Effect(Effect::Filter {
                filter: symphony_core::filter::Filter::Greyscale {
                    percent: 100.0,
                    matte_output: false,
                },
                invert_matte: false,
            }),
        );
        scene.graph.disconnect_inputs(scene.composite);
        scene.graph.connect(gradient, grey, 0);
        scene.graph.connect(line, grey, 1);
        scene.graph.connect(grey, scene.composite, 0);
        let grey_px = |img: &RgbaImage, x, y| {
            let [r, g, b, _] = img[(x, y)].0;
            r == g && g == b
        };
        let img = render_frame(&scene, 1, 200, 100).unwrap();
        assert!(grey_px(&img, 100, 50), "under the line");
        assert!(!grey_px(&img, 100, 10), "away from it");
        // The matte drawing itself doesn't show.
        assert_eq!(img[(100, 50)].0[3], 255);

        let Some(node) = scene.graph.node_mut(grey) else {
            unreachable!()
        };
        if let NodeKind::Effect(Effect::Filter { invert_matte, .. }) = &mut node.kind {
            *invert_matte = true;
        }
        let inverted = render_frame(&scene, 1, 200, 100).unwrap();
        assert!(!grey_px(&inverted, 100, 50));
        assert!(grey_px(&inverted, 100, 10));
    }

    #[test]
    fn exports_gif_and_png_sequence() {
        let s = scene_with_line();
        let dir = std::env::temp_dir().join(format!("symphony-render-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cancel = AtomicBool::new(false);
        let gif = ExportJob {
            format: Format::AnimatedGif,
            path: dir.join("a.gif"),
            first: 1,
            last: 3,
            scale: 0.5,
            codec: None,
            movie_fps: None,
            include_sketch: false,
        };
        export(&s, &gif, &cancel, &|_, _| {}).unwrap();
        assert!(std::fs::metadata(dir.join("a.gif")).unwrap().len() > 0);
        let png = ExportJob {
            format: Format::PngSequence,
            path: dir.join("shot.png"),
            first: 2,
            last: 3,
            scale: 1.0,
            codec: None,
            movie_fps: None,
            include_sketch: false,
        };
        export(&s, &png, &cancel, &|_, _| {}).unwrap();
        assert!(dir.join("shot_0002.png").is_file() && dir.join("shot_0003.png").is_file());
        // Movie export runs when a Cisco binary is available:
        // SYMPHONY_TEST_OPENH264=/path/to/libopenh264-2.7.0-<platform>.
        if let Some(codec) = std::env::var_os("SYMPHONY_TEST_OPENH264") {
            let mp4 = ExportJob {
                format: Format::Mp4Movie,
                path: dir.join("m.mp4"),
                first: 1,
                last: 3,
                scale: 1.0,
                codec: Some(codec.into()),
                movie_fps: Some(48.0),
                include_sketch: false,
            };
            export(&s, &mp4, &cancel, &|_, _| {}).unwrap();
            let bytes = std::fs::read(dir.join("m.mp4")).unwrap();
            assert_eq!(&bytes[4..8], b"ftyp", "an MP4 file starts with ftyp");
            let file = std::io::Cursor::new(&bytes);
            let reader = mp4::Mp4Reader::read_header(file, bytes.len() as u64).unwrap();
            let track = &reader.tracks()[&1];
            assert_eq!(track.sample_count(), 12);
            assert_eq!(track.frame_rate(), 48.0);
            assert_eq!(track.duration(), std::time::Duration::from_millis(250));
            if let Some(keep) = std::env::var_os("SYMPHONY_TEST_MP4_OUT") {
                std::fs::write(keep, &bytes).unwrap();
            }
        }
        cancel.store(true, Ordering::SeqCst);
        assert!(export(&s, &png, &cancel, &|_, _| {}).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An export that stops part way (Cancel here; a crash or a full disk
    /// leave the same files) keeps every finished frame, leaves no broken
    /// file under the real name, and exporting again reuses those frames.
    /// A damaged frame is rendered again, and a changed scene starts over.
    #[test]
    fn an_interrupted_export_loses_nothing() {
        // Batches of at least three frames on any machine, so all three
        // are done when the Cancel lands.
        rayon::ThreadPoolBuilder::new()
            .num_threads(4)
            .build()
            .unwrap()
            .install(interrupted_export);
    }

    fn interrupted_export() {
        let mut s = scene_with_line();
        let dir = std::env::temp_dir().join(format!("symphony-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (format, name) in [
            (Format::AnimatedGif, "a.gif"),
            (Format::PngSequence, "f.png"),
        ] {
            let out = dir.join(name);
            let job = ExportJob {
                format,
                path: out.clone(),
                first: 1,
                last: 3,
                scale: 0.5,
                codec: None,
                movie_fps: None,
                include_sketch: false,
            };
            let cancel = AtomicBool::new(false);
            let stop = |_: u32, _: u32| cancel.store(true, Ordering::SeqCst);
            let err = export(&s, &job, &cancel, &stop).unwrap_err();
            assert!(err.contains("kept"), "{err}");
            let frame = |f: u32| match format {
                Format::PngSequence => numbered(&out, f),
                _ => checkpoint::with_suffix(&out, ".partial").join(format!("frame_{f:05}.png")),
            };
            if format == Format::AnimatedGif {
                assert!(!out.exists(), "no unfinished GIF under the real name");
            }
            assert!(frame(1).is_file() && frame(3).is_file());
            // A frame cut short (a power cut while writing).
            std::fs::write(frame(2), b"\x89PNG").unwrap();
            let go = AtomicBool::new(false);
            let done = export(&s, &job, &go, &|_, _| {}).unwrap();
            assert_eq!(done.reused, 2, "{name}: frames 1 and 3 reused, 2 redone");
            assert!(out.is_file() || numbered(&out, 2).is_file());
            assert!(image::open(frame(2)).is_ok() || format == Format::AnimatedGif);
            if format == Format::AnimatedGif {
                assert!(!checkpoint::with_suffix(&out, ".partial").exists());
                assert!(!checkpoint::with_suffix(&out, ".part").exists());
            }
        }
        // A changed scene doesn't reuse old frames.
        let png = ExportJob {
            format: Format::PngSequence,
            path: dir.join("f.png"),
            first: 1,
            last: 3,
            scale: 0.5,
            codec: None,
            movie_fps: None,
            include_sketch: false,
        };
        let cancel = AtomicBool::new(false);
        let _ = export(&s, &png, &cancel, &|_, _| {
            cancel.store(true, Ordering::SeqCst)
        });
        s.settings.fps = 24.0;
        let go = AtomicBool::new(false);
        assert_eq!(export(&s, &png, &go, &|_, _| {}).unwrap().reused, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Black bars are part of the exported picture: a 2.39 shape blacks out
    /// the top and bottom, rounded corners black out the corners, and the
    /// middle is untouched.
    #[test]
    fn exports_draw_the_black_bars() {
        let mut scene = Scene::new(Settings {
            width: 200,
            height: 100,
            fps: 12.0,
            length: 1,
            ..Default::default()
        });
        scene.settings.bars = symphony_core::doc::Bars {
            on: true,
            aspect: 2.39,
            radius: 10.0,
        };
        let img = render_frame(&scene, 1, 200, 100).unwrap();
        let px = |x, y| img.get_pixel(x, y).0;
        assert_eq!(px(100, 2), [0, 0, 0, 255], "top bar");
        assert_eq!(px(100, 97), [0, 0, 0, 255], "bottom bar");
        assert_eq!(px(1, 50 - 41 + 1), [0, 0, 0, 255], "rounded corner");
        assert_eq!(px(100, 50), [255, 255, 255, 255], "the picture");
        scene.settings.bars.on = false;
        let img = render_frame(&scene, 1, 200, 100).unwrap();
        assert_eq!(
            img.get_pixel(100, 2).0,
            [255, 255, 255, 255],
            "off: no bars"
        );
    }
}
