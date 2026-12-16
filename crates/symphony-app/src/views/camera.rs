//! Camera and Drawing views: one canvas, two modes (DESIGN D3.6).
//! - Camera renders the Display node, including compositing effects.
//! - Drawing shows only the selected layer's drawing, untransformed.
//!
//! Navigation: Space+drag pans, Shift+Space+drag rotates, pinch or
//! Cmd/Ctrl+scroll zooms, scroll pans. The Hand and Zoom tools do the same
//! with the pen. Drawing on an empty cell creates the next drawing.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke as EStroke, Vec2};
use symphony_core::id::Id;
use symphony_core::math::Affine;
use symphony_core::stroke::{ArtLayer, Point, Stroke, StrokeKind};
use symphony_pen::{PenSample, Phase, Tool as PenTool};
use symphony_ui::icons::{self, Icon};
use symphony_ui::{theme, widgets};
use symphony_vector::{pressure_curve, scale_of, Smoother};

use crate::keymap::{self, Action, Profile};
use crate::session::{apply_stencil, CanvasColours, Session, Stencil, Tool};
use crate::views::select::{self, SelectState};

#[path = "camera_render.rs"]
mod camera_render;

/// Eraser radius, in screen points.
const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 32.0;

pub struct CanvasState {
    pan: Vec2,
    /// Screen points per scene unit: absolute, as in Harmony, so 100% is
    /// actual size and resizing the view keeps the drawing's scale (and
    /// re-stamps nothing). Fitted to the view when first shown and on Fit.
    zoom: f32,
    framing: f32,
    /// Fit the stage to the view on the next frame.
    fit_pending: bool,
    /// Degrees, clockwise.
    rotation: f32,
    /// Hold-a-letter adjusting: frame steps not yet whole.
    adjust_frames: f32,
    /// After adjusting, egui's smoothed scroll keeps trickling in for a
    /// few frames: ignore it until it stops, so the view doesn't pan.
    adjust_tail: bool,
    /// The held tool was resized this hold (its size box shows).
    sized: bool,
    active: Option<Active>,
    /// An eraser drag in progress.
    erasing: Option<Erasing>,
    /// A Line Editor drag in progress.
    line_edit: Option<LineDrag>,
    /// Screen -> scene for the last frame, used by input.
    last_view: Affine,
    /// Where the canvas was on screen last frame (zoom keys aim at the
    /// mouse when it's over it).
    last_rect: Option<Rect>,
    pub select: SelectState,
    /// Mirrored left to right, to check a drawing with fresh eyes (view
    /// only; the artwork isn't changed).
    pub mirrored: bool,
    /// Stamped textured strokes, reused while only panning.
    strokes: super::textured::Cache,
    display: camera_render::Cache,
    pub render_effects: bool,
    pub still_workspace: bool,
    /// The selected Mesh Warp's grid, being edited.
    warp_edit: super::warp_edit::WarpEdit,
    code_handles: super::code_handles::CodeHandles,
    /// Smart Charts drawn over Camera, and the selected one being edited.
    pub(crate) chart_edit: super::chart_edit::ChartEdit,
    rig_edit: super::rig_edit::RigEdit,
    /// Text being typed with the Text tool.
    text: Option<TextDraft>,
    /// Drawings bent by Mesh Warps, by drawing: rebuilt only when the
    /// drawing or the warp changes (key), never every frame.
    bent: std::collections::HashMap<Id, (u64, std::sync::Arc<symphony_core::stroke::Drawing>)>,
    /// Lines of camera-facing layers carried onto the facing plane, by
    /// (layer, drawing): rebuilt only when the drawing or the planes change.
    facing: std::collections::HashMap<(usize, Id), (u64, std::sync::Arc<FacingStrokes>)>,
}

impl Default for CanvasState {
    fn default() -> Self {
        CanvasState {
            mirrored: false,
            pan: Vec2::ZERO,
            zoom: 1.0,
            framing: 1.0,
            fit_pending: true,
            rotation: 0.0,
            adjust_frames: 0.0,
            adjust_tail: false,
            sized: false,
            active: None,
            erasing: None,
            line_edit: None,
            last_view: Affine::IDENTITY,
            last_rect: None,
            select: SelectState::default(),
            strokes: Default::default(),
            display: Default::default(),
            render_effects: true,
            still_workspace: false,
            warp_edit: Default::default(),
            code_handles: Default::default(),
            chart_edit: Default::default(),
            rig_edit: Default::default(),
            text: None,
            bent: Default::default(),
            facing: Default::default(),
        }
    }
}

/// What a Line Editor drag does: push lines, Shift-paint a point
/// selection, or move the selected points.
#[derive(Clone, Copy, PartialEq)]
enum LineMode {
    Push,
    Sculpt(crate::session::LineSculpt),
    Select,
    MoveSelected,
}

struct LineDrag {
    drawing: Id,
    to_local: Affine,
    /// Last position, drawing space.
    last: [f32; 2],
    mode: LineMode,
    moved: bool,
    /// Drawing units per screen point, for tolerances.
    local_px: f32,
}

/// One step of a Line Editor drag to scene point `to`; `radius` is in
/// drawing units.
fn line_step(s: &mut Session, le: &mut LineDrag, to: (f32, f32), radius: f32, pressure: f32) {
    let (x, y) = le.to_local.apply(to.0, to.1);
    let delta = [x - le.last[0], y - le.last[1]];
    if delta[0] == 0.0 && delta[1] == 0.0 {
        return;
    }
    le.moved = true;
    match le.mode {
        LineMode::Push => s.line_push(le.drawing, le.last, radius, delta),
        LineMode::Sculpt(mode) => {
            let amount = (delta[0].hypot(delta[1]) / radius.max(1e-3)).min(1.0) * pressure;
            s.line_sculpt(le.drawing, [x, y], radius, mode, amount);
        }
        LineMode::Select => s.line_select(le.drawing, [x, y], radius),
        LineMode::MoveSelected => s.line_move_selected(le.drawing, delta),
    }
    le.last = [x, y];
}

/// What one eraser drag erases: drawings with their scene -> drawing
/// transforms, and the last stamp (scene space) so the path is continuous.
struct Erasing {
    targets: Vec<(Id, Affine)>,
    /// The last stamp of the eraser and of each copy a guide makes of it.
    last: Vec<Option<symphony_vector::cut::Disc>>,
    /// Scene-space moves from the eraser to its copies (symmetry,
    /// pattern, a loop's seam).
    echoes: Vec<Affine>,
}

struct Active {
    layer: usize,
    frame: u32,
    /// Scene -> drawing-local.
    to_local: Affine,
    smoother: Smoother,
    min_step: f32,
    stroke: Stroke,
    spray_clock: Option<f64>,
    lasso: bool,
    lasso_parts: Vec<(symphony_vector::shape::Shape, symphony_vector::Mesh)>,
    walls: Option<symphony_vector::shape::ColourWalls>,
    clipped_points: usize,
    blocked: bool,
    /// Pencil thickness stencil, if the preset has one.
    stencil: Option<Stencil>,
    /// Stamping state while a textured brush stroke is being drawn.
    live: Option<super::textured::Live>,
    /// The Line tool's line, drawing-local: its points are rebuilt from
    /// this each move rather than following the pen's path.
    line: Option<LineDraft>,
    /// Following a drawing guide: where the line started, in guide units,
    /// and the direction it settled on once it had moved far enough.
    guide: Option<GuideSnap>,
    /// Copies the guides make of this line (symmetry, pattern, a loop's
    /// seam), as moves in drawing-local units.
    echoes: Vec<Affine>,
}
impl Active {
    // A freehand loop can cross itself, double back along a bridge to a
    // hole, or enclose disconnected islands. Earcut expects one simple
    // exterior and its holes. Resolve parity once per batch before meshing.
    fn resolve_lasso(&mut self) {
        if self.clipped_points == self.stroke.points.len() {
            return;
        }
        self.clipped_points = self.stroke.points.len();
        self.lasso_parts.clear();
        let mut path: Vec<_> = self.stroke.points.iter().map(|p| [p.x, p.y]).collect();
        path.dedup();
        if path.len() < 3 || path.iter().flatten().any(|v| !v.is_finite()) {
            return;
        }
        for shape in symphony_vector::shape::from_polygons(vec![path], true) {
            let mesh = symphony_vector::fill::fill_mesh(&shape, Affine::IDENTITY);
            if !mesh.indices.is_empty() {
                self.lasso_parts.push((shape, mesh));
            }
        }
    }

    fn commit_lasso(mut self, s: &mut Session) {
        self.resolve_lasso();
        let Some(&sample) = self.stroke.points.first() else {
            return;
        };
        let mut parts = Vec::new();
        self.stroke.texture = None;
        self.stroke.points = Vec::new();
        for (shape, _) in self.lasso_parts {
            let mut part = self.stroke.clone();
            if !parts.is_empty() {
                part.id = s.doc.ids.fresh();
            }
            part.points = shape[0]
                .iter()
                .map(|&[x, y]| Point { x, y, ..sample })
                .collect();
            part.shape = shape;
            for &m in &self.echoes {
                parts.push(echoed(&part, m, s.doc.ids.fresh()));
            }
            parts.push(part);
        }
        s.commit_strokes(self.layer, self.frame, parts);
    }

    /// One clip per new batch of samples. On lift the simplified path can
    /// change without changing its length, so always check that final path.
    fn clip_colour(&mut self, s: &Session, finish: bool) {
        let Some(walls) = self.walls.as_mut() else {
            return;
        };
        if !finish && self.clipped_points == self.stroke.points.len() {
            return;
        }
        self.clipped_points = self.stroke.points.len();
        self.stroke.shape.clear();
        self.blocked = false;
        let Some(d) = s
            .doc
            .exposed(self.layer, self.frame)
            .and_then(|id| s.doc.drawings.get(&id))
        else {
            return;
        };
        let Some(mut mask) = walls.clip(&self.stroke, &d.strokes) else {
            return;
        };
        if finish && !mask.is_empty() {
            // Solid vector tips render their stored outline directly. Keep
            // the actual tip silhouette rather than replacing it by a ribbon.
            if let Some(tex) = self.stroke.texture.filter(|tex| tex.vector) {
                let tip = tex.tip.and_then(|key| s.doc.textures.get(&key));
                let stamped = symphony_vector::stamped::shared_outline(&self.stroke, &tex, tip);
                mask = symphony_vector::shape::split(&stamped, &mask)
                    .map(|(inside, _)| inside.into_iter().flatten().collect())
                    .unwrap_or_default();
            }
        }
        self.blocked = mask.is_empty();
        self.stroke.shape = mask;
    }
}

/// The copies the shown guides make of a mark made now (a line, an
/// erase, a fill), as moves in the canvas's scene units (guide units are
/// those times `framing`).
fn scene_echoes(s: &Session, framing: f32) -> Vec<Affine> {
    let (w, h) = (s.doc.settings.width as f32, s.doc.settings.height as f32);
    let k = framing.max(1e-6);
    let (into, out) = (Affine::scale(k, k), Affine::scale(1.0 / k, 1.0 / k));
    s.doc
        .guides
        .echoes([-w / 2.0, -h / 2.0, w / 2.0, h / 2.0])
        .into_iter()
        .map(|m| out.compose(m).compose(into))
        .collect()
}

/// The same copies as moves in drawing-local units (`to_local` takes
/// scene units there).
fn echo_moves(s: &Session, to_local: Affine, framing: f32) -> Vec<Affine> {
    let moves = scene_echoes(s, framing);
    let Some(back) = to_local.inverse().filter(|_| !moves.is_empty()) else {
        return Vec::new();
    };
    moves
        .iter()
        .map(|m| to_local.compose(*m).compose(back))
        .collect()
}

/// `stroke` moved by `m` (drawing-local), as a new line.
fn echoed(stroke: &Stroke, m: Affine, id: Id) -> Stroke {
    let mut copy = stroke.clone();
    copy.id = id;
    for p in &mut copy.points {
        (p.x, p.y) = m.apply(p.x, p.y);
    }
    for contour in &mut copy.shape {
        for q in contour.iter_mut() {
            let (x, y) = m.apply(q[0], q[1]);
            *q = [x, y];
        }
    }
    copy
}

/// Commit a finished line and the copies its guides make of it: vector
/// lines in one undo step, pixel lines painted one by one.
fn commit_with_echoes(s: &mut Session, state: &mut CanvasState, mut a: Active) {
    if a.lasso {
        return a.commit_lasso(s);
    }
    let pixel = pixel_stroke(s, &a.stroke);
    let mut strokes = Vec::with_capacity(1 + a.echoes.len());
    // A reflected line may meet completely different ink. Transform the
    // original path, never the mask that was built for the first side.
    if a.walls.is_some() {
        a.stroke.shape.clear();
    }
    let original = (!a.echoes.is_empty()).then(|| a.stroke.clone());
    let mut moves = std::mem::take(&mut a.echoes).into_iter();
    loop {
        a.clip_colour(s, true);
        if !a.blocked {
            if let Some(live) = a
                .live
                .take()
                .filter(|_| !pixel && a.stroke.shape.is_empty())
            {
                state.strokes.adopt(a.stroke.id, live);
            }
            strokes.push(a.stroke);
        }
        let Some(m) = moves.next() else {
            break;
        };
        a.live = None;
        a.stroke = echoed(original.as_ref().unwrap(), m, s.doc.ids.fresh());
    }
    if strokes.is_empty() {
        s.note("Start on the side of the line you want to colour.");
    } else if pixel {
        for stroke in strokes {
            s.paint_stroke(a.layer, a.frame, stroke);
        }
    } else {
        s.commit_strokes(a.layer, a.frame, strokes);
    }
}

#[derive(Clone, Copy)]
struct GuideSnap {
    start: [f32; 2],
    axis: Option<symphony_core::guide::Axis>,
    /// Canvas (scene) units to guide units.
    framing: f32,
    focal: f32,
    /// How far, in guide units, a line goes before it picks a direction.
    settle: f32,
    /// The direction picked with the arrow keys, if any.
    choice: Option<usize>,
}

impl GuideSnap {
    fn to_guide(self, (x, y): (f32, f32)) -> [f32; 2] {
        [x * self.framing, y * self.framing]
    }
    fn to_scene(self, p: [f32; 2]) -> (f32, f32) {
        (p[0] / self.framing, p[1] / self.framing)
    }
}

/// A point the pen reached (scene units), moved onto the guide direction
/// the line follows, once it has one.
fn guided(
    snap: &mut GuideSnap,
    guides: &symphony_core::guide::Guides,
    scene: (f32, f32),
) -> Option<(f32, f32)> {
    let q = snap.to_guide(scene);
    if snap.axis.is_none() {
        let d = [q[0] - snap.start[0], q[1] - snap.start[1]];
        if (d[0] * d[0] + d[1] * d[1]).sqrt() < snap.settle {
            return None;
        }
        snap.axis = guides.axis_at(snap.start, q, snap.focal, snap.choice);
    }
    snap.axis.map(|axis| snap.to_scene(axis.project(q)))
}

/// A line being dragged: start, end, the point a bend passes through
/// (while Alt is held), and the pen pressure it was started with.
#[derive(Clone, Copy)]
struct LineDraft {
    start: [f32; 2],
    end: [f32; 2],
    bend: Option<[f32; 2]>,
    pressure: f32,
    /// A line, or a closed shape dragged out from `start` to `end`.
    shape: crate::session::LineShape,
    /// Shift: a circle, a square, an equilateral triangle.
    even: bool,
    /// Alt: `start` is the shape's centre.
    centred: bool,
}

impl LineDraft {
    /// Follow the pen to `p`. A line: Shift snaps its angle, Alt bends it
    /// through the pen. A shape: Shift makes it even, Alt draws it from
    /// the centre.
    fn follow(&mut self, p: [f32; 2], shift: bool, alt: bool) {
        if self.shape != crate::session::LineShape::Line {
            self.end = p;
            self.even = shift;
            self.centred = alt;
        } else if alt {
            self.bend = Some(p);
        } else {
            self.end = if shift { snap_line(self.start, p) } else { p };
        }
    }
}

/// The Line tool's points for `shape` dragged from `start` to `end`
/// (screenshots draw with it, so they show what the tool makes).
pub fn shape_points(
    shape: crate::session::LineShape,
    start: [f32; 2],
    end: [f32; 2],
    even: bool,
    step: f32,
) -> Vec<Point> {
    let d = LineDraft {
        start,
        end,
        bend: None,
        pressure: 1.0,
        shape,
        even,
        centred: false,
    };
    line_points(&d, step)
}

/// A shape's box: left, top, right, bottom.
fn shape_box(d: &LineDraft) -> [f32; 4] {
    use crate::session::LineShape;
    let [sx, sy] = d.start;
    let (mut w, mut h) = (d.end[0] - sx, d.end[1] - sy);
    if d.even {
        let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
        // A triangle's height to width, when its sides are equal.
        let ratio = if d.shape == LineShape::Triangle {
            3f32.sqrt() / 2.0
        } else {
            1.0
        };
        if w.abs() * ratio >= h.abs() {
            h = sign(h) * w.abs() * ratio;
        } else {
            w = sign(w) * h.abs() / ratio;
        }
    }
    let (x0, y0, x1, y1) = if d.centred {
        (sx - w, sy - h, sx + w, sy + h)
    } else {
        (sx, sy, sx + w, sy + h)
    };
    [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
}

/// A closed outline through `corners`, a point about every `step`.
fn closed_outline(corners: &[[f32; 2]], step: f32) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for (i, &a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        let n = (((b[0] - a[0]).hypot(b[1] - a[1]) / step.max(1e-3)) as usize).clamp(1, 64);
        for k in 0..n {
            let t = k as f32 / n as f32;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    if let Some(&first) = out.first() {
        out.push(first);
    }
    out
}

/// `end` turned about `start` to the nearest multiple of 22.5 degrees
/// (so 45 and 90 too), keeping its distance.
fn snap_line(start: [f32; 2], end: [f32; 2]) -> [f32; 2] {
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let len = dx.hypot(dy);
    if len < 1e-6 {
        return end;
    }
    let step = std::f32::consts::PI / 8.0;
    let a = (dy.atan2(dx) / step).round() * step;
    [start[0] + a.cos() * len, start[1] + a.sin() * len]
}

/// The line's points: straight, or a curve through `bend` (a quadratic
/// whose middle passes through the bend point). Spaced about `step`.
/// The pen at `scene`, drawing-local, moved onto the guide direction
/// the stroke follows. When the stroke settles on a direction, the
/// points it already has move onto it too.
fn follow_guide(
    a: &mut Active,
    guides: &symphony_core::guide::Guides,
    scene: (f32, f32),
) -> (f32, f32) {
    let Some(snap) = a.guide.as_mut() else {
        return a.to_local.apply(scene.0, scene.1);
    };
    let settling = snap.axis.is_none();
    let Some(on) = guided(snap, guides, scene) else {
        return a.to_local.apply(scene.0, scene.1);
    };
    if settling {
        if let (Some(axis), Some(from_local)) = (snap.axis, a.to_local.inverse()) {
            for p in &mut a.stroke.points {
                let q = snap.to_guide(from_local.apply(p.x, p.y));
                let (x, y) = snap.to_scene(axis.project(q));
                (p.x, p.y) = a.to_local.apply(x, y);
            }
        }
    }
    a.to_local.apply(on.0, on.1)
}

/// Lines between art pixels (`size` drawing units) over the canvas, faint,
/// when a pixel is at least 6 points across on screen.
fn paint_pixel_grid(painter: &egui::Painter, local_to_screen: Affine, rect: Rect, size: f32) {
    let on_screen = size * scale_of(local_to_screen);
    let Some(inv) = local_to_screen.inverse().filter(|_| on_screen >= 6.0) else {
        return;
    };
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .map(|p| inv.apply(p.x, p.y));
    let lo = corners
        .iter()
        .fold([f32::MAX; 2], |a, p| [a[0].min(p.0), a[1].min(p.1)]);
    let hi = corners
        .iter()
        .fold([f32::MIN; 2], |a, p| [a[0].max(p.0), a[1].max(p.1)]);
    let (x0, x1) = ((lo[0] / size).floor() as i64, (hi[0] / size).ceil() as i64);
    let (y0, y1) = ((lo[1] / size).floor() as i64, (hi[1] / size).ceil() as i64);
    if x1 - x0 > 600 || y1 - y0 > 600 {
        return;
    }
    // Fainter while pixels are still small.
    let alpha = ((on_screen - 6.0) / 18.0).clamp(0.15, 0.45);
    let ink = EStroke::new(1.0, theme::LINE_STRONG.gamma_multiply(alpha));
    let at = |x: f32, y: f32| to_pos(local_to_screen.apply(x, y));
    let painter = painter.with_clip_rect(rect);
    for i in x0..=x1 {
        let x = i as f32 * size;
        painter.line_segment([at(x, lo[1]), at(x, hi[1])], ink);
    }
    for j in y0..=y1 {
        let y = j as f32 * size;
        painter.line_segment([at(lo[0], y), at(hi[0], y)], ink);
    }
}

/// A smoothed point moved onto the guide direction the line settled on:
/// the smoother can still let out a point it took before then.
fn onto_guide(snap: Option<&GuideSnap>, to_local: Affine, mut p: Point) -> Point {
    let (Some(snap), Some(back)) = (snap, to_local.inverse()) else {
        return p;
    };
    let Some(axis) = snap.axis else {
        return p;
    };
    let q = snap.to_guide(back.apply(p.x, p.y));
    let (x, y) = snap.to_scene(axis.project(q));
    (p.x, p.y) = to_local.apply(x, y);
    p
}

/// The Line tool: a straight line's end moved onto the straight guide
/// direction closest to it (not while Shift or Alt shape it).
fn guide_line_end(
    d: &mut LineDraft,
    snap: Option<&GuideSnap>,
    guides: &symphony_core::guide::Guides,
    to_local: Affine,
    scene: (f32, f32),
    shaped: bool,
) {
    use symphony_core::guide::Axis;
    let Some(snap) = snap.filter(|_| !shaped && d.shape == crate::session::LineShape::Line) else {
        return;
    };
    let q = snap.to_guide(scene);
    let far = (q[0] - snap.start[0]).hypot(q[1] - snap.start[1]) >= snap.settle;
    if let Some(axis @ Axis::Line { .. }) = guides
        .axis_at(snap.start, q, snap.focal, snap.choice)
        .filter(|_| far)
    {
        let (x, y) = snap.to_scene(axis.project(q));
        let (x, y) = to_local.apply(x, y);
        d.end = [x, y];
    }
}

fn line_points(d: &LineDraft, step: f32) -> Vec<Point> {
    use crate::session::LineShape;
    let point = |[x, y]: [f32; 2]| Point {
        x,
        y,
        pressure: d.pressure,
        width_offset: 0.0,
        pen: Default::default(),
    };
    if d.shape != LineShape::Line {
        let [x0, y0, x1, y1] = shape_box(d);
        // Too small to be a shape yet (a click): nothing to keep.
        if x1 - x0 < 1.0 && y1 - y0 < 1.0 {
            return vec![point(d.start)];
        }
        let outline = match d.shape {
            LineShape::Ellipse => {
                let (cx, cy, rx, ry) = (
                    (x0 + x1) / 2.0,
                    (y0 + y1) / 2.0,
                    (x1 - x0) / 2.0,
                    (y1 - y0) / 2.0,
                );
                let around = std::f32::consts::TAU * ((rx * rx + ry * ry) / 2.0).sqrt();
                let n = ((around / step.max(1e-3)) as usize).clamp(24, 192);
                (0..=n)
                    .map(|i| {
                        // From the top, so the stroke's ends meet out of the way.
                        let a = i as f32 / n as f32 * std::f32::consts::TAU
                            - std::f32::consts::FRAC_PI_2;
                        [cx + rx * a.cos(), cy + ry * a.sin()]
                    })
                    .collect()
            }
            LineShape::Rectangle => closed_outline(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], step),
            _ => closed_outline(&[[(x0 + x1) / 2.0, y0], [x1, y1], [x0, y1]], step),
        };
        return outline.into_iter().map(point).collect();
    }
    let [sx, sy] = d.start;
    let [ex, ey] = d.end;
    // Control point so the curve's midpoint lands on the bend point.
    let c = d
        .bend
        .map(|[bx, by]| [2.0 * bx - (sx + ex) / 2.0, 2.0 * by - (sy + ey) / 2.0]);
    let reach = (ex - sx).hypot(ey - sy) + c.map_or(0.0, |[cx, cy]| (cx - sx).hypot(cy - sy));
    let n = ((reach / step.max(1e-3)) as usize).clamp(1, 96);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let (x, y) = match c {
                Some([cx, cy]) => {
                    let u = 1.0 - t;
                    (
                        u * u * sx + 2.0 * u * t * cx + t * t * ex,
                        u * u * sy + 2.0 * u * t * cy + t * t * ey,
                    )
                }
                None => (sx + (ex - sx) * t, sy + (ey - sy) * t),
            };
            Point {
                x,
                y,
                pressure: d.pressure,
                width_offset: 0.0,
                pen: Default::default(),
            }
        })
        .collect()
}

impl CanvasState {
    /// Performance runs (SYMPHONY_PERF_NAV): keep zooming in and out, or
    /// panning around, as an artist navigating would.
    pub fn perf_navigate(&mut self, t: f32, how: &str) {
        match how {
            "zoom" => {
                self.zoom = (self.zoom * (1.0 + 0.025 * (t * 1.2).cos())).clamp(MIN_ZOOM, MAX_ZOOM)
            }
            "pan" => self.pan += Vec2::new((t * 0.9).cos(), (t * 0.7).sin()) * 6.0,
            _ => {}
        }
    }

    /// Where scene point (`x`, `y`) was on screen last frame (UI tests).
    #[cfg(test)]
    pub fn to_screen(&self, x: f32, y: f32) -> Pos2 {
        let m = self.last_view.inverse().unwrap_or(Affine::IDENTITY);
        let (sx, sy) = m.apply(x, y);
        Pos2::new(sx, sy)
    }

    /// Set the zoom (screen points per scene unit), e.g. from search.
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.fit_pending = false;
    }

    pub fn capture_wallpaper(&mut self, enabled: bool) {
        self.display.capture_wallpaper(enabled);
    }

    pub fn wallpaper_pixels(&self, session: &Session) -> Option<crate::wallpaper::CameraPixels> {
        self.display.wallpaper_pixels(session)
    }

    pub fn busy(&self) -> bool {
        self.active.is_some()
            || self.erasing.is_some()
            || self.line_edit.is_some()
            || self.select.busy()
    }

    /// Harmony's Reset View: centred, upright, and the stage fitted to the view.
    pub fn reset_view(&mut self) {
        self.pan = Vec2::ZERO;
        self.fit_pending = true;
        self.rotation = 0.0;
        self.display = Default::default();
    }

    pub fn rotate_by(&mut self, degrees: f32) {
        self.rotation = (self.rotation + degrees).rem_euclid(360.0);
    }

    /// Run a View action aimed at the mouse: zooming in or out keeps the
    /// point under the mouse in place when the mouse is over this canvas
    /// (like the scroll wheel); otherwise the view's centre stays.
    pub fn apply_at(&mut self, action: Action, pointer: Option<Pos2>) {
        let factor = match action {
            Action::ZoomIn => 1.25,
            Action::ZoomOut => 1.0 / 1.25,
            _ => return self.apply(action),
        };
        match (self.last_rect, pointer) {
            (Some(rect), Some(p)) if rect.contains(p) => zoom_at(self, rect, p, factor),
            _ => self.apply(action),
        }
    }

    /// Run a View action on this canvas (Harmony's View menu).
    pub fn apply(&mut self, action: Action) {
        match action {
            Action::ZoomIn => self.zoom = (self.zoom * 1.25).min(MAX_ZOOM),
            Action::ZoomOut => self.zoom = (self.zoom / 1.25).max(MIN_ZOOM),
            Action::RotateCw => self.rotate_by(ROTATE_STEP),
            Action::RotateCcw => self.rotate_by(-ROTATE_STEP),
            // 100%: one scene unit per screen point.
            Action::ResetZoom => self.zoom = 1.0,
            Action::ResetRotation => self.rotation = 0.0,
            Action::ResetPan => self.pan = Vec2::ZERO,
            Action::ResetView => self.reset_view(),
            Action::MirrorView => self.mirrored = !self.mirrored,
            _ => {}
        }
    }
}

/// The zoom that fits a `w` x `h` stage in `rect`, with a margin.
fn fit_zoom(rect: Rect, w: f32, h: f32) -> f32 {
    ((rect.width() - 64.0) / w)
        .min((rect.height() - 64.0) / h)
        .clamp(MIN_ZOOM, MAX_ZOOM)
}

/// Fixed viewport control for the selected drawing peg.
fn tilt_controls(ui: &mut egui::Ui, canvas: Rect, s: &mut Session) -> (bool, Vec<egui::Shape>) {
    use egui::Shape;
    if s.tool != Tool::Transform || canvas.width() < 114.0 || canvas.height() < 114.0 {
        return (false, Vec::new());
    }
    let Some(peg) = s.transform_peg(s.selected).filter(|peg| peg.tilt_enabled) else {
        return (false, Vec::new());
    };
    let mut angles = peg
        .tilt
        .as_ref()
        .map_or([0.0; 2], |tilt| [tilt[0].at(s.frame), tilt[1].at(s.frame)]);
    let mut roll = peg.rotation.at(s.frame);
    let centre = canvas.right_bottom() - Vec2::splat(57.0);
    let rect = Rect::from_center_size(centre, Vec2::splat(94.0));
    let response = ui.interact(rect, ui.scope_id().with("peg-orientation"), Sense::drag());
    let drag_id = response.id.with("axis");
    #[derive(Clone, Copy)]
    struct RingDrag {
        axis: usize,
        origin: Pos2,
        direction: Vec2,
        angles: [f32; 2],
        roll: f32,
    }

    let rotate = |[x, y, z]: [f32; 3], pitch: f32, yaw: f32| {
        let (sx, cx) = pitch.to_radians().sin_cos();
        let (sy, cy) = yaw.to_radians().sin_cos();
        let depth = y * sx + z * cx;
        [x * cy + depth * sy, y * cx - z * sx, depth * cy - x * sy]
    };
    // All three rings and the cube use the same local-to-peg basis.
    let orient = |[x, y, z]: [f32; 3], [pitch, yaw]: [f32; 2], roll: f32| {
        let xy = egui::emath::Rot2::from_angle(roll.to_radians()) * Vec2::new(x, y);
        rotate([xy.x, xy.y, z], pitch, yaw)
    };
    let held = response.dragged_by(egui::PointerButton::Primary)
        && ui.data(|data| {
            data.get_temp::<Option<RingDrag>>(drag_id)
                .flatten()
                .is_some()
        });
    let proximity = if held {
        1.0
    } else {
        ui.ctx().pointer_hover_pos().map_or(0.0, |p| {
            ((54.0 - p.distance(centre)) / 28.0).clamp(0.0, 1.0)
        })
    };
    let scale = 1.0 + 0.15 * proximity * proximity * (3.0 - 2.0 * proximity);
    let radius = 35.0 * scale;
    let ring_bases = |angles, roll| {
        [
            [[0.0, radius, 0.0], [0.0, 0.0, radius]],
            [[0.0, 0.0, radius], [radius, 0.0, 0.0]],
            [[radius, 0.0, 0.0], [0.0, radius, 0.0]],
        ]
        .map(|basis| basis.map(|p| orient(p, angles, roll)))
    };
    let ring_paths = |bases: [[[f32; 3]; 2]; 3]| {
        bases.map(|[[ax, ay, az], [bx, by, bz]]| {
            // Start edge-on so each half is one continuous arc. The first
            // half goes towards the viewer and is drawn above the cube.
            let phase = bz.atan2(az) + std::f32::consts::FRAC_PI_2;
            [0, 1].map(|half| {
                (0..=32)
                    .map(|i| {
                        let t = phase + (half * 32 + i) as f32 * std::f32::consts::PI / 32.0;
                        let (sin, cos) = t.sin_cos();
                        centre + Vec2::new(ax * cos + bx * sin, ay * cos + by * sin)
                    })
                    .collect::<Vec<_>>()
            })
        })
    };
    let bases = ring_bases(angles, roll);
    let rings = ring_paths(bases);
    let nearest = |p: Pos2| {
        rings
            .iter()
            .enumerate()
            .map(|(axis, arcs)| {
                (
                    axis,
                    arcs.iter()
                        .flatten()
                        .map(|q| p.distance_sq(*q))
                        .fold(f32::INFINITY, f32::min),
                )
            })
            .filter(|(_, distance)| *distance < 64.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(axis, _)| axis)
    };
    let hover = ui.ctx().pointer_hover_pos().and_then(nearest);
    // Freeze the screen direction and starting orientation at the grab.
    // Re-inverting the projected ellipse as the mouse crosses its centre
    // or an edge-on ring can turn a few pixels into a half-turn.
    if response.drag_started_by(egui::PointerButton::Primary) {
        let drag = ui
            .input(|input| input.pointer.press_origin())
            .and_then(|origin| {
                let axis = nearest(origin)?;
                let ring = &rings[axis];
                let samples: Vec<_> = ring
                    .iter()
                    .flat_map(|arc| arc.iter().take(32))
                    .copied()
                    .collect();
                let (index, _) = samples.iter().enumerate().min_by(|(_, a), (_, b)| {
                    origin.distance_sq(**a).total_cmp(&origin.distance_sq(**b))
                })?;
                let tangent = samples[(index + 1) % 64] - samples[(index + 63) % 64];
                let [[ax, ay, _], [bx, by, _]] = bases[axis];
                let a = Vec2::new(ax, ay);
                let b = Vec2::new(bx, by);
                let fallback = if a.length_sq() > b.length_sq() { -a } else { b };
                let direction = if tangent.length() > 0.75 {
                    tangent
                } else {
                    fallback
                };
                Some(RingDrag {
                    axis,
                    origin,
                    direction: direction.normalized(),
                    angles,
                    roll,
                })
            });
        ui.data_mut(|data| data.insert_temp(drag_id, drag));
    }
    let drag = ui
        .data(|data| data.get_temp::<Option<RingDrag>>(drag_id))
        .flatten();
    let active = drag.map(|drag| drag.axis);
    let locked = s.doc.column(s.selected).is_some_and(|column| column.locked);
    if let Some((drag, pointer)) = drag
        .filter(|_| !locked && response.dragged_by(egui::PointerButton::Primary))
        .zip(response.interact_pointer_pos())
    {
        let axis = drag.axis;
        let rotation = ((pointer - drag.origin).dot(drag.direction) / 35.0).to_degrees();
        {
            let (sin, cos) = rotation.to_radians().sin_cos();
            let columns = std::array::from_fn::<_, 3, _>(|column| {
                let mut p = [0.0; 3];
                if column == axis {
                    p[axis] = 1.0;
                } else {
                    p[column] = cos;
                    let next = (axis + 1) % 3;
                    let last = (axis + 2) % 3;
                    if column == next {
                        p[last] = sin;
                    } else {
                        p[next] = -sin;
                    }
                }
                orient(p, drag.angles, drag.roll)
            });
            let [x, y, z] = columns;
            let pitch = (-z[1]).atan2(z[0].hypot(z[2])).to_degrees();
            let (yaw, spin) = if z[0].hypot(z[2]) > 1e-5 {
                (z[0].atan2(z[2]).to_degrees(), x[1].atan2(y[1]).to_degrees())
            } else {
                ((-x[2]).atan2(x[0]).to_degrees(), 0.0)
            };
            // Equivalent Euler triples can differ by half a turn. Keep
            // the closest one to preserve continuity in keyed angles.
            let previous = [angles[0], angles[1], roll];
            let near = |candidate: [f32; 3]| {
                std::array::from_fn::<_, 3, _>(|i| {
                    previous[i] + (candidate[i] - previous[i] + 180.0).rem_euclid(360.0) - 180.0
                })
            };
            let direct = near([pitch, yaw, spin]);
            let alternate = near([180.0 - pitch, yaw + 180.0, spin + 180.0]);
            let distance = |values: [f32; 3]| {
                values
                    .into_iter()
                    .zip(previous)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f32>()
            };
            let [pitch, yaw, spin] = if distance(direct) <= distance(alternate) {
                direct
            } else {
                alternate
            };
            angles = [pitch, yaw];
            roll = spin;
            s.set_selected_peg_tilt(true, angles);
            s.adjust_peg(s.selected, |values| values.rotation = roll);
        }
    }
    let rings = if active.is_some() {
        ring_paths(ring_bases(angles, roll))
    } else {
        rings
    };
    let colours = [
        egui::Color32::from_rgb(235, 113, 117),
        egui::Color32::from_rgb(151, 206, 114),
        egui::Color32::from_rgb(111, 164, 240),
    ];
    let ring_shapes = |front: bool| {
        rings.iter().enumerate().map(move |(axis, ring)| {
            let highlighted = active.or(hover) == Some(axis);
            let opacity = if active.is_some_and(|held| held != axis) {
                if front {
                    0.23
                } else {
                    0.10
                }
            } else if front || highlighted {
                1.0
            } else {
                0.35
            };
            let colour = colours[axis].gamma_multiply(opacity);
            Shape::line(
                ring[usize::from(!front)].clone(),
                EStroke::new(if highlighted { 2.7 } else { 1.7 }, colour),
            )
        })
    };

    let mut shapes = vec![
        Shape::circle_filled(centre, 44.0, theme::GLASS_FLOATING.gamma_multiply(0.86)),
        Shape::circle_stroke(
            centre,
            44.0,
            EStroke::new(1.0, theme::TEXT_PRIMARY.gamma_multiply(0.56)),
        ),
    ];
    shapes.extend(ring_shapes(false));
    let half_size = 16.0 * scale;
    let cube = std::array::from_fn::<_, 8, _>(|i| {
        let point = [1, 2, 4].map(|bit| if i & bit == 0 { -half_size } else { half_size });
        let [x, y, z] = orient(point, angles, roll);
        (centre + Vec2::new(x, y), z)
    });
    let mut faces = [
        ([0, 1, 3, 2], 2, 0.58),
        ([4, 6, 7, 5], 2, 0.88),
        ([0, 4, 5, 1], 1, 0.58),
        ([2, 3, 7, 6], 1, 0.88),
        ([0, 2, 6, 4], 0, 0.58),
        ([1, 5, 7, 3], 0, 0.88),
    ];
    let depth = |face: [usize; 4]| face.iter().map(|&index| cube[index].1).sum::<f32>();
    faces.sort_by(|a, b| depth(b.0).total_cmp(&depth(a.0)));
    for (face, axis, shade) in faces {
        let mut points = face.map(|i| cube[i].0);
        let a = points[1] - points[0];
        let b = points[2] - points[0];
        let area = a.x * b.y - a.y * b.x;
        if area.abs() < 0.01 {
            continue;
        }
        if area < 0.0 {
            points.reverse();
        }
        shapes.push(Shape::convex_polygon(
            points.to_vec(),
            theme::BG_RAISED.lerp_to_gamma(colours[axis], shade),
            EStroke::new(0.9, theme::ACCENT_SELECT.gamma_multiply(0.82)),
        ));
    }
    shapes.extend(ring_shapes(true));
    shapes.push(Shape::circle_filled(centre, 2.0, theme::ACCENT_SELECT));
    let busy = response.contains_pointer() || response.dragged() || response.drag_stopped();
    if response.drag_stopped() {
        ui.data_mut(|data| data.remove::<Option<RingDrag>>(drag_id));
        if active.is_some() {
            s.end_gesture();
        }
    }
    response.on_hover_text(match hover {
        Some(0) => "Rotate the peg around X",
        Some(1) => "Rotate the peg around Y",
        Some(_) => "Rotate the peg around Z",
        None => "Drag an axis ring to rotate the peg",
    });
    (busy, shapes)
}

/// Scene units to screen points. The canvas rect places the centre.
fn view_transform(state: &CanvasState, rect: Rect) -> Affine {
    let c = rect.center() + state.pan;
    let scale = state.zoom * state.framing;
    let mirror = if state.mirrored { -1.0 } else { 1.0 };
    Affine::translate(c.x, c.y)
        .compose(Affine::scale(mirror, 1.0))
        .compose(Affine::rotate_deg(state.rotation))
        .compose(Affine::scale(scale, scale))
}

fn to_pos((x, y): (f32, f32)) -> Pos2 {
    Pos2::new(x, y)
}

/// Text being typed: where (drawing space of `layer` at `frame`), what,
/// and its letters' triangles for the live preview (by text and style).
struct TextDraft {
    layer: usize,
    frame: u32,
    transform: Affine,
    editing: Option<symphony_core::stroke::TextObject>,
    text: String,
    focus: bool,
    preview: Option<(
        String,
        crate::vector_import::TextStyle,
        std::sync::Arc<symphony_vector::Mesh>,
    )>,
}

/// Put the typed text in the drawing (nothing if it's empty).
fn commit_text(s: &mut Session, draft: TextDraft) {
    s.write_text(
        draft.layer,
        draft.frame,
        draft.transform,
        &draft.text,
        draft.editing.map(|object| object.id),
    );
}

/// The Text tool: a click starts text there; the letters show as they'll
/// be while you type in a small field beside them. Cmd+Enter or a click
/// elsewhere puts them in the drawing (one undo step); Esc cancels.
/// Switching tools, layers or frames finishes the text too.
#[allow(clippy::too_many_arguments)]
fn text_tool(
    ui: &mut egui::Ui,
    response: &egui::Response,
    painter: &egui::Painter,
    s: &mut Session,
    state: &mut CanvasState,
    view: Affine,
    layer_world: Affine,
    space: bool,
) {
    let elsewhere = state
        .text
        .as_ref()
        .is_some_and(|d| s.tool != Tool::Text || d.layer != s.selected || d.frame != s.frame);
    if elsewhere {
        if let Some(d) = state.text.take() {
            commit_text(s, d);
        }
    }
    if s.tool != Tool::Text {
        return;
    }
    let to_screen = view.compose(layer_world);
    if response.clicked() && !space {
        if let Some(d) = state.text.take() {
            commit_text(s, d);
        } else if let (Some(p), Some(back)) = (response.interact_pointer_pos(), to_screen.inverse())
        {
            let (x, y) = back.apply(p.x, p.y);
            let hit = s
                .doc
                .exposed(s.selected, s.frame)
                .and_then(|id| s.doc.drawings.get(&id))
                .and_then(|drawing| {
                    drawing
                        .text
                        .iter()
                        .rev()
                        .find(|object| {
                            let glyphs: Vec<_> = drawing
                                .strokes
                                .iter()
                                .filter(|stroke| {
                                    stroke.art == s.art && object.glyphs.contains(&stroke.id)
                                })
                                .collect();
                            if glyphs.len() != object.glyphs.len() {
                                return false;
                            }
                            symphony_vector::bounds_of(glyphs).is_some_and(|(lo, hi)| {
                                let margin = 5.0 / scale_of(to_screen).max(0.01);
                                x >= lo[0] - margin
                                    && x <= hi[0] + margin
                                    && y >= lo[1] - margin
                                    && y <= hi[1] + margin
                            })
                        })
                        .cloned()
                });
            if let Some(object) = &hit {
                s.text_style = object.style.clone();
            }
            state.text = Some(TextDraft {
                layer: s.selected,
                frame: s.frame,
                transform: hit
                    .as_ref()
                    .map_or(Affine::translate(x, y), |object| object.transform),
                text: hit
                    .as_ref()
                    .map_or_else(String::new, |object| object.text.clone()),
                editing: hit,
                focus: true,
                preview: None,
            });
        }
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    let Some(draft) = state.text.as_mut() else {
        return;
    };
    // The letters, as they'll be (rebuilt only when the text or style
    // changes).
    let stale = draft
        .preview
        .as_ref()
        .is_none_or(|(t, st, _)| *t != draft.text || *st != s.text_style);
    if stale {
        let mut mesh = symphony_vector::Mesh::default();
        for shape in crate::vector_import::text_shapes(&draft.text, &s.text_style) {
            let part = symphony_vector::fill::fill_mesh(&shape, Affine::IDENTITY);
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend(part.vertices);
            mesh.indices.extend(part.indices.iter().map(|i| i + base));
        }
        draft.preview = Some((
            draft.text.clone(),
            s.text_style.clone(),
            std::sync::Arc::new(mesh),
        ));
    }
    let m = to_screen.compose(draft.transform);
    let ink = {
        let swatch = draft
            .editing
            .as_ref()
            .and_then(|object| {
                let drawing = s.doc.exposed(draft.layer, draft.frame)?;
                let glyph = s
                    .doc
                    .drawings
                    .get(&drawing)?
                    .strokes
                    .iter()
                    .find(|stroke| object.glyphs.contains(&stroke.id))?;
                Some(glyph.swatch)
            })
            .unwrap_or(s.swatch);
        let [r, g, b, a] = s.doc.swatch_rgba(swatch);
        Color32::from_rgba_unmultiplied(r, g, b, a)
    };
    if let Some((_, _, mesh)) = &draft.preview {
        let mut out = egui::Mesh::default();
        for &[x, y] in &mesh.vertices {
            out.colored_vertex(to_pos(m.apply(x, y)), ink);
        }
        out.indices = mesh.indices.clone();
        painter.add(egui::Shape::mesh(out));
    }
    // Where the text starts.
    let anchor = to_pos(m.apply(0.0, 0.0));
    let line_h = (s.text_style.size * scale_of(m)).max(8.0);
    painter.line_segment(
        [anchor, anchor + Vec2::new(0.0, line_h)],
        EStroke::new(1.5, theme::ACCENT_SELECT),
    );
    // The typing field, just below the first line.
    let mut done = false;
    let mut cancel = false;
    egui::Area::new(egui::Id::unique("text-tool-field"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor + Vec2::new(0.0, line_h + 6.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // Taken before the field sees them (it would type a
                // newline for Cmd+Enter).
                ui.input_mut(|i| {
                    done = i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter);
                    cancel = i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                });
                let field = ui.add(
                    egui::TextEdit::multiline(&mut draft.text)
                        .desired_width(240.0)
                        .desired_rows(2)
                        .hint_text("Type text"),
                );
                if draft.focus {
                    field.request_focus();
                    draft.focus = false;
                }
                ui.label(
                    egui::RichText::new(if cfg!(target_os = "macos") {
                        "Cmd+Enter to finish, Esc to cancel"
                    } else {
                        "Ctrl+Enter to finish, Esc to cancel"
                    })
                    .font(theme::dense())
                    .color(theme::TEXT_SECONDARY),
                );
            });
        });
    if cancel {
        state.text = None;
    } else if done {
        if let Some(d) = state.text.take() {
            commit_text(s, d);
        }
    }
}

/// A drawing bent by its Mesh Warps, rebuilt only when the drawing (the
/// scene version) or the warp changed. Bent strokes get their own ids per
/// warp, so the line caches keep the unbent and bent shapes apart.
fn bent_drawing(
    cache: &mut std::collections::HashMap<
        Id,
        (u64, std::sync::Arc<symphony_core::stroke::Drawing>),
    >,
    version: u64,
    d: &symphony_core::stroke::Drawing,
    warp: &symphony_core::warp::Warp,
) -> std::sync::Arc<symphony_core::stroke::Drawing> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    version.hash(&mut h);
    warp.key().hash(&mut h);
    let key = h.finish();
    if let Some((k, bent)) = cache.get(&d.id) {
        if *k == key {
            return bent.clone();
        }
    }
    let mut bent = symphony_vector::bend::drawing(d, warp);
    let tag = (key >> 1) | (1 << 63);
    for st in &mut bent.strokes {
        st.id = Id(st.id.0 ^ tag);
    }
    for f in &mut bent.fills {
        f.id = Id(f.id.0 ^ tag);
    }
    let bent = std::sync::Arc::new(bent);
    cache.insert(d.id, (key, bent.clone()));
    bent
}

/// A drawing's lines as seen on a camera-facing layer, in step with
/// `Drawing::strokes`: `Some` for a line carried onto the facing plane
/// (drawn with the facing transform), `None` for one drawn as it is.
type FacingStrokes = Vec<Option<Stroke>>;

/// A key for a projection: the scene version and the exact path matrix.
fn projection_key(version: u64, path: Affine) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    version.hash(&mut h);
    for v in [path.a, path.b, path.c, path.d, path.tx, path.ty] {
        v.to_bits().hash(&mut h);
    }
    h.finish()
}

/// `st` carried onto a facing plane. A plain line's id is tagged by `key`:
/// its mesh cache trusts ids while the scene is unedited, so each
/// projection needs its own (as with bent drawings). Textured lines keep
/// their id: their caches are keyed by content, and the id is what shows
/// the previous image while a new one renders.
fn project_tagged(st: &Stroke, plane: Affine, facing: Affine, key: u64) -> Option<Stroke> {
    let (projected, _) = symphony_vector::projected_stroke(st, plane, Some(facing));
    let std::borrow::Cow::Owned(mut projected) = projected else {
        return None;
    };
    if projected.texture.is_none() {
        projected.id = Id(st.id.0 ^ ((key >> 1) | (1 << 63)));
    }
    Some(projected)
}

/// The lines of `d` on a camera-facing layer, rebuilt only when the
/// drawing (the scene version) or the plane / facing matrices change, so
/// an unchanged frame clones nothing and a changed one never reuses a
/// stale line mesh. `plane` and `facing` are without the view's pan and
/// zoom, so panning never rebuilds them.
fn facing_strokes(
    cache: &mut std::collections::HashMap<(usize, Id), (u64, std::sync::Arc<FacingStrokes>)>,
    version: u64,
    layer: usize,
    d: &symphony_core::stroke::Drawing,
    plane: Affine,
    facing: Affine,
) -> std::sync::Arc<FacingStrokes> {
    let key = facing
        .inverse()
        .map_or(0, |inverse| projection_key(version, inverse.compose(plane)));
    if let Some((k, strokes)) = cache.get(&(layer, d.id)) {
        if *k == key && strokes.len() == d.strokes.len() {
            return strokes.clone();
        }
    }
    let strokes: FacingStrokes = d
        .strokes
        .iter()
        .map(|st| project_tagged(st, plane, facing, key))
        .collect();
    let strokes = std::sync::Arc::new(strokes);
    cache.insert((layer, d.id), (key, strokes.clone()));
    strokes
}

fn paint_stroke(
    painter: &egui::Painter,
    cache: &mut super::textured::Cache,
    textures: &std::collections::BTreeMap<u64, symphony_core::stroke::Texture>,
    stroke: &Stroke,
    colour: Color32,
    m: Affine,
) {
    if let Some(tex) = stroke.texture.filter(|t| t.vector) {
        cache.paint_stamped(painter, textures, stroke, &tex, colour, m);
        return;
    }
    if let Some(tex) = &stroke.texture {
        cache.paint(painter.ctx(), painter, textures, stroke, tex, colour, m);
        return;
    }
    cache.vectors.paint(painter, stroke, colour, m);
}

/// The swatch's dynamics, when it has any that do something.
fn active_dynamics(s: &Session, swatch: Id) -> Option<&symphony_core::dynamics::Dynamics> {
    s.doc
        .palette
        .get(swatch)
        .and_then(|sw| sw.dynamics.as_deref())
        .filter(|d| d.is_active())
}

/// A key for a varying dynamic colour's corner colours: the swatch's
/// colour and dynamics, and the frame and turn only when they matter.
fn colour_key(base: [u8; 4], d: &symphony_core::dynamics::Dynamics, frame: u32, turn: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    struct Feed<'a>(&'a mut std::collections::hash_map::DefaultHasher);
    impl std::fmt::Write for Feed<'_> {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            s.hash(self.0);
            Ok(())
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    base.hash(&mut h);
    let _ = std::fmt::Write::write_fmt(&mut Feed(&mut h), format_args!("{d:?}"));
    if d.uses_frame() {
        frame.hash(&mut h);
    }
    if d.uses_pose() {
        turn.to_bits().hash(&mut h);
    }
    h.finish() | 1
}

/// Paint a line in its swatch's colour, with its dynamics at this frame
/// and turn (`fade` dims the sketch). A colour that changes along the line
/// is coloured corner by corner; textured lines take the colour at their
/// middle on the canvas (the render colours them pixel by pixel).
fn paint_inked(
    painter: &egui::Painter,
    cache: &mut super::textured::Cache,
    s: &Session,
    st: &Stroke,
    m: Affine,
    turn: f32,
    fade: f32,
) {
    use symphony_core::dynamics::{stroke_colour, StrokePaint};
    let base = s.doc.swatch_rgba(st.swatch);
    let flat =
        |[r, g, b, a]: [u8; 4]| Color32::from_rgba_unmultiplied(r, g, b, a).gamma_multiply(fade);
    let Some(d) = active_dynamics(s, st.swatch) else {
        paint_stroke(painter, cache, &s.doc.textures, st, flat(base), m);
        return;
    };
    let frame = s.frame;
    if let Some(c) = stroke_colour(st, base, d, st.swatch, frame, turn) {
        paint_stroke(painter, cache, &s.doc.textures, st, flat(c), m);
        return;
    }
    if st.texture.is_some() {
        let paint = StrokePaint::new(st, base, d, st.swatch, frame, turn);
        let middle = st
            .points
            .get(st.points.len() / 2)
            .map_or([0.0, 0.0], |p| [p.x, p.y]);
        paint_stroke(
            painter,
            cache,
            &s.doc.textures,
            st,
            flat(paint.at(middle)),
            m,
        );
        return;
    }
    let make = || StrokePaint::new(st, base, d, st.swatch, frame, turn);
    let ink = super::vector_cache::Ink::Varying(super::vector_cache::Varying {
        key: colour_key(base, d, frame, turn),
        paint: &make,
        fade,
    });
    cache.vectors.paint_ink(painter, st, ink, m);
}

/// A paint zone's colour, with its swatch's dynamics (one per zone).
fn fill_ink(s: &Session, f: &symphony_core::stroke::Fill, turn: f32, fade: f32) -> Color32 {
    let base = s.doc.swatch_rgba(f.swatch);
    let [r, g, b, a] = match active_dynamics(s, f.swatch) {
        Some(d) => {
            let ring = f.contours.first().map(Vec::as_slice).unwrap_or(&[]);
            let n = ring.len().max(1) as f32;
            let centre = ring
                .iter()
                .fold([0.0, 0.0], |c, p| [c[0] + p[0] / n, c[1] + p[1] / n]);
            symphony_core::dynamics::fill_colour(base, d, f.id, f.swatch, centre, s.frame, turn)
        }
        None => base,
    };
    Color32::from_rgba_unmultiplied(r, g, b, a).gamma_multiply(fade)
}

/// Black bars: the ring between the frame (`w` x `h`, centred) and the
/// opening `outline` (scaled by `k`). Each opening point pairs with the
/// matching point of the opening stretched to the frame (so straight edges
/// meet straight edges), and each rounded corner is filled with a fan from
/// the frame's corner. `outline` runs corner by corner (top-right,
/// bottom-right, bottom-left, top-left), the same number of points each.
fn bars_mesh(
    outline: &[[f32; 2]],
    w: f32,
    h: f32,
    k: f32,
    to_screen: impl Fn(f32, f32) -> Pos2,
) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    let n = outline.len() as u32;
    let (ow, oh) = outline.iter().fold((0.0f32, 0.0f32), |(a, b), p| {
        (a.max(p[0].abs() * k), b.max(p[1].abs() * k))
    });
    let (sx, sy) = (w / 2.0 / ow.max(1e-6), h / 2.0 / oh.max(1e-6));
    for p in outline {
        let (x, y) = (p[0] * k, p[1] * k);
        mesh.colored_vertex(to_screen(x, y), Color32::BLACK);
        mesh.colored_vertex(to_screen(x * sx, y * sy), Color32::BLACK);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b, c, d) = (2 * i, 2 * i + 1, 2 * j, 2 * j + 1);
        mesh.add_triangle(a, b, d);
        mesh.add_triangle(a, d, c);
    }
    // Rounded corners: fan from the frame corner over the stretched arc.
    let per = n / 4;
    if per > 1 {
        for (q, (cx, cy)) in [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)]
            .into_iter()
            .enumerate()
        {
            let v = mesh.vertices.len() as u32;
            mesh.colored_vertex(to_screen(cx * w / 2.0, cy * h / 2.0), Color32::BLACK);
            let start = q as u32 * per;
            for i in start..start + per - 1 {
                mesh.add_triangle(2 * i + 1, 2 * (i + 1) + 1, v);
            }
        }
    }
    egui::Shape::mesh(mesh)
}

/// When there's no native pen backend, egui's pointer becomes pen samples (E4.2).
pub fn pointer_samples(ctx: &egui::Context) -> Vec<PenSample> {
    ctx.input(|i| {
        let Some(pos) = i.pointer.latest_pos() else {
            return Vec::new();
        };
        let phase = if i.pointer.primary_pressed() {
            Phase::Down
        } else if i.pointer.primary_released() {
            Phase::Up
        } else if i.pointer.primary_down() {
            Phase::Move
        } else {
            Phase::Hover
        };
        vec![PenSample {
            x: pos.x as f64,
            y: pos.y as f64,
            pressure: if phase == Phase::Hover { 0.0 } else { 1.0 },
            tilt_x: 0.0,
            tilt_y: 0.0,
            rotation: 0.0,
            tangential: 0.0,
            phase,
            tool: PenTool::Mouse,
            buttons: 0,
            time: i.time,
        }]
    })
}

/// Rotate View steps 30 degrees, like an animation table (D3.5a).
pub const ROTATE_STEP: f32 = 30.0;

fn dense_label(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(
        egui::RichText::new(text.into())
            .font(theme::dense())
            .color(theme::TEXT_SECONDARY),
    );
}

fn edit_onion_skin(
    ui: &mut egui::Ui,
    response: &egui::Response,
    s: &mut Session,
    transform: Affine,
    navigating: bool,
) {
    let Some((_, side)) = s.onion.alignment_edit else {
        return;
    };
    if navigating || !response.dragged_by(egui::PointerButton::Primary) {
        return;
    }
    let Some(inverse) = transform.inverse() else {
        return;
    };
    let delta = response.drag_delta();
    if ui.input(|input| input.modifiers.shift) {
        let (before, after) = s.onion_drawings();
        let drawing = if side == 0 { before } else { after };
        let Some((lo, hi)) = drawing
            .first()
            .and_then(|id| s.doc.drawings.get(id))
            .and_then(select::drawing_bounds)
        else {
            return;
        };
        let Some(pointer) = response.interact_pointer_pos() else {
            return;
        };
        let pivot = ((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
        let alignment = &mut s.onion.alignment[side];
        let centre = alignment.transform().apply(pivot.0, pivot.1);
        let local = |p: Pos2| {
            let (x, y) = inverse.apply(p.x, p.y);
            Vec2::new(x - centre.0, y - centre.1)
        };
        let (previous, current) = (local(pointer - delta), local(pointer));
        alignment.rotation = (alignment.rotation
            + (previous.x * current.y - previous.y * current.x)
                .atan2(previous.dot(current))
                .to_degrees())
        .rem_euclid(360.0);
        let moved = alignment.transform().apply(pivot.0, pivot.1);
        alignment.offset[0] += centre.0 - moved.0;
        alignment.offset[1] += centre.1 - moved.1;
    } else {
        let (x, y) = inverse.apply(delta.x, delta.y);
        let alignment = &mut s.onion.alignment[side];
        alignment.offset[0] += x - inverse.tx;
        alignment.offset[1] += y - inverse.ty;
    }
}

fn onion_shifted(s: &Session) -> bool {
    s.onion.alignment != [crate::session::OnionAlignment::default(); 2]
}

/// Top toolbar (D3.5a): display options, here onion skin.
fn top_toolbar(
    ui: &mut egui::Ui,
    s: &mut Session,
    profile: Profile,
    drawing_only: bool,
    render_effects: &mut bool,
    still_workspace: bool,
) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(theme::CARD_PAD, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::secondary_toolbar(ui);
                let width = ui.available_width();
                let aligning = s.onion.alignment_edit.is_some();
                let onion_room = if still_workspace {0.} else if aligning {340.} else {135.};
                let art_room = if s.overlay_underlay {175.} else {120.};
                let mut controls = |ui: &mut egui::Ui, compact: bool| {
                    if !still_workspace {
                        onion_toolbar(ui, s, profile, drawing_only);
                    }
                    if compact {
                        ui.horizontal(|ui| art_layer_toolbar(ui, s, profile));
                    } else {
                        art_layer_toolbar(ui, s, profile);
                    }
                    let mut display = |ui: &mut egui::Ui| {
                        if !drawing_only {
                            bars_menu(ui, s);
                            widgets::toggle_button(ui, render_effects, "Render effects")
                                .on_hover_text("Preview Camera effects. Turn off to position the unprocessed artwork.");
                        }
                    };
                    let display_room = if drawing_only { 100. } else { 285. };
                    let fits = symphony_ui::adaptive::past(
                        ui.ctx(),
                        egui::Id::unique(("camera-display-fits", drawing_only)),
                        ui.available_width(),
                        display_room,
                    );
                    if !compact && !fits {
                        ui.menu_button("More…", &mut display);
                    } else {
                        display(ui);
                    }
                };
                // The bar folds into View… and More… at breakpoints that
                // hold steady while near them, and fades into its new
                // shape instead of jumping.
                let folded = !symphony_ui::adaptive::past(
                    ui.ctx(),
                    egui::Id::unique(("camera-bar-fits", drawing_only)),
                    width,
                    onion_room + art_room + 68.,
                );
                symphony_ui::adaptive::fade_on_change(
                    ui,
                    egui::Id::unique(("camera-bar-fade", drawing_only)),
                    u64::from(folded),
                );
                if folded {
                    ui.menu_button("View…", |ui| controls(ui, true));
                } else {
                    controls(ui, false);
                }
                if drawing_only && symphony_ui::adaptive::wider(ui, "drawing-only-note", 222.) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        dense_label(ui, "Selected drawing only, without pegs");
                    });
                }
            });
        });
}

fn onion_toolbar(ui: &mut egui::Ui, s: &mut Session, profile: Profile, drawing_only: bool) {
    let tip = keymap::tooltip(profile, Action::ToggleOnionSkin);
    if icons::button(ui, Icon::Onion, s.onion.on, true, &tip).clicked() {
        s.toggle_onion();
    }
    // The details live in a small menu, so the bar keeps its
    // room for view and drawing controls.
    let summary = if s.onion.on {
        format!(
            "{} | {}{}",
            s.onion.before,
            s.onion.after,
            if onion_shifted(s) { " · Adjusted" } else { "" }
        )
    } else {
        "Off".to_owned()
    };
    let settings = ui
        .button(egui::RichText::new(summary).font(theme::dense()))
        .on_hover_text("Onion skin settings");
    egui::Popup::menu(&settings)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(220.0);
            let counts: [(&str, Action, Action, bool); 2] = [
                (
                    "Previous drawings",
                    Action::OnionLessPrevious,
                    Action::OnionMorePrevious,
                    true,
                ),
                (
                    "Next drawings",
                    Action::OnionLessNext,
                    Action::OnionMoreNext,
                    false,
                ),
            ];
            for (label, less, more, before) in counts {
                ui.horizontal(|ui| {
                    dense_label(ui, label);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let n = if before {
                            s.onion.before
                        } else {
                            s.onion.after
                        };
                        if icons::button(
                            ui,
                            Icon::Plus,
                            false,
                            n < 9,
                            &keymap::tooltip(profile, more),
                        )
                        .clicked()
                        {
                            s.onion_step(before, 1);
                        }
                        dense_label(ui, n.to_string());
                        if icons::button(
                            ui,
                            Icon::Minus,
                            false,
                            n > 0,
                            &keymap::tooltip(profile, less),
                        )
                        .clicked()
                        {
                            s.onion_step(before, -1);
                        }
                    });
                });
            }
            let mut percent = s.onion.opacity * 100.0;
            if symphony_ui::widgets::precise_slider(
                ui,
                egui::Slider::new(&mut percent, 5.0..=100.0)
                    .step_by(1.0)
                    .suffix("%")
                    .text("Opacity"),
            )
            .changed()
            {
                s.onion.opacity = percent / 100.0;
            }
            ui.separator();
            if ui
                .add_enabled(
                    s.onion.before + s.onion.after > 0,
                    egui::Button::new("Align onion skins"),
                )
                .on_disabled_hover_text("Show a previous or next drawing first")
                .clicked()
            {
                s.begin_onion_alignment();
                ui.close();
            }
            if ui
                .add_enabled(onion_shifted(s), egui::Button::new("Reset alignment"))
                .clicked()
            {
                s.onion.alignment = Default::default();
            }
            if drawing_only {
                ui.separator();
                ui.checkbox(&mut s.light_table, "Light table")
                    .on_hover_text("Show the other layers' drawings faintly");
            }
        });
    if let Some((original, mut side)) = s.onion.alignment_edit {
        let enter = !ui.ctx().text_edit_focused()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let escape =
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        ui.separator();
        ui.add_enabled_ui(s.onion.before > 0, |ui| {
            ui.selectable_value(&mut side, 0, "Previous")
        });
        ui.add_enabled_ui(s.onion.after > 0, |ui| {
            ui.selectable_value(&mut side, 1, "Next")
        });
        let done = ui
            .button("Done")
            .on_hover_text("Drag to move, Shift-drag to rotate. Enter to finish.");
        if escape {
            s.onion.alignment = original;
            s.onion.alignment_edit = None;
        } else if enter || done.clicked() {
            s.onion.alignment_edit = None;
        } else {
            s.onion.alignment_edit = Some((original, side));
        }
    }
    ui.add_space(10.0);
}

/// Black bars over the camera frame: rounded edges or a cinematic shape.
/// They're part of the picture, so exports draw them too.
fn bars_menu(ui: &mut egui::Ui, s: &mut Session) {
    let mut bars = s.doc.settings.bars;
    let label = if bars.on { "Bars: on" } else { "Bars" };
    ui.menu_button(label, |ui| {
        ui.set_min_width(220.0);
        widgets::checkbox(ui, &mut bars.on, "Black bars");
        ui.add_enabled_ui(bars.on, |ui| {
            ui.add_space(4.0);
            dense_label(ui, "Shape");
            for (aspect, name) in [
                (0.0, "Frame (rounded edges only)"),
                (1.85, "Cinematic 1.85"),
                (2.39, "Cinematic 2.39"),
            ] {
                widgets::radio_value(ui, &mut bars.aspect, aspect, name);
            }
            ui.add_space(4.0);
            ui.add(egui::Slider::new(&mut bars.radius, 0.0..=200.0).text("Corner radius"));
        });
        dense_label(ui, "Bars are part of the picture: exports draw them too.");
    })
    .response
    .on_hover_text("Black bars over the camera frame");
    s.set_bars(bars);
}

/// Harmony's Art Layer toolbar: preview all, then the art layers back to
/// front as Harmony lists them (Overlay and Underlay only when enabled).
fn art_layer_toolbar(ui: &mut egui::Ui, s: &mut Session, profile: Profile) {
    use crate::session::art_name;
    // Turning the preference off leaves nothing on a hidden art layer.
    if !s.overlay_underlay && matches!(s.art, ArtLayer::Overlay | ArtLayer::Underlay) {
        s.set_art(ArtLayer::LineArt);
    }
    ui.separator();
    let tip = keymap::tooltip(profile, Action::PreviewArtLayers);
    if icons::button(ui, Icon::ArtPreview, s.art_preview, true, &tip).clicked() {
        s.art_preview = !s.art_preview;
    }
    let mut layers = vec![
        (ArtLayer::LineArt, Icon::ArtLine),
        (ArtLayer::ColourArt, Icon::ArtColour),
    ];
    if s.overlay_underlay {
        layers.insert(0, (ArtLayer::Overlay, Icon::ArtOverlay));
        layers.push((ArtLayer::Underlay, Icon::ArtUnderlay));
    }
    // The Sketch art layer (a Symphony addition): under everything.
    layers.push((ArtLayer::Sketch, Icon::ArtSketch));
    for (art, icon) in layers {
        let key = match art {
            ArtLayer::LineArt | ArtLayer::ColourArt => Some(Action::SwitchLineColourArt),
            ArtLayer::Overlay | ArtLayer::Underlay => Some(Action::SwitchOverlayUnderlay),
            ArtLayer::Sketch => None,
        };
        let shortcut = key.map(|k| keymap::label(profile, k)).unwrap_or_default();
        let tip = if art == ArtLayer::Sketch {
            "Sketch: rough drawing under the other art layers. It shows faintly while you \
             ink and colour, and is left out of exports unless you include it."
                .to_owned()
        } else if shortcut.is_empty() {
            art_name(art).to_owned()
        } else {
            format!("{} ({shortcut} switches)", art_name(art))
        };
        if icons::button(ui, icon, s.art == art, true, &tip).clicked() {
            s.set_art(art);
        }
    }
    ui.add_space(10.0);
}

/// Bottom toolbar (D3.5a): navigation.
fn bottom_toolbar(ui: &mut egui::Ui, state: &mut CanvasState, profile: Profile) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(theme::CARD_PAD, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::secondary_toolbar(ui);
                let mut zoom = state.zoom;
                egui::ComboBox::from_id_salt(ui.scope_id().with("zoom"))
                    .width(72.0)
                    .selected_text(format!("{:.0}%", state.zoom * 100.0))
                    .show_ui(ui, |ui| {
                        for z in [0.25, 0.5, 1.0, 2.0, 4.0, 8.0] {
                            ui.selectable_value(&mut zoom, z, format!("{:.0}%", z * 100.0));
                        }
                    })
                    .response
                    // Screen readers announce it as "Zoom".
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Zoom"));
                state.zoom = zoom;
                ui.add_space(8.0);
                ui.menu_button("Reset", |ui| {
                    for (label, action) in [
                        ("Reset zoom", Action::ResetZoom),
                        ("Reset rotation", Action::ResetRotation),
                        ("Reset pan", Action::ResetPan),
                    ] {
                        if ui
                            .add(
                                egui::Button::new(label)
                                    .shortcut_text(keymap::label(profile, action)),
                            )
                            .clicked()
                        {
                            state.apply(action);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Reset zoom, rotation or pan separately");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if icons::button(
                        ui,
                        Icon::Fit,
                        false,
                        true,
                        &keymap::tooltip(profile, Action::ResetView),
                    )
                    .clicked()
                    {
                        state.apply(Action::ResetView);
                    }
                    if icons::button(
                        ui,
                        Icon::RotateRight,
                        false,
                        true,
                        &keymap::tooltip(profile, Action::RotateCw),
                    )
                    .clicked()
                    {
                        state.apply(Action::RotateCw);
                    }
                    if icons::button(
                        ui,
                        Icon::RotateLeft,
                        false,
                        true,
                        &keymap::tooltip(profile, Action::RotateCcw),
                    )
                    .clicked()
                    {
                        state.apply(Action::RotateCcw);
                    }
                    if state.mirrored {
                        dense_label(ui, "Mirrored".to_owned());
                    }
                    if state.rotation != 0.0 {
                        dense_label(ui, format!("{:.0} deg", state.rotation));
                    }
                });
            });
        });
}

pub fn ui(
    ui: &mut egui::Ui,
    s: &mut Session,
    state: &mut CanvasState,
    samples: &[PenSample],
    drawing_only: bool,
    profile: Profile,
) {
    top_toolbar(
        ui,
        s,
        profile,
        drawing_only,
        &mut state.render_effects,
        state.still_workspace,
    );
    let canvas_size = ui.available_size() - Vec2::new(0.0, theme::TAB_ROW);
    let (response, painter) = ui.allocate_painter(canvas_size, Sense::click_and_drag());
    let rect = response.rect;
    let painter = painter.with_clip_rect(rect);
    state.strokes.begin_frame(ui.ctx());
    state.strokes.vectors.set_version(s.doc.version);
    let (w, h) = (s.doc.settings.width as f32, s.doc.settings.height as f32);

    state.framing = if drawing_only {
        1.0
    } else {
        s.doc.camera_scale(s.frame)
    };

    // Navigation (before drawing, so this frame already shows the result).
    let (space, shift, zoom_delta, scroll, alt) = ui.input(|i| {
        (
            i.key_down(egui::Key::Space),
            i.modifiers.shift,
            i.zoom_delta(),
            i.smooth_scroll_delta,
            i.modifiers.alt,
        )
    });
    // Symphony profile: a held letter turns the wheel (or a drag) into a
    // value control instead of panning or drawing (adjust.rs).
    let adjusting = (profile == Profile::Symphony
        && (response.contains_pointer()
            || response.dragged()
            || crate::adjust::shot_held().is_some()))
    .then(|| crate::adjust::held(ui.ctx()))
    .flatten()
    .filter(|adjust| !state.still_workspace || *adjust != crate::adjust::Adjust::Frame);
    let middle = response.dragged_by(egui::PointerButton::Middle);
    let navigating = adjusting.is_none()
        && (space || middle || s.tool == Tool::Hand && s.onion.alignment_edit.is_none());
    if adjusting.is_none() && state.adjust_tail {
        state.adjust_tail = scroll != Vec2::ZERO;
    }
    // A tool's key held over the view (tool_hold.rs): the wheel sizes a
    // drawing tool, zooms with Zoom and turns the view with Hand; the drag
    // still uses the tool.
    let sizing = (adjusting.is_none()
        && profile == Profile::Symphony
        && response.contains_pointer()
        && crate::tool_hold::key_down(ui.ctx()))
    .then(|| held_tool_wheel(s.tool))
    .flatten();
    if sizing.is_none() {
        state.sized = false;
    }
    if let Some(what) = adjusting {
        state.adjust_tail = true;
        // A drag is one step per 8 points right or up.
        let drag = response.drag_delta();
        let steps = wheel_notches(ui) + (drag.x - drag.y) / 8.0;
        let pointer = response.hover_pos().unwrap_or(rect.center());
        if steps != 0.0 {
            adjust(ui.ctx(), state, s, rect, pointer, what, steps);
            crate::adjust::mark_used(ui.ctx());
        }
        let hint = !crate::adjust::used(ui.ctx());
        adjust_readout(ui, s, state, pointer, what, hint);
    } else if let Some(what) = sizing {
        state.adjust_tail = true;
        let steps = wheel_notches(ui);
        let pointer = response.hover_pos().unwrap_or(rect.center());
        if steps != 0.0 {
            adjust(ui.ctx(), state, s, rect, pointer, what, steps);
            crate::tool_hold::mark_resized(ui.ctx());
            state.sized = true;
        }
        if state.sized {
            adjust_readout(ui, s, state, pointer, what, false);
        }
    } else if (response.hovered() || response.dragged()) && !state.adjust_tail {
        if let Some(p) = response.hover_pos() {
            if zoom_delta != 1.0 {
                zoom_at(state, rect, p, zoom_delta);
            }
        }
        if scroll != Vec2::ZERO && zoom_delta == 1.0 {
            state.pan += scroll;
        }
    }
    if response.dragged() && navigating {
        if (space || middle) && shift {
            // Rotate around the view centre by the angle the pointer swept.
            if let Some(p) = response.interact_pointer_pos() {
                let c = rect.center() + state.pan;
                let (a, b) = (p - response.drag_delta() - c, p - c);
                state.rotate_by((b.y.atan2(b.x) - a.y.atan2(a.x)).to_degrees());
            }
        } else {
            state.pan += response.drag_delta();
        }
    }
    if s.tool == Tool::Zoom && response.clicked() {
        if let Some(p) = response.interact_pointer_pos() {
            zoom_at(state, rect, p, if alt { 0.8 } else { 1.25 });
        }
    }
    // Scrubby zoom: drag right or up to zoom in around where the drag
    // began (a pen has no wheel).
    if s.tool == Tool::Zoom
        && adjusting.is_none()
        && response.dragged_by(egui::PointerButton::Primary)
    {
        if let Some(at) = ui.input(|i| i.pointer.press_origin()) {
            let d = response.drag_delta();
            zoom_at(state, rect, at, 1.01_f32.powf(d.x - d.y));
        }
    }

    if state.fit_pending && rect.width() > 80.0 && rect.height() > 80.0 {
        state.zoom = fit_zoom(rect, w, h);
        state.fit_pending = false;
    }
    let view = view_transform(state, rect);
    state.last_view = view.inverse().unwrap_or(Affine::IDENTITY);
    state.last_rect = Some(rect);
    let px = 1.0 / scale_of(view).max(1e-6);

    let aligning = !state.still_workspace && s.onion.alignment_edit.is_some();
    // The in-between match editor takes the canvas's clicks while open.
    let matching = !state.still_workspace && s.match_edit.is_some();
    let navigating_now = aligning
        || matching
        || navigating
        || adjusting.is_some()
        || response.drag_stopped_by(egui::PointerButton::Middle);
    let (tilt_busy, tilt_overlay) = if navigating_now {
        (false, Vec::new())
    } else {
        tilt_controls(ui, rect, s)
    };

    let show_surround = drawing_only || s.doc.settings.bars.is_off();
    // D4.2: neutral surround. D3.10: the stage is paper with a soft shadow.
    let colours = s.colours;
    // The view's corners are rounded like its panel; the stage stays sharp.
    painter.rect_filled(
        rect,
        f32::from(theme::BODY_RADIUS),
        if show_surround {
            CanvasColours::get(colours.surround)
        } else {
            Color32::BLACK
        },
    );
    let (w, h) = (w / state.framing, h / state.framing);
    let corners = [
        (-w / 2.0, -h / 2.0),
        (w / 2.0, -h / 2.0),
        (w / 2.0, h / 2.0),
        (-w / 2.0, h / 2.0),
    ]
    .map(|(x, y)| to_pos(view.apply(x, y)));
    if drawing_only && state.rotation == 0.0 {
        let stage = Rect::from_two_pos(corners[0], corners[2]);
        let shadow = egui::Shadow {
            offset: [0, 10],
            blur: 36,
            spread: 0,
            color: theme::SHADOW,
        };
        painter.add(shadow.as_shape(stage, 0));
    }
    painter.add(egui::Shape::convex_polygon(
        corners.to_vec(),
        CanvasColours::get(colours.stage),
        EStroke::NONE,
    ));

    let colour = |s: &Session, swatch: Id| {
        let [r, g, b, a] = s.doc.swatch_rgba(swatch);
        Color32::from_rgba_unmultiplied(r, g, b, a)
    };

    // Use the same depth projection as the rendered stage for ink and hit tests.
    // Drawing tools work in local coordinates. Transform previews the same
    // peg orientation that Camera uses without applying camera framing.
    let drawing_peg = (drawing_only && s.tool == Tool::Transform)
        .then(|| s.transform_peg_id(s.selected))
        .flatten()
        .and_then(|id| s.transform_peg(s.selected).map(|peg| (id, peg)));
    let projected_layer = if drawing_only {
        Some(drawing_peg.map_or(Affine::IDENTITY, |(id, peg)| {
            s.doc.graph.peg_transform(id, peg, s.frame)
        }))
    } else {
        s.doc
            .layers
            .get(s.selected)
            .and_then(|layer| s.doc.camera_transform(layer.node, s.frame))
    };
    let drawing_front = drawing_peg
        .filter(|(_, peg)| peg.tilt_enabled && peg.face_camera)
        .map(|(id, peg)| {
            let mut front = peg.clone();
            front.tilt_enabled = false;
            s.doc.graph.peg_transform(id, &front, s.frame)
        });
    let layer_world = projected_layer.unwrap_or(Affine::IDENTITY);

    if aligning {
        edit_onion_skin(ui, &response, s, view.compose(layer_world), navigating);
    }

    // Onion skin: neighbouring drawings of the selected layer, tinted.
    if !state.still_workspace && s.onion.on && projected_layer.is_some() {
        let (before, after) = s.onion_drawings();
        let tints = [
            CanvasColours::get(colours.onion_before),
            CanvasColours::get(colours.onion_after),
        ];
        for ((list, tint), alignment) in [(before, tints[0]), (after, tints[1])]
            .into_iter()
            .zip(s.onion.alignment)
        {
            let transform = view.compose(layer_world).compose(alignment.transform());
            for (k, d) in list.iter().enumerate().rev() {
                let alpha = s.onion.opacity.clamp(0.05, 1.0) / (k as f32 + 1.0);
                if let Some(dr) = s.doc.drawings.get(d) {
                    // Paint first, faint, so the tinted drawing reads whole.
                    for f in &dr.fills {
                        state.strokes.vectors.paint_fill(
                            &painter,
                            f,
                            tint.gamma_multiply(alpha * 0.35),
                            transform,
                        );
                    }
                    for st in dr
                        .strokes
                        .iter()
                        .filter(|st| st.kind != StrokeKind::Invisible)
                    {
                        paint_stroke(
                            &painter,
                            &mut state.strokes,
                            &s.doc.textures,
                            st,
                            tint.gamma_multiply(alpha),
                            transform,
                        );
                    }
                }
            }
        }
    }

    // Light table (Drawing view): the other layers' drawings at this frame,
    // washed out behind the one being drawn, placed where they sit
    // relative to it.
    if drawing_only && s.light_table {
        let own = projected_layer.and_then(|m| m.inverse());
        let wash = theme::TEXT_SECONDARY.gamma_multiply(0.4);
        for (i, layer) in s.doc.layers.iter().enumerate() {
            if i == s.selected || !s.layer_visible(i) {
                continue;
            }
            let (Some(d), Some(world)) = (
                s.doc.exposed(i, s.frame),
                s.doc.camera_transform(layer.node, s.frame),
            ) else {
                continue;
            };
            let rel = own.map_or(world, |inv| inv.compose(world));
            if let Some(dr) = s.doc.drawings.get(&d) {
                for f in &dr.fills {
                    state.strokes.vectors.paint_fill(
                        &painter,
                        f,
                        wash.gamma_multiply(0.4),
                        view.compose(rel),
                    );
                }
                for st in dr
                    .strokes
                    .iter()
                    .filter(|st| st.kind != StrokeKind::Invisible)
                {
                    paint_stroke(
                        &painter,
                        &mut state.strokes,
                        &s.doc.textures,
                        st,
                        wash,
                        view.compose(rel),
                    );
                }
            }
        }
    }

    // Collect the graph once for both the draft artwork and the effects check.
    use symphony_core::graph::RenderCommand;
    let camera_commands = if drawing_only {
        None
    } else {
        s.doc
            .graph
            .render_commands(s.doc.display, &s.doc.xsheet, s.frame)
            .ok()
    };
    // Drawings bent by Mesh Warps: (drawing, its warp).
    // (drawing, its warp, projection for both vector and raster artwork)
    let mut warps: Vec<(Id, std::sync::Arc<symphony_core::warp::Warp>, Affine)> = Vec::new();
    let mut facing_planes = Vec::new();
    if let Some(front) = drawing_front {
        facing_planes.push((s.selected, front));
    }
    let items: Vec<select::Item> = if drawing_only {
        s.doc
            .exposed(s.selected, s.frame)
            .map(|d| vec![(s.selected, d, layer_world)])
            .unwrap_or_default()
    } else {
        camera_commands
            .iter()
            .flatten()
            .filter_map(|command| {
                let RenderCommand::Drawing(item) = command else {
                    return None;
                };
                if item.matte_pass {
                    return None;
                }
                let layer = s.doc.layers.iter().position(|l| l.node == item.node)?;
                let plane = s.doc.project_plane(s.frame, item.depth)?;
                let transform = plane.compose(item.image_transform.unwrap_or(item.transform));
                if item.image_transform.is_some() && item.warp.is_none() {
                    facing_planes.push((layer, plane.compose(item.transform)));
                }
                if let Some(w) = &item.warp {
                    warps.push((item.drawing, w.clone(), plane));
                }
                Some((layer, item.drawing, transform))
            })
            .collect()
    };
    // Plain artwork uses cached GPU geometry. Effects go through an
    // independent stage-sized raster cache when the preview is enabled.
    let preview = state.select.preview.filter(|_| s.tool == Tool::Select);
    // The Camera's own settings (depth of field, light, look) need the
    // rendered picture too.
    let raw_only = drawing_only
        || !state.render_effects
        || (!s.doc.camera.active()
            && camera_commands.as_ref().is_some_and(|commands| {
                commands
                    .iter()
                    .all(|c| matches!(c, RenderCommand::Drawing(_)))
            }));
    let raw_art = raw_only || show_surround;
    if raw_art {
        state
            .bent
            .retain(|d, _| warps.iter().any(|(w, _, _)| w == d));
        state.facing.retain(|(layer, d), _| {
            facing_planes.iter().any(|(l, _)| l == layer)
                && items.iter().any(|(l, i, _)| l == layer && i == d)
        });
        for (layer, d, m) in &items {
            let Some(original) = s.doc.drawings.get(d) else {
                continue;
            };
            // How far the pegs turn this drawing (for Shine).
            let turn = symphony_core::dynamics::turn_of(*m);
            let world = view.compose(*m);
            let image_world = warps
                .iter()
                .find(|(w, _, _)| w == d)
                .and_then(|(_, warp, stage)| {
                    Some(view.compose(*stage).compose(warp.raster_transform()?))
                })
                .unwrap_or(world);
            if let Some(img) = original.image {
                state
                    .strokes
                    .vectors
                    .paint_image(&painter, &s.doc, img, image_world, false);
            }
            // Pixel paint, over the picture and under the lines.
            let sharp = s.doc.settings.pixel_art.on;
            for tile in &original.paint {
                state
                    .strokes
                    .vectors
                    .paint_image(&painter, &s.doc, *tile, image_world, sharp);
            }
            // Under a Mesh Warp: the bent copy, drawn with the warp's
            // outer transform (on the same plane).
            let bent_copy;
            let (dr, local) = match warps.iter().find(|(w, _, _)| w == d) {
                Some((_, warp, stage)) => {
                    bent_copy = bent_drawing(&mut state.bent, s.doc.version, original, warp);
                    (&*bent_copy, stage.compose(warp.outer()))
                }
                None => (original, *m),
            };
            let world = view.compose(local);
            // A camera-facing layer: its lines carried onto the facing
            // plane, cached (never re-projected on an unchanged frame).
            let facing = facing_planes
                .iter()
                .find(|(index, _)| index == layer)
                .map(|(_, f)| *f);
            let facing_lines = facing
                .map(|f| facing_strokes(&mut state.facing, s.doc.version, *layer, dr, local, f));
            // The sketch always shows (faint unless it's being drawn on).
            let sketch = s.sketch_opacity();
            for art in ArtLayer::STACK {
                if !s.shows_art(art, drawing_only) {
                    continue;
                }
                let fade = if art == ArtLayer::Sketch { sketch } else { 1.0 };
                for f in dr.fills.iter().filter(|f| f.art == art) {
                    // Selected zones follow the Select tool's live preview.
                    let transform = match preview {
                        Some(l)
                            if s.selection.drawing == Some(*d)
                                && s.selection.strokes.contains(&f.id) =>
                        {
                            world.compose(l)
                        }
                        _ => world,
                    };
                    state.strokes.vectors.paint_fill(
                        &painter,
                        f,
                        fill_ink(s, f, turn, fade),
                        transform,
                    );
                }
                for (index, st) in dr
                    .strokes
                    .iter()
                    .enumerate()
                    .filter(|(_, st)| st.art == art && st.kind != StrokeKind::Invisible)
                    .filter(|(_, st)| {
                        !state
                            .text
                            .as_ref()
                            .and_then(|draft| draft.editing.as_ref())
                            .is_some_and(|object| object.glyphs.contains(&st.id))
                    })
                {
                    let previewed = preview.filter(|_| {
                        s.selection.drawing == Some(*d) && s.selection.strokes.contains(&st.id)
                    });
                    // Facing Camera: the cached projection, or (while the
                    // Select preview moves it) one for this preview only.
                    let live;
                    let (line, transform) = match (facing, previewed) {
                        (Some(f), Some(l)) => {
                            let plane = local.compose(l);
                            let key = f
                                .inverse()
                                .map_or(0, |inv| projection_key(s.doc.version, inv.compose(plane)));
                            live = project_tagged(st, plane, f, key);
                            match &live {
                                Some(p) => (p, view.compose(f)),
                                None => (st, view.compose(plane)),
                            }
                        }
                        (Some(f), None) => match facing_lines
                            .as_ref()
                            .and_then(|lines| lines.get(index))
                            .and_then(Option::as_ref)
                        {
                            Some(p) => (p, view.compose(f)),
                            None => (st, world),
                        },
                        (None, Some(l)) => (st, world.compose(l)),
                        (None, None) => (st, world),
                    };
                    paint_inked(&painter, &mut state.strokes, s, line, transform, turn, fade);
                }
            }
        }
    }
    if !raw_only {
        if show_surround {
            // The raw pass is a positioning aid outside the stage. Cover its
            // inside portion before painting the composited stage texture.
            painter.add(egui::Shape::convex_polygon(
                corners.to_vec(),
                CanvasColours::get(colours.stage),
                EStroke::NONE,
            ));
        }
        let hidden_text = state.text.as_ref().and_then(|draft| {
            let drawing = s.doc.exposed(draft.layer, draft.frame)?;
            let object = draft.editing.as_ref()?;
            Some((drawing, object.glyphs.clone()))
        });
        if !state
            .display
            .paint(&painter, s, corners, preview, hidden_text)
        {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Couldn’t render the Display output.",
                theme::body(),
                theme::TEXT_PRIMARY,
            );
        }
    }
    if s.show_strokes {
        for (_, d, m) in &items {
            let Some(dr) = s.doc.drawings.get(d) else {
                continue;
            };
            let world = view.compose(*m);
            for st in dr.strokes.iter().filter(|st| {
                st.kind == StrokeKind::Invisible
                    && (!drawing_only || s.art_preview || st.art == s.art)
            }) {
                let transform = match preview {
                    Some(l)
                        if s.selection.drawing == Some(*d)
                            && s.selection.strokes.contains(&st.id) =>
                    {
                        world.compose(l)
                    }
                    _ => world,
                };
                painter.add(egui::Shape::line(
                    st.points
                        .iter()
                        .map(|p| to_pos(transform.apply(p.x, p.y)))
                        .collect(),
                    EStroke::new(1.0, theme::ACCENT_SELECT),
                ));
            }
        }
    }
    // Line Editor: the picked points, as dots; Esc clears them.
    if s.tool == Tool::LineEditor {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            s.line_points.clear();
        }
        if let Some(d) = s
            .doc
            .exposed(s.selected, s.frame)
            .and_then(|d| s.doc.drawings.get(&d))
        {
            let m = view.compose(layer_world);
            for (id, i) in &s.line_points {
                let Some(p) = d.strokes.iter().find(|st| st.id == *id).and_then(|st| {
                    if st.shape.is_empty() {
                        st.points.get(*i).map(|p| [p.x, p.y])
                    } else {
                        st.shape.iter().flatten().nth(*i).copied()
                    }
                }) else {
                    continue;
                };
                let at = to_pos(m.apply(p[0], p[1]));
                painter.circle_filled(at, 4.5, theme::BG_BASE);
                painter.circle_filled(at, 3.0, theme::ACCENT_SELECT);
            }
        }
    }
    if drawing_only {
        super::rig_edit::draw_rest_guide(&painter, s, view);
    }
    state.select.camera_space = !drawing_only;
    // A chart lives in the space its follower moves in (its parent's;
    // the stage when it drives nothing). Camera shows that through the
    // camera; Drawing shows the selected drawing's own space, so a chart
    // is seen there through the inverse of where that drawing is.
    let to_local = drawing_only
        .then(|| {
            s.doc
                .layers
                .get(s.selected)
                .and_then(|layer| s.doc.graph.world_transform(layer.node, s.frame).ok())
                .and_then(|world| world.inverse())
                .map(|to_local| view.compose(layer_world).compose(to_local))
        })
        .flatten();
    let chart_space = |s: &Session, chart: symphony_core::graph::NodeId| {
        let follower = s.chart_follower(chart);
        if drawing_only {
            let parent = follower.map_or(Some(Affine::IDENTITY), |peg| {
                s.doc.graph.world_transform(peg, s.frame).ok()
            })?;
            to_local.map(|m| m.compose(parent))
        } else {
            s.doc
                .chart_camera_transform(follower, s.frame)
                .map(|plane| view.compose(plane))
        }
    };
    if matching {
        super::tween_edit::ui(ui, &response, &painter, s, view.compose(layer_world));
    }
    let chart_busy = !tilt_busy
        && !navigating_now
        && super::chart_edit::ui(
            ui,
            &response,
            &painter,
            s,
            &mut state.chart_edit,
            chart_space,
        );
    // A code node's @point settings, dragged on the picture.
    let code_busy = !tilt_busy
        && !navigating_now
        && !chart_busy
        && !drawing_only
        && super::code_handles::ui(ui, &response, &painter, s, &mut state.code_handles, view);
    let warp_busy = !tilt_busy
        && !navigating_now
        && !chart_busy
        && !code_busy
        && super::warp_edit::ui(ui, &response, &painter, s, &mut state.warp_edit, view);
    let rig_busy = if !tilt_busy && !navigating_now && !drawing_only {
        super::rig_edit::ui(ui, &response, &painter, s, &mut state.rig_edit, view)
    } else {
        super::rig_edit::finish(s, &mut state.rig_edit);
        false
    };
    if matches!(s.tool, Tool::Select | Tool::Transform)
        && !navigating_now
        && !warp_busy
        && !code_busy
        && !chart_busy
        && !tilt_busy
        && !rig_busy
    {
        select::ui(ui, &response, &painter, s, &mut state.select, view, &items);
    } else {
        state.select.hover = None;
    }
    if !navigating_now && matches!(s.tool, Tool::Select | Tool::LineEditor) {
        let can_reduce = s.can_reduce_points();
        let has_points = s.tool == Tool::Select && s.has_selected_points();
        if can_reduce || has_points {
            response.context_menu(|ui| {
                if has_points {
                    ui.checkbox(&mut s.show_selected_points, "Show selected points");
                }
                if can_reduce {
                    ui.menu_button("Reduce stroke points", |ui| {
                        ui.add(
                            egui::DragValue::new(&mut s.point_reduction)
                                .range(0.1..=30.0)
                                .speed(0.1)
                                .prefix("Tolerance ")
                                .suffix(" px"),
                        );
                        if ui.button("Reduce points").clicked() {
                            s.reduce_points();
                            ui.close();
                        }
                    });
                }
            });
        }
    }
    if let Some(a) = state
        .active
        .as_ref()
        .filter(|a| a.stroke.kind == StrokeKind::Invisible)
    {
        if let Some(back) = a.to_local.inverse() {
            let pts: Vec<Pos2> = a
                .stroke
                .points
                .iter()
                .map(|p| to_pos(view.compose(back).apply(p.x, p.y)))
                .collect();
            painter.add(egui::Shape::line(
                pts,
                EStroke::new(1.5, theme::ACCENT_SELECT),
            ));
        }
    }
    // Reserve the artwork's place below camera bars, but fill it only after
    // this frame's pen samples arrive. Include the release frame while
    // the committed artwork is still waiting for its first repaint.
    let lasso_slot = (state.active.as_ref().is_some_and(|a| a.lasso)
        || (s.tool == Tool::Brush && s.lasso_fill && !samples.is_empty()))
    .then(|| painter.add(egui::Shape::Noop));
    let show_lasso = |a: &mut Active, s: &Session| {
        let Some(slot) = lasso_slot else { return };
        let Some(back) = a.to_local.inverse() else {
            return;
        };
        a.resolve_lasso();
        let transform = view.compose(back);
        let ink = colour(s, a.stroke.swatch);
        let mut shapes = Vec::new();
        for m in std::iter::once(transform).chain(a.echoes.iter().map(|e| transform.compose(*e))) {
            if a.lasso_parts.is_empty() && a.stroke.points.len() < 3 {
                let pts = a
                    .stroke
                    .points
                    .iter()
                    .map(|p| to_pos(m.apply(p.x, p.y)))
                    .collect();
                shapes.push(egui::Shape::line(pts, EStroke::new(1., ink)));
            }
            for (_, mesh) in &a.lasso_parts {
                let mut fill = egui::Mesh::default();
                for &[x, y] in &mesh.vertices {
                    fill.colored_vertex(to_pos(m.apply(x, y)), ink);
                }
                fill.indices.clone_from(&mesh.indices);
                shapes.push(egui::Shape::mesh(fill));
            }
        }
        painter.set(slot, egui::Shape::Vec(shapes));
    };
    if let Some(a) = state.active.as_mut().filter(|a| !a.lasso) {
        // Deposit stationary spray at a fixed rate, independent of refresh rate.
        if a.stroke
            .texture
            .is_some_and(|t| t.medium == symphony_core::stroke::Medium::Airbrush)
        {
            let now = ui.input(|i| i.time);
            let clock = a.spray_clock.get_or_insert(now);
            let ticks = ((now - *clock) * 30.).floor().clamp(0., 4.) as usize;
            if ticks > 0 {
                *clock += ticks as f64 / 30.;
                if now - *clock > 0.2 {
                    *clock = now;
                }
                if let Some(pt) = a.stroke.points.last().copied() {
                    a.stroke.points.extend(std::iter::repeat_n(pt, ticks));
                }
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
        a.clip_colour(s, false);
    }
    if let Some(a) = state
        .active
        .as_mut()
        .filter(|a| !a.lasso && !a.blocked && a.stroke.kind != StrokeKind::Invisible)
    {
        if let Some(back) = a.to_local.inverse() {
            let m = view.compose(back);
            let ink = colour(s, a.stroke.swatch);
            // The copies the guides will make, as thin lines while drawing.
            let width =
                ((a.stroke.min_width + a.stroke.max_width) * 0.5 * scale_of(m)).clamp(1.0, 6.0);
            for e in &a.echoes {
                let at = m.compose(*e);
                let pts: Vec<Pos2> = a
                    .stroke
                    .points
                    .iter()
                    .map(|p| to_pos(at.apply(p.x, p.y)))
                    .collect();
                painter.add(egui::Shape::line(
                    pts,
                    EStroke::new(width, ink.gamma_multiply(0.85)),
                ));
            }
            let turn = items
                .iter()
                .find(|(l, _, _)| *l == s.selected)
                .map_or(0.0, |(_, _, m)| symphony_core::dynamics::turn_of(*m));
            match a.stroke.texture {
                Some(tex) if tex.medium == symphony_core::stroke::Medium::Smear => {
                    let pts = a
                        .stroke
                        .points
                        .iter()
                        .map(|p| to_pos(m.apply(p.x, p.y)))
                        .collect();
                    painter.add(egui::Shape::line(
                        pts,
                        EStroke::new(1., Color32::from_white_alpha(130)),
                    ));
                }
                // Textured: stamp only the new part each frame.
                Some(tex) => super::textured::Live::paint(
                    &mut a.live,
                    ui.ctx(),
                    &painter,
                    &s.doc.textures,
                    &a.stroke,
                    &tex,
                    ink,
                    m,
                ),
                // The line being drawn shows its dynamic colours as it goes.
                None => {
                    let base = s.doc.swatch_rgba(a.stroke.swatch);
                    match active_dynamics(s, a.stroke.swatch) {
                        Some(d) => match symphony_core::dynamics::stroke_colour(
                            &a.stroke,
                            base,
                            d,
                            a.stroke.swatch,
                            s.frame,
                            turn,
                        ) {
                            Some([r, g, b, alpha]) => state.strokes.vectors.paint_live(
                                &painter,
                                &a.stroke,
                                super::vector_cache::Ink::Flat(Color32::from_rgba_unmultiplied(
                                    r, g, b, alpha,
                                )),
                                m,
                            ),
                            None => {
                                let stroke = &a.stroke;
                                let make = || {
                                    symphony_core::dynamics::StrokePaint::new(
                                        stroke,
                                        base,
                                        d,
                                        stroke.swatch,
                                        s.frame,
                                        turn,
                                    )
                                };
                                state.strokes.vectors.paint_live(
                                    &painter,
                                    stroke,
                                    super::vector_cache::Ink::Varying(
                                        super::vector_cache::Varying {
                                            key: colour_key(base, d, s.frame, turn),
                                            paint: &make,
                                            fade: 1.0,
                                        },
                                    ),
                                    m,
                                )
                            }
                        },
                        None => state.strokes.vectors.paint_live(
                            &painter,
                            &a.stroke,
                            super::vector_cache::Ink::Flat(ink),
                            m,
                        ),
                    }
                }
            }
        }
    }

    // The scene's black bars, over the artwork, as export draws them.
    if !drawing_only {
        let settings = &s.doc.settings;
        let (sw, sh) = (settings.width as f32, settings.height as f32);
        if let Some(outline) = settings.bars.outline(sw, sh) {
            let k = 1.0 / state.framing;
            painter.add(bars_mesh(&outline, sw * k, sh * k, k, |x, y| {
                to_pos(view.apply(x, y))
            }));
        }
    }

    text_tool(
        ui,
        &response,
        &painter,
        s,
        state,
        view,
        layer_world,
        navigating_now,
    );

    // Pixel art: the grid of art pixels on the drawing, once they're big
    // enough on screen to tell apart.
    let art = s.doc.settings.pixel_art;
    if art.on
        && s.pixel_brush
        && matches!(s.tool, Tool::Brush | Tool::Line | Tool::Eraser)
        && projected_layer.is_some()
    {
        paint_pixel_grid(
            &painter,
            view.compose(layer_world),
            rect,
            art.size.max(1) as f32,
        );
    }

    // Pen input.
    let zoom_factor = ui.ctx().zoom_factor();
    let draws = matches!(
        s.tool,
        Tool::Brush
            | Tool::Line
            | Tool::Pencil
            | Tool::Eraser
            | Tool::Paint
            | Tool::CloseGap
            | Tool::Dropper
            | Tool::LineEditor
    ) && !navigating_now
        && projected_layer.is_some();
    let locked = s.doc.column(s.selected).is_some_and(|c| c.locked);
    // Lines follow the drawing guides (Brush, Pencil and Line, as in
    // Harmony), when they're shown and snapping is on.
    let guide_snap = (s.doc.guides.snap
        && s.doc.guides.visible()
        && matches!(s.tool, Tool::Brush | Tool::Pencil | Tool::Line))
    .then(|| (state.framing, s.guide_focal()));
    for sm in samples {
        let pos = Pos2::new(sm.x as f32 / zoom_factor, sm.y as f32 / zoom_factor);
        let (sx, sy) = state.last_view.apply(pos.x, pos.y);
        let erasing = sm.tool == PenTool::Eraser || s.tool == Tool::Eraser;
        match sm.phase {
            Phase::Down
                if draws
                    && (!locked || (!erasing && s.tool == Tool::Dropper))
                    && (response.hovered() || response.contains_pointer())
                    && rect.contains(pos) =>
            {
                let Some(to_local) = layer_world.inverse() else {
                    continue;
                };
                let local_px = px / scale_of(layer_world).max(1e-6);
                let (lx, ly) = to_local.apply(sx, sy);
                if !erasing && s.tool == Tool::Paint {
                    // The fill and its guide copies (symmetry, pattern)
                    // undo together.
                    let before = s.history.steps();
                    s.paint_at(s.selected, s.frame, lx, ly, local_px);
                    for m in echo_moves(s, to_local, state.framing) {
                        let (ex, ey) = m.apply(lx, ly);
                        s.paint_at(s.selected, s.frame, ex, ey, local_px);
                    }
                    let made = s.history.steps().saturating_sub(before);
                    s.history.join_last(made, "Paint");
                    continue;
                }
                if !erasing && s.tool == Tool::Dropper {
                    s.pick_colour(drawing_only, lx, ly, local_px);
                    continue;
                }
                if !erasing && s.tool == Tool::LineEditor {
                    let Some(drawing) = s.doc.exposed(s.selected, s.frame) else {
                        continue;
                    };
                    let mode = if shift {
                        LineMode::Select
                    } else if !s.line_points.is_empty() {
                        LineMode::MoveSelected
                    } else if s.line_sculpt == crate::session::LineSculpt::Push {
                        LineMode::Push
                    } else {
                        LineMode::Sculpt(s.line_sculpt)
                    };
                    if mode == LineMode::Select {
                        let r =
                            s.line_edit_radius * size_unit(s, px) / scale_of(layer_world).max(1e-6);
                        s.line_select(drawing, [lx, ly], r);
                    }
                    state.line_edit = Some(LineDrag {
                        drawing,
                        to_local,
                        last: [lx, ly],
                        mode,
                        moved: false,
                        local_px,
                    });
                    continue;
                }
                if erasing {
                    let targets = eraser_targets(s, &items, layer_world);
                    if !targets.is_empty() {
                        let echoes = scene_echoes(s, state.framing);
                        state.erasing = Some(Erasing {
                            targets,
                            last: vec![None; echoes.len() + 1],
                            echoes,
                        });
                        let r = eraser_radius(s, sm.pressure) * size_unit(s, px);
                        erase_at(s, state, (sx, sy), r);
                    }
                } else {
                    let settings = if s.tool == Tool::Pencil {
                        s.pencil
                    } else {
                        s.brush
                    };
                    let kind = match s.tool {
                        Tool::Pencil => StrokeKind::Pencil,
                        Tool::CloseGap => StrokeKind::Invisible,
                        _ => StrokeKind::Brush,
                    };
                    // A textured brush brings its tip and grain into the
                    // scene, so the scene keeps working on any machine.
                    if let (Some(tex), StrokeKind::Brush) = (settings.texture, kind) {
                        for k in [tex.tip, tex.grain].into_iter().flatten() {
                            crate::brush_import::ensure_texture(&mut s.doc, k);
                        }
                    }
                    let (x, y) = to_local.apply(sx, sy);
                    let p = Point {
                        x,
                        y,
                        pressure: pressure_curve(sm.pressure, s.pressure_gamma),
                        width_offset: 0.0,
                        pen: symphony_core::stroke::Pen::from_tilt(
                            sm.tilt_x,
                            sm.tilt_y,
                            sm.rotation,
                        ),
                    };
                    let mut smoother = Smoother::new(settings.smoothing)
                        .with_stabilization(settings.stabilization.radius() * local_px)
                        .with_corner_preservation(settings.preserve_corners);
                    let first = smoother.push(p, 0.0).unwrap_or(p);
                    // Sizes are scene units by default, so zooming in makes
                    // the brush look bigger, as on paper. With "Brush size
                    // follows zoom" they are screen points instead.
                    let k = size_unit(s, px) / scale_of(layer_world).max(1e-6);
                    state.active = Some(Active {
                        spray_clock: None,
                        lasso_parts: Vec::new(),
                        lasso: s.lasso_fill && s.tool == Tool::Brush,
                        walls: (s.colour_inside_lines
                            && !(s.lasso_fill && s.tool == Tool::Brush)
                            && s.art == ArtLayer::ColourArt
                            && matches!(s.tool, Tool::Brush | Tool::Pencil))
                        .then(Default::default),
                        clipped_points: 0,
                        blocked: false,
                        layer: s.selected,
                        frame: s.frame,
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
                        stencil: settings.stencil.filter(|_| {
                            kind != StrokeKind::Invisible && settings.texture.is_none()
                        }),
                        live: None,
                        echoes: if matches!(s.tool, Tool::Brush | Tool::Pencil | Tool::Line) {
                            echo_moves(s, to_local, state.framing)
                        } else {
                            Vec::new()
                        },
                        guide: guide_snap.map(|(framing, focal)| GuideSnap {
                            start: [sx * framing, sy * framing],
                            axis: None,
                            framing,
                            focal,
                            settle: 10.0 * px * framing,
                            choice: s.guide_axis,
                        }),
                        line: (s.tool == Tool::Line).then_some(LineDraft {
                            start: [first.x, first.y],
                            end: [first.x, first.y],
                            bend: None,
                            pressure: first.pressure,
                            shape: s.line_shape,
                            even: false,
                            centred: false,
                        }),
                    });
                }
            }
            Phase::Move => {
                if let Some(a) = state.active.as_mut().filter(|a| a.line.is_some()) {
                    // The Line tool: the pen sets the end (or the shape's
                    // far corner); see LineDraft::follow for Shift and Alt.
                    let (x, y) = a.to_local.apply(sx, sy);
                    if let Some(d) = a.line.as_mut() {
                        d.follow([x, y], shift, alt);
                        guide_line_end(
                            d,
                            a.guide.as_ref(),
                            &s.doc.guides,
                            a.to_local,
                            (sx, sy),
                            shift || alt,
                        );
                        a.stroke.points = line_points(d, a.min_step * 2.0);
                    }
                    // Rebuilt, not extended: stamp the textured preview anew.
                    a.live = None;
                } else if let Some(a) = state.active.as_mut() {
                    let (x, y) = follow_guide(a, &s.doc.guides, (sx, sy));
                    let raw = Point {
                        x,
                        y,
                        pressure: pressure_curve(sm.pressure, s.pressure_gamma),
                        width_offset: 0.0,
                        pen: symphony_core::stroke::Pen::from_tilt(
                            sm.tilt_x,
                            sm.tilt_y,
                            sm.rotation,
                        ),
                    };
                    if let Some(p) = a.smoother.push(raw, a.min_step) {
                        a.stroke
                            .points
                            .push(onto_guide(a.guide.as_ref(), a.to_local, p));
                        // A thickness stencil ignores pressure; show it live.
                        if let Some(st) = &a.stencil {
                            apply_stencil(&mut a.stroke.points, st);
                        }
                    }
                } else if state.erasing.is_some() {
                    let r = eraser_radius(s, sm.pressure) * size_unit(s, px);
                    erase_at(s, state, (sx, sy), r);
                } else if let Some(le) = state.line_edit.as_mut() {
                    let r = s.line_edit_radius * size_unit(s, px) / scale_of(layer_world).max(1e-6);
                    line_step(s, le, (sx, sy), r, sm.pressure);
                }
            }
            Phase::Up => {
                if let Some(mut le) = state.line_edit.take() {
                    // The last stretch, up to where the pen lifted.
                    let r = s.line_edit_radius * size_unit(s, px) / scale_of(layer_world).max(1e-6);
                    line_step(s, &mut le, (sx, sy), r, sm.pressure);
                    match le.mode {
                        LineMode::Push if le.moved => {
                            // Slim the pushed lines back to the detail setting.
                            let tolerance =
                                (1.0 - s.stroke_detail).clamp(0.0, 0.9) * 3.0 * le.local_px;
                            s.line_edit_finish(le.drawing, tolerance);
                        }
                        // A click without dragging clears the point selection.
                        LineMode::MoveSelected if !le.moved => s.line_points.clear(),
                        LineMode::MoveSelected | LineMode::Sculpt(_) => {
                            s.line_edit_finish(le.drawing, 0.0)
                        }
                        _ => s.end_gesture(),
                    }
                }
                if state.active.as_ref().is_some_and(|a| a.line.is_some()) {
                    let Some(mut a) = state.active.take() else {
                        continue;
                    };
                    // Where the pen lifted is the line's end (or bend).
                    let (x, y) = a.to_local.apply(sx, sy);
                    if let Some(d) = a.line.as_mut() {
                        d.follow([x, y], shift, alt);
                        guide_line_end(
                            d,
                            a.guide.as_ref(),
                            &s.doc.guides,
                            a.to_local,
                            (sx, sy),
                            shift || alt,
                        );
                        a.stroke.points = line_points(d, a.min_step * 2.0);
                    }
                    // A line is exactly its draft: no smoothing or thinning.
                    if a.stroke.points.len() >= 2 {
                        commit_with_echoes(s, state, a);
                    }
                } else if let Some(mut a) = state.active.take() {
                    // Where the pen lifted is part of the line: without it,
                    // every stroke lost its last stretch and drawn shapes
                    // didn't close. Lifting reports ~0 pressure, so keep
                    // the last pressure.
                    let (x, y) = follow_guide(&mut a, &s.doc.guides, (sx, sy));
                    let (pressure, pen) = a
                        .stroke
                        .points
                        .last()
                        .map_or((1.0, Default::default()), |p| (p.pressure, p.pen));
                    if let Some(p) = a.smoother.push(
                        Point {
                            x,
                            y,
                            pressure,
                            width_offset: 0.0,
                            pen,
                        },
                        a.min_step,
                    ) {
                        a.stroke
                            .points
                            .push(onto_guide(a.guide.as_ref(), a.to_local, p));
                    }
                    if let Some(p) = a.smoother.finish() {
                        a.stroke
                            .points
                            .push(onto_guide(a.guide.as_ref(), a.to_local, p));
                    }
                    if let Some(st) = &a.stencil {
                        apply_stencil(&mut a.stroke.points, st);
                    }
                    // Keep only the points that matter (Stroke detail): the
                    // tolerance is in screen pixels, so it means the same at
                    // any zoom, and the line is drawn as a curve through them.
                    if !a.lasso
                        && a.stroke.kind != StrokeKind::Invisible
                        && a.stroke
                            .texture
                            .is_none_or(|t| t.medium != symphony_core::stroke::Medium::Airbrush)
                    {
                        let tolerance_px = (1.0 - s.stroke_detail).clamp(0.0, 0.9) * 3.0;
                        let local_px = a.min_step * 2.0;
                        let span = a.stroke.max_width - a.stroke.min_width;
                        a.stroke.points = symphony_vector::curve::simplify(
                            &a.stroke.points,
                            tolerance_px * local_px,
                            span,
                        );
                    }
                    if a.stroke.kind == StrokeKind::Invisible {
                        // Close Gap: the rough stroke only says where; it isn't kept.
                        let reach = 40.0 * a.min_step / 0.5;
                        s.close_gap(a.layer, a.frame, &a.stroke.points, reach);
                    } else {
                        if a.lasso {
                            show_lasso(&mut a, s);
                            ui.ctx().request_repaint();
                        }
                        // Pixel lines are stamped into the drawing's
                        // pixels; for vector lines the live image stands
                        // in until the committed stroke is stamped, so it
                        // never flickers. Guide copies go with them.
                        commit_with_echoes(s, state, a);
                    }
                }
                if state.erasing.take().is_some() {
                    s.end_gesture();
                }
            }
            _ => {}
        }
    }

    if let Some(a) = state.active.as_mut().filter(|a| a.lasso) {
        show_lasso(a, s);
    }

    // D10.4: an empty cell invites drawing. On the surround for contrast (D4.4).
    let hint = if locked {
        Some(format!("{} is locked", s.layer_name(s.selected)))
    } else if s.doc.exposed(s.selected, s.frame).is_none() {
        Some(format!(
            "Draw here to create a drawing on {}",
            s.layer_name(s.selected)
        ))
    } else {
        None
    };
    if let Some(hint) = hint.filter(|_| drawing_only && !aligning && !matching) {
        painter.text(
            rect.left_top() + Vec2::new(10.0, 8.0),
            Align2::LEFT_TOP,
            hint,
            theme::dense(),
            theme::TEXT_PRIMARY,
        );
    }

    // Drawing guides, in the Camera frame's units; the Guides tool drags
    // their points.
    let guide_view = super::guides::view_of(view, state.framing);
    let guide_focal = s.guide_focal();
    let guiding = s.tool == Tool::Guides;
    if !guiding {
        // Finding a point belongs to the Guides tool; another tool ends it.
        s.guide_find = None;
    }
    super::guides::paint(
        &painter,
        &s.doc.guides,
        guide_focal,
        guide_view,
        rect,
        guiding,
    );
    if guiding && !navigating_now && !aligning && !matching {
        super::guides::edit(ui, &response, &painter, s, guide_view, rect);
    } else if matches!(s.tool, Tool::Brush | Tool::Pencil | Tool::Line)
        && state.active.is_none()
        && !navigating_now
        && s.doc.guides.visible()
    {
        if let Some(at) = response.hover_pos() {
            super::guides::paint_pointer_axes(
                &painter,
                &s.doc.guides,
                guide_focal,
                guide_view,
                rect,
                at,
                s.guide_axis,
            );
        }
    }
    let pen_eraser = samples.last().is_some_and(|l| l.tool == PenTool::Eraser);
    if aligning {
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
        }
        painter.text(
            rect.center_top() + Vec2::new(0.0, 8.0),
            Align2::CENTER_TOP,
            "Drag to move   Shift-drag to rotate   Enter to finish",
            theme::dense(),
            theme::TEXT_PRIMARY,
        );
    } else {
        draw_cursor(
            ui,
            &response,
            rect,
            s,
            Mods {
                space: space || middle,
                shift,
                alt,
                pen_eraser,
                locked,
                hint: state.select.hover,
                screen_per_size: size_unit(s, px) / px,
            },
        );
    }
    if !show_surround {
        camera_render::mask_outside_stage(&painter, rect, corners);
    } else if !drawing_only {
        painter.add(egui::Shape::closed_line(
            corners.to_vec(),
            EStroke::new(1.0, theme::LINE_CONTROL),
        ));
    }
    painter.extend(tilt_overlay);
    bottom_toolbar(ui, state, profile);
}

/// Change what `what` controls by `steps` (fractional: a wheel notch or a
/// short drag is one).
fn adjust(
    ctx: &egui::Context,
    state: &mut CanvasState,
    s: &mut Session,
    rect: Rect,
    pointer: Pos2,
    what: crate::adjust::Adjust,
    steps: f32,
) {
    use crate::adjust::{Adjust, ColourRun};
    use symphony_core::colour::Oklch;
    match what {
        Adjust::Size => s.scale_tool_size(|w| w * 1.08_f32.powf(steps)),
        Adjust::Smoothing => {
            let b = s.tool_settings_mut();
            b.smoothing = (b.smoothing + 0.02 * steps).clamp(0.0, 0.95);
        }
        Adjust::Zoom => zoom_at(state, rect, pointer, 1.08_f32.powf(steps)),
        Adjust::Rotate => state.rotate_by(3.0 * steps),
        Adjust::Frame => {
            state.adjust_frames += steps;
            let whole = state.adjust_frames.trunc();
            if whole != 0.0 {
                state.adjust_frames -= whole;
                let next = (s.frame as f32 + whole).clamp(1.0, s.length() as f32);
                s.frame = next as u32;
            }
        }
        Adjust::Hue | Adjust::Saturation | Adjust::Lightness | Adjust::Opacity => {
            // Each hold makes one new colour from the current one.
            let mut run = crate::adjust::colour_run(ctx).unwrap_or_else(|| {
                let base = s.doc.swatch_rgba(s.swatch);
                let [r, g, b, a] = base;
                let made = s.add_colour("Add colour", format!("#{r:02X}{g:02X}{b:02X}"), base);
                ColourRun {
                    made,
                    lch: Oklch::from_srgb([r, g, b]),
                    alpha: f32::from(a) / 255.0,
                }
            });
            match what {
                Adjust::Hue => run.lch.h = (run.lch.h + 2.0 * steps).rem_euclid(360.0),
                Adjust::Saturation => {
                    let edge = Oklch::max_chroma(run.lch.l, run.lch.h);
                    run.lch.c = (run.lch.c + 0.004 * steps).clamp(0.0, edge.max(0.0));
                }
                Adjust::Lightness => run.lch.l = (run.lch.l + 0.01 * steps).clamp(0.0, 1.0),
                _ => run.alpha = (run.alpha + 0.02 * steps).clamp(0.0, 1.0),
            }
            let [r, g, b] = run.lch.to_srgb();
            let a = (run.alpha * 255.0).round() as u8;
            s.set_swatch(run.made, [r, g, b, a]);
            crate::adjust::set_colour_run(ctx, run);
        }
    }
}

/// While a letter is held: what it adjusts and its value, by the pointer.
/// What the wheel changes while `tool`'s key is held.
fn held_tool_wheel(tool: Tool) -> Option<crate::adjust::Adjust> {
    use crate::adjust::Adjust;
    match tool {
        Tool::Brush | Tool::Pencil | Tool::Line | Tool::Eraser => Some(Adjust::Size),
        Tool::Zoom => Some(Adjust::Zoom),
        Tool::Hand => Some(Adjust::Rotate),
        _ => None,
    }
}

/// The wheel's turn this frame in notches, read from the raw events (egui's
/// smoothed scroll spreads a notch over frames).
fn wheel_notches(ui: &egui::Ui) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::MouseWheel { unit, delta, .. } => Some(
                    (delta.x + delta.y)
                        * match unit {
                            egui::MouseWheelUnit::Point => 1.0 / 40.0,
                            egui::MouseWheelUnit::Line => 1.0,
                            egui::MouseWheelUnit::Page => 5.0,
                        },
                ),
                _ => None,
            })
            .sum()
    })
}

/// The value box by the pointer; `hint` adds how to change it.
fn adjust_readout(
    ui: &egui::Ui,
    s: &Session,
    state: &CanvasState,
    pointer: Pos2,
    what: crate::adjust::Adjust,
    hint: bool,
) {
    use crate::adjust::Adjust;
    let value = match what {
        Adjust::Size => {
            let b = match s.tool {
                Tool::Pencil => &s.pencil,
                Tool::Eraser => &s.eraser,
                _ => &s.brush,
            };
            format!("{:.1}", b.max_width)
        }
        Adjust::Smoothing => {
            let b = match s.tool {
                Tool::Pencil => &s.pencil,
                Tool::Eraser => &s.eraser,
                _ => &s.brush,
            };
            format!("{:.0}%", b.smoothing * 100.0)
        }
        Adjust::Zoom => format!("{:.0}%", state.zoom * 100.0),
        Adjust::Rotate => format!("{:.0}°", state.rotation),
        Adjust::Frame => format!("{}", s.frame),
        Adjust::Hue | Adjust::Saturation | Adjust::Lightness | Adjust::Opacity => {
            let [r, g, b, a] = s.doc.swatch_rgba(s.swatch);
            let lch = symphony_core::colour::Oklch::from_srgb([r, g, b]);
            match what {
                Adjust::Hue => format!("{:.0}°", lch.h),
                Adjust::Saturation => format!("{:.3}", lch.c),
                Adjust::Lightness => format!("{:.0}%", lch.l * 100.0),
                _ => format!("{:.0}%", f32::from(a) / 2.55),
            }
        }
    };
    let text = if hint {
        format!("{}  {value}   · scroll or drag", what.name())
    } else {
        format!("{}  {value}", what.name())
    };
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("adjust-readout"),
    ));
    let galley = painter.layout_no_wrap(text, theme::body(), theme::TEXT_PRIMARY);
    let chip = if what.is_colour() { 18.0 } else { 0.0 };
    let pad = egui::vec2(10.0, 6.0);
    let size =
        galley.size() + pad * 2.0 + egui::vec2(chip + if chip > 0.0 { 6.0 } else { 0.0 }, 0.0);
    let at = pointer + egui::vec2(18.0, 18.0);
    let frame = Rect::from_min_size(at, size);
    painter.rect_filled(frame, theme::RADIUS_FLOATING, theme::GLASS_FLOATING);
    if chip > 0.0 {
        let [r, g, b, a] = s.doc.swatch_rgba(s.swatch);
        let c = Rect::from_min_size(
            frame.min + egui::vec2(pad.x, (size.y - chip) / 2.0),
            egui::vec2(chip, chip),
        );
        painter.rect_filled(
            c,
            theme::inside(theme::RADIUS_FLOATING, (size.y - chip) as u8 / 2),
            Color32::from_rgba_unmultiplied(r, g, b, a),
        );
    }
    painter.galley(
        frame.min + pad + egui::vec2(chip + if chip > 0.0 { 6.0 } else { 0.0 }, 0.0),
        galley,
        theme::TEXT_PRIMARY,
    );
}

fn zoom_at(state: &mut CanvasState, rect: Rect, p: Pos2, factor: f32) {
    let before = view_transform(state, rect)
        .inverse()
        .map(|inv| inv.apply(p.x, p.y));
    state.zoom = (state.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    if let Some((x, y)) = before {
        let after = view_transform(state, rect).apply(x, y);
        state.pan += p - to_pos(after);
    }
}

/// Erase whole strokes under the eraser. (Cutting strokes in two comes
/// with the vector editing tools.)
/// Eraser radius in screen points for this pen pressure.
/// Scene units per unit of tool size: 1 (sizes are scene units), or the
/// scene size of a screen point when sizes follow the zoom.
fn size_unit(s: &Session, px: f32) -> f32 {
    if s.size_follows_zoom {
        px
    } else {
        1.0
    }
}

fn eraser_radius(s: &Session, pressure: f32) -> f32 {
    s.eraser
        .width_at_pressure(pressure_curve(pressure, s.pressure_gamma))
        * 0.5
}

/// Erase from the last stamp to this one: discs along the segment, so a
/// fast drag leaves no gaps.
/// The drawings one eraser drag works on: the selected layer, or every
/// visible layer in the view ("Erase all layers"), and the drawing at this
/// frame, or all of each layer's drawings ("Erase all frames").
fn eraser_targets(s: &Session, items: &[select::Item], layer_world: Affine) -> Vec<(Id, Affine)> {
    let layers: Vec<(usize, Affine)> = if s.erase_all_layers {
        items
            .iter()
            .filter(|(layer, _, _)| s.layer_visible(*layer))
            .map(|(layer, _, world)| (*layer, *world))
            .collect()
    } else {
        vec![(s.selected, layer_world)]
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (layer, world) in layers {
        let Some(column) = s.doc.column(layer).filter(|c| !c.locked) else {
            continue;
        };
        let Some(to_local) = world.inverse() else {
            continue;
        };
        if s.erase_all_frames {
            // The eraser needs each drawing once, without allocating or sorting names.
            for d in s.doc.drawings.values().filter(|d| d.column == column.id) {
                if seen.insert(d.id) {
                    out.push((d.id, to_local));
                }
            }
        } else if let Some(id) = column.get(s.frame) {
            if !s.erase_all_layers || seen.insert(id) {
                out.push((id, to_local));
            }
        }
    }
    out
}

/// Erase from the last stamp to this one: discs along the segment, so a
/// fast drag leaves no gaps. `radius` is in scene units.
/// A brush stroke a pixel brush made: textured, so it has stamps to bake.
pub(crate) fn pixel_stroke(s: &Session, stroke: &Stroke) -> bool {
    s.pixel_brush
        && matches!(s.tool, Tool::Brush | Tool::Line)
        && stroke.kind == StrokeKind::Brush
        && stroke.texture.is_some_and(|t| !t.vector)
}

fn erase_at(s: &mut Session, state: &mut CanvasState, scene_pt: (f32, f32), radius: f32) {
    let Some(e) = state.erasing.as_mut() else {
        return;
    };
    // The eraser, then each copy a guide makes of it (rigid moves, so the
    // size stays).
    let at: Vec<(f32, f32)> = std::iter::once(scene_pt)
        .chain(e.echoes.iter().map(|m| m.apply(scene_pt.0, scene_pt.1)))
        .collect();
    // Each path erases on its own: stamps in one call join into one
    // capsule, which would sweep between the copies.
    let mut paths = Vec::new();
    for (i, (x, y)) in at.into_iter().enumerate() {
        let last = e.last.get(i).copied().flatten();
        paths.push(stamps(last, x, y, radius));
        if let Some(slot) = e.last.get_mut(i) {
            *slot = Some(([x, y], radius.max(0.01)));
        }
    }
    let targets = e.targets.clone();
    for discs in paths {
        for &(d, to_local) in &targets {
            let k = scale_of(to_local);
            let local: Vec<symphony_vector::cut::Disc> = discs
                .iter()
                .map(|(c, r)| {
                    let (lx, ly) = to_local.apply(c[0], c[1]);
                    ([lx, ly], r * k)
                })
                .collect();
            s.erase(d, &local);
        }
    }
}

/// The eraser's stamps from its `last` one to (`x`, `y`), in path order:
/// the eraser shape joins them into one smooth capsule, and pencil
/// cutting checks along it.
fn stamps(
    last: Option<symphony_vector::cut::Disc>,
    x: f32,
    y: f32,
    radius: f32,
) -> Vec<symphony_vector::cut::Disc> {
    let here = ([x, y], radius.max(0.01));
    let mut discs = Vec::new();
    if let Some((p, r)) = last {
        let len = (x - p[0]).hypot(y - p[1]);
        let step = (radius.min(r) * 0.5).max(0.01);
        let n = ((len / step).ceil() as usize).min(2000);
        for i in 0..n {
            let t = i as f32 / n as f32;
            discs.push((
                [p[0] + (x - p[0]) * t, p[1] + (y - p[1]) * t],
                r + (radius - r) * t,
            ));
        }
    }
    discs.push(here);
    discs
}

#[derive(Clone, Copy)]
struct Mods {
    space: bool,
    shift: bool,
    alt: bool,
    /// The pen's eraser end is in use.
    pen_eraser: bool,
    /// The selected layer is locked.
    locked: bool,
    /// Handle hint from Select/Transform.
    hint: Option<Icon>,
    /// Screen points per unit of tool size, for the size circle.
    screen_per_size: f32,
}

/// Our canvas cursor (D8.11): a crosshair plus the active tool's icon, or a
/// navigation cursor while a shortcut is held. Drawn on the foreground
/// layer, white over a dark outline so it reads on paper and on grey.
/// Draw a brush tip image as the cursor: `r` is half the diameter in
/// screen points. False if the tip isn't available (fall back to a circle).
fn paint_tip_cursor(
    ui: &egui::Ui,
    painter: &egui::Painter,
    at: Pos2,
    r: f32,
    key: u64,
    angle_deg: f32,
    colour: Color32,
) -> bool {
    let id = egui::Id::unique(("tip-cursor", key));
    let handle = ui
        .ctx()
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .or_else(|| {
            let t = crate::brush_import::library_texture(key)?;
            let pixels = t
                .pixels
                .iter()
                .map(|&a| Color32::from_white_alpha(a))
                .collect();
            let image = egui::ColorImage {
                size: [t.width as usize, t.height as usize],
                source_size: Vec2::new(t.width as f32, t.height as f32),
                pixels,
            };
            let h = ui
                .ctx()
                .load_texture("tip-cursor", image, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, h.clone()));
            Some(h)
        });
    let Some(handle) = handle else {
        return false;
    };
    // The tip's longer side spans the diameter, as when stamping.
    let [w, h] = handle.size();
    let side = w.max(h).max(1) as f32;
    let (hw, hh) = (r * w as f32 / side, r * h as f32 / side);
    let (sin, cos) = (-angle_deg.to_radians()).sin_cos();
    let corner = |x: f32, y: f32| at + Vec2::new(x * cos - y * sin, x * sin + y * cos);
    let mut mesh = egui::Mesh::with_texture(handle.id());
    for (x, y, u, v) in [
        (-hw, -hh, 0.0, 0.0),
        (hw, -hh, 1.0, 0.0),
        (hw, hh, 1.0, 1.0),
        (-hw, hh, 0.0, 1.0),
    ] {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: corner(x, y),
            uv: Pos2::new(u, v),
            color: colour.gamma_multiply(0.55),
        });
    }
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    painter.add(egui::Shape::mesh(mesh));
    true
}

fn draw_cursor(ui: &egui::Ui, response: &egui::Response, rect: Rect, s: &Session, m: Mods) {
    let (pen_eraser, locked, hint) = (m.pen_eraser, m.locked, m.hint);
    let Some(p) = ui
        .input(|i| i.pointer.latest_pos())
        .filter(|p| rect.contains(*p))
    else {
        return;
    };
    if !(response.hovered() || response.dragged() || response.contains_pointer()) {
        return;
    }
    // The Guides tool keeps the system pointer, which shows what a drag
    // on a handle does.
    if s.tool == Tool::Guides {
        return;
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("symphony-canvas-cursor"),
        ))
        .with_clip_rect(rect);
    let dark = theme::BG_BASE;
    let light = theme::ON_ACCENT;

    // A navigation cursor replaces the crosshair: the icon itself is the pointer.
    let nav = if m.space && m.shift {
        Some(Icon::RotateRight)
    } else if m.space || s.tool == Tool::Hand {
        Some(Icon::Hand)
    } else if s.tool == Tool::Zoom {
        Some(if m.alt { Icon::ZoomOut } else { Icon::Zoom })
    } else {
        None
    };
    let badge = |icon: Icon, centre: Pos2, size: f32| {
        let r = Rect::from_center_size(centre, Vec2::splat(size + 6.0));
        painter.rect_filled(r, theme::RADIUS_CONTROL as f32, dark.gamma_multiply(0.85));
        icons::paint(
            &painter,
            Rect::from_center_size(centre, Vec2::splat(size)),
            icon,
            light,
        );
    };
    if let Some(icon) = nav {
        badge(icon, p, 18.0);
        return;
    }
    // Over a Select/Transform handle: show what dragging it will do.
    if let Some(icon) = hint.filter(|_| matches!(s.tool, Tool::Select | Tool::Transform)) {
        badge(icon, p, 16.0);
        return;
    }

    let draws = matches!(s.tool, Tool::Brush | Tool::Pencil | Tool::Eraser) || pen_eraser;
    if locked && draws {
        badge(Icon::Forbidden, p, 18.0);
        return;
    }

    // Size circle: always for the eraser, and for brush tools when the
    // Brush Size Cursor preference is on (as in Harmony).
    let erasing = pen_eraser || s.tool == Tool::Eraser;
    let radius = if erasing {
        Some((s.eraser.max_width * 0.5 * m.screen_per_size).max(1.5))
    } else if s.tool == Tool::LineEditor {
        Some((s.line_edit_radius * m.screen_per_size).max(1.5))
    } else if s.brush_size_cursor && matches!(s.tool, Tool::Brush | Tool::Pencil) {
        let b = if s.tool == Tool::Pencil {
            s.pencil
        } else {
            s.brush
        };
        Some((b.max_width * 0.5 * m.screen_per_size).max(1.5))
    } else {
        None
    };
    // A textured brush with a tip image shows the tip itself: its shape,
    // size and angle, faintly, so you see what a stamp will look like.
    let tip = match (erasing, s.tool) {
        (false, Tool::Brush) => s.brush.texture.and_then(|t| t.tip.map(|k| (k, t.angle))),
        _ => None,
    };
    // A soft shadow under a white ring keeps it visible on any surface.
    let ring_with_shadow = |r: f32, colour: Color32| {
        for (w, a, dy) in [(4.0, 0.18, 1.0), (2.5, 0.35, 0.5)] {
            painter.circle_stroke(
                p + Vec2::new(0.0, dy),
                r,
                EStroke::new(w, dark.gamma_multiply(a)),
            );
        }
        painter.circle_stroke(p, r, EStroke::new(1.25, colour));
    };
    match (radius, tip) {
        (Some(r), Some((key, angle))) => {
            if !paint_tip_cursor(ui, &painter, p, r, key, angle, light) {
                ring_with_shadow(r, light);
            }
        }
        (Some(r), None) => {
            ring_with_shadow(r, if erasing { theme::STATE_DANGER } else { light });
        }
        _ => {}
    }
    if radius.is_some() {
        // The ring is the cursor (no crosshair); a tiny dot marks the centre
        // so even a very small brush shows where it lands.
        painter.circle_filled(p, 2.0, dark.gamma_multiply(0.5));
        painter.circle_filled(p, 1.0, light);
    } else {
        // Tools without a size ring keep a crosshair for aiming.
        let (gap, arm) = (3.0, 9.0);
        for (a, b) in [
            (Vec2::new(-arm, 0.0), Vec2::new(-gap, 0.0)),
            (Vec2::new(gap, 0.0), Vec2::new(arm, 0.0)),
            (Vec2::new(0.0, -arm), Vec2::new(0.0, -gap)),
            (Vec2::new(0.0, gap), Vec2::new(0.0, arm)),
        ] {
            painter.line_segment([p + a, p + b], EStroke::new(3.0, dark));
            painter.line_segment([p + a, p + b], EStroke::new(1.0, light));
        }
    }

    // Tool icon beside the crosshair, so the active tool is always clear.
    let icon = if erasing {
        Icon::Eraser
    } else {
        match s.tool {
            Tool::Select if s.cutter_mode => Icon::Cutter,
            Tool::Select => Icon::Select,
            Tool::Transform => Icon::Transform,
            Tool::Pencil => Icon::Pencil,
            Tool::Paint => Icon::Paint,
            Tool::CloseGap => Icon::CloseGap,
            Tool::Dropper => Icon::Dropper,
            Tool::LineEditor => Icon::LineEdit,
            Tool::Text => Icon::Text,
            _ => Icon::Brush,
        }
    };
    badge(icon, p + Vec2::new(16.0, 16.0), 12.0);
}

#[cfg(test)]
mod zoom_key_tests {
    use super::*;

    /// The 1 and 2 keys zoom on the mouse: the scene point under it stays.
    #[test]
    fn zoom_keys_keep_the_point_under_the_mouse() {
        let mut st = CanvasState::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        st.last_rect = Some(rect);
        let mouse = Pos2::new(620.0, 140.0);
        let under = |st: &CanvasState| {
            let inv = view_transform(st, rect).inverse().unwrap();
            inv.apply(mouse.x, mouse.y)
        };
        let before = under(&st);
        st.apply_at(Action::ZoomIn, Some(mouse));
        st.apply_at(Action::ZoomIn, Some(mouse));
        let after = under(&st);
        assert!((st.zoom - 1.5625).abs() < 1e-4, "{}", st.zoom);
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01);
        // Outside the canvas: the centre stays put instead.
        st.apply_at(Action::ZoomOut, Some(Pos2::new(2000.0, 2000.0)));
        assert!((st.zoom - 1.25).abs() < 1e-4);
    }

    /// Face Camera lines are projected once and reused while nothing
    /// changes; a new tilt (or an edit) projects them again under new ids,
    /// so the line mesh cache can never show the old projection.
    #[test]
    fn facing_lines_are_cached_until_the_projection_changes() {
        let p = |x: f32, y: f32| Point {
            x,
            y,
            pressure: 1.0,
            width_offset: 0.0,
            pen: Default::default(),
        };
        let line = Stroke {
            id: Id(7),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch: Id(0),
            min_width: 2.0,
            max_width: 2.0,
            points: vec![p(0.0, 0.0), p(50.0, 10.0)],
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        let d = symphony_core::stroke::Drawing {
            id: Id(2),
            column: Id(3),
            name: "d".into(),
            strokes: vec![line],
            fills: Vec::new(),
            image: None,
            paint: Vec::new(),
            text: Vec::new(),
        };
        let mut cache = Default::default();
        // A plane squashed sideways (tilted), facing an upright plane.
        let plane = Affine::scale(0.5, 1.0);
        let facing = Affine::IDENTITY;
        let first = facing_strokes(&mut cache, 4, 0, &d, plane, facing);
        let again = facing_strokes(&mut cache, 4, 0, &d, plane, facing);
        assert!(
            std::sync::Arc::ptr_eq(&first, &again),
            "an unchanged frame reuses it"
        );
        let projected = first[0].as_ref().expect("a plain line is projected");
        assert_ne!(projected.id, d.strokes[0].id);
        assert_eq!(projected.points[1].x, 25.0);

        let tilted = facing_strokes(&mut cache, 4, 0, &d, Affine::scale(0.25, 1.0), facing);
        let moved = tilted[0].as_ref().unwrap();
        assert_ne!(moved.id, projected.id, "a new projection gets a new id");
        assert_eq!(moved.points[1].x, 12.5);
        let edited = facing_strokes(&mut cache, 5, 0, &d, Affine::scale(0.25, 1.0), facing);
        assert!(
            !std::sync::Arc::ptr_eq(&edited, &tilted),
            "an edit rebuilds it"
        );
    }
}

#[test]
fn camera_toolbar_keeps_effects_reachable_at_three_widths() {
    use egui_kittest::{kittest::Queryable, Harness};
    for (width, menu) in [(240., Some("View…")), (420., Some("More…")), (780., None)] {
        let mut h = Harness::builder()
            .with_size(egui::vec2(width, 600.))
            .build_ui_state(
                |ui, (session, effects)| {
                    top_toolbar(ui, session, Profile::Symphony, false, effects, false)
                },
                (Session::new_scene(), true),
            );
        h.run_steps(3);
        if let Some(label) = menu {
            h.get_by_label(label).click();
            h.run_steps(4);
        }
        h.get_by_label("Render effects").click();
        h.run_steps(3);
        assert!(!h.state().1, "width {width}");
    }
}
