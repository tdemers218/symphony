//! The open scene plus everything the UI needs around it: undo history,
//! file path, current frame, selection, tools and onion skin. Every change
//! to the document goes through `history` (ENGINEERING E3.1). The rest is
//! UI state and isn't undoable (E3.5).

use std::path::PathBuf;

use symphony_core::anim::Value;
use symphony_core::doc::{Media, MediaKind};
use symphony_core::doc::{Scene, Settings};
use symphony_core::graph::{NodeId, NodeKind, PegParams};
use symphony_core::history::{Edit, History};
use symphony_core::id::Id;
use symphony_core::math::Affine;
use symphony_core::stroke::{ArtLayer, PlacedImage, Point, Stroke, StrokeKind, Tips};

/// Drawing tools, in Tools-toolbar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Transform,
    Brush,
    /// Straight lines in the Brush's style: Shift snaps the angle, Alt
    /// bends it into a curve (all while still pressing).
    Line,
    Pencil,
    Eraser,
    Paint,
    CloseGap,
    Dropper,
    Hand,
    Zoom,
    /// Reshape vector lines: push points with a soft brush, or Shift-paint
    /// to select points and move only those.
    LineEditor,
    /// Type text; it becomes vector letter shapes in the drawing.
    Text,
    /// Set up perspective guides and grids: drag their points on the
    /// canvas; their settings are in Tool Properties.
    Guides,
}

/// What the tools would act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolContext {
    /// A drawing layer (or nothing in particular).
    Drawing,
    /// A peg node: it only moves, rotates and scales what's under it.
    Peg,
}

/// What the Line tool draws: a line, or a closed shape dragged out
/// corner to corner (its sub-tools in the toolbar).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineShape {
    #[default]
    Line,
    Ellipse,
    Rectangle,
    Triangle,
}

impl LineShape {
    pub const ALL: [LineShape; 4] = [
        LineShape::Line,
        LineShape::Ellipse,
        LineShape::Rectangle,
        LineShape::Triangle,
    ];

    pub fn title(self) -> &'static str {
        match self {
            LineShape::Line => "Line",
            LineShape::Ellipse => "Ellipse",
            LineShape::Rectangle => "Rectangle",
            LineShape::Triangle => "Triangle",
        }
    }
}

/// Harmony's four Paint tool modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintMode {
    /// Paints or repaints zones, whether or not they're filled.
    Paint,
    /// Only fills empty zones.
    PaintUnpainted,
    /// Only recolours zones that already have colour.
    Repaint,
    /// Removes colour from a zone.
    Unpaint,
}

impl PaintMode {
    pub fn title(self) -> &'static str {
        match self {
            PaintMode::Paint => "Paint",
            PaintMode::PaintUnpainted => "Paint Unpainted",
            PaintMode::Repaint => "Repaint",
            PaintMode::Unpaint => "Unpaint",
        }
    }
}

impl Tool {
    pub const ALL: [Tool; 14] = [
        Tool::Select,
        Tool::Transform,
        Tool::Brush,
        Tool::Line,
        Tool::Text,
        Tool::Pencil,
        Tool::Eraser,
        Tool::Paint,
        Tool::CloseGap,
        Tool::Dropper,
        Tool::LineEditor,
        Tool::Guides,
        Tool::Hand,
        Tool::Zoom,
    ];

    /// The toolbar only offers tools that can act on what you're working on
    /// (DESIGN: a smart toolbar). Drawing tools work on drawings; a peg
    /// only moves, so on a peg it's Transform and the view tools.
    pub fn fits(self, context: ToolContext) -> bool {
        match context {
            ToolContext::Drawing => !matches!(self, Tool::Transform | Tool::Pencil),
            ToolContext::Peg => matches!(
                self,
                Tool::Transform | Tool::Guides | Tool::Hand | Tool::Zoom
            ),
        }
    }

    /// Which milestone brings this tool, if it isn't built yet.
    pub fn planned_for(self) -> Option<&'static str> {
        match self {
            Tool::Brush
            | Tool::Line
            | Tool::Pencil
            | Tool::Eraser
            | Tool::Hand
            | Tool::Zoom
            | Tool::Select
            | Tool::Transform
            | Tool::Paint
            | Tool::CloseGap
            | Tool::LineEditor
            | Tool::Text
            | Tool::Guides
            | Tool::Dropper => None,
        }
    }
}

/// What a Brush or Pencil preset holds (Harmony's tool presets).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BrushSettings {
    pub min_width: f32,
    pub max_width: f32,
    /// 0 = raw pen, 1 = very smooth.
    pub smoothing: f32,
    #[serde(default)]
    pub stabilization: Stabilization,
    #[serde(default)]
    pub preserve_corners: bool,
    /// Pencil start and end tips.
    #[serde(default)]
    pub tips: Tips,
    /// Harmony's thickness stencil: a fixed thickness along the line
    /// (0..=1 between minimum and maximum size) that ignores pen pressure.
    #[serde(default)]
    pub stencil: Option<Stencil>,
    /// Harmony's Brush Type: `None` is a Solid Vector Brush, `Some` a
    /// Textured Vector Brush (tip, grain, spacing, opacity).
    #[serde(default)]
    pub texture: Option<symphony_core::stroke::StrokeTexture>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Stabilization {
    #[default]
    Off,
    Light,
    Strong,
}

impl Stabilization {
    pub fn radius(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Light => 3.0,
            Self::Strong => 9.0,
        }
    }
}

/// Add points along segments that come within `radius` of `at`, no more
/// than `step` apart, so a push bends the line smoothly instead of moving a
/// few far-apart points.
fn densify_near(points: &[Point], at: [f32; 2], radius: f32, step: f32) -> Vec<Point> {
    let step = step.max(1e-3);
    let near = |a: &Point, b: &Point| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((at[0] - a.x) * dx + (at[1] - a.y) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (a.x + dx * t - at[0]).hypot(a.y + dy * t - at[1]) <= radius
    };
    let mut out = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        out.push(*p);
        let Some(q) = points.get(i + 1) else { break };
        if near(p, q) {
            let len = (q.x - p.x).hypot(q.y - p.y);
            let n = ((len / step).ceil() as usize).min(512);
            for k in 1..n {
                let t = k as f32 / n as f32;
                out.push(Point {
                    x: p.x + (q.x - p.x) * t,
                    y: p.y + (q.y - p.y) * t,
                    pressure: p.pressure + (q.pressure - p.pressure) * t,
                    width_offset: p.width_offset + (q.width_offset - p.width_offset) * t,
                    pen: symphony_core::stroke::Pen::lerp(p.pen, q.pen, t),
                });
            }
        }
    }
    out
}

/// Compare names with runs of digits as numbers, so "2" < "10".
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| -> Vec<(bool, u64, String)> {
        let mut out = Vec::new();
        let mut chars = s.chars().peekable();
        while let Some(&c) = chars.peek() {
            let digit = c.is_ascii_digit();
            let mut part = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() != digit {
                    break;
                }
                part.push(c);
                chars.next();
            }
            let n = if digit {
                part.parse().unwrap_or(u64::MAX)
            } else {
                0
            };
            out.push((!digit, n, part.to_lowercase()));
        }
        out
    };
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// Canvas colour preferences, as sRGB.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CanvasColours {
    pub stage: [u8; 3],
    pub surround: [u8; 3],
    pub onion_before: [u8; 3],
    pub onion_after: [u8; 3],
}

impl Default for CanvasColours {
    fn default() -> Self {
        let rgb = |c: eframe::egui::Color32| [c.r(), c.g(), c.b()];
        CanvasColours {
            stage: rgb(symphony_ui::theme::CANVAS_STAGE),
            surround: rgb(symphony_ui::theme::CANVAS_SURROUND),
            onion_before: rgb(symphony_ui::theme::ONION_BEFORE),
            onion_after: rgb(symphony_ui::theme::ONION_AFTER),
        }
    }
}

impl CanvasColours {
    pub fn get(c: [u8; 3]) -> eframe::egui::Color32 {
        eframe::egui::Color32::from_rgb(c[0], c[1], c[2])
    }
}

/// Harmony's names for the art layers.
/// The Sketch art layer's strength while inking or colouring over it.
pub const SKETCH_BEHIND: f32 = 0.35;

pub fn art_name(art: ArtLayer) -> &'static str {
    match art {
        ArtLayer::Overlay => "Overlay Art",
        ArtLayer::LineArt => "Line Art",
        ArtLayer::ColourArt => "Colour Art",
        ArtLayer::Underlay => "Underlay Art",
        ArtLayer::Sketch => "Sketch",
    }
}

impl BrushSettings {
    /// Width for a pen pressure (already through the pressure curve).
    pub fn width_at_pressure(&self, pressure: f32) -> f32 {
        self.min_width + (self.max_width - self.min_width) * pressure.clamp(0.0, 1.0)
    }
}

/// A thickness profile sampled evenly from start to end of a line.
pub type Stencil = [f32; STENCIL_SAMPLES];
pub const STENCIL_SAMPLES: usize = 16;

/// Thickness at `t` (0 at the start of the line, 1 at its end).
pub fn stencil_at(stencil: &Stencil, t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0) * (STENCIL_SAMPLES - 1) as f32;
    let i = (x.floor() as usize).min(STENCIL_SAMPLES - 2);
    let f = x - i as f32;
    stencil[i] * (1.0 - f) + stencil[i + 1] * f
}

/// Replace pen pressure with the stencil, by distance along the line.
pub fn apply_stencil(points: &mut [Point], stencil: &Stencil) {
    let mut along = Vec::with_capacity(points.len());
    let mut total = 0.0;
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            let q = points[i - 1];
            total += (p.x - q.x).hypot(p.y - q.y);
        }
        along.push(total);
    }
    for (p, d) in points.iter_mut().zip(along) {
        p.pressure = stencil_at(stencil, if total > 0.0 { d / total } else { 0.0 });
    }
}

/// A line's thickness profile, as a stencil (New Thickness Stencil).
pub fn stencil_from(stroke: &Stroke) -> Option<Stencil> {
    let span = stroke.max_width - stroke.min_width;
    if stroke.points.len() < 2 {
        return None;
    }
    let mut lengths = vec![0.0f32];
    for w in stroke.points.windows(2) {
        let d = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
        lengths.push(lengths.last().unwrap() + d);
    }
    let total = *lengths.last().unwrap();
    if total <= 0.0 {
        return None;
    }
    let width = |i: usize| stroke.point_width(&stroke.points[i]);
    let mut out = [0.0; STENCIL_SAMPLES];
    for (k, slot) in out.iter_mut().enumerate() {
        let target = total * k as f32 / (STENCIL_SAMPLES - 1) as f32;
        let i = lengths
            .partition_point(|&l| l < target)
            .clamp(1, lengths.len() - 1);
        let seg = (lengths[i] - lengths[i - 1]).max(1e-6);
        let f = ((target - lengths[i - 1]) / seg).clamp(0.0, 1.0);
        let w = width(i - 1) * (1.0 - f) + width(i) * f;
        // Relative to the line's own sizes, so it scales with any preset.
        *slot = if span > 0.0 {
            ((w - stroke.min_width) / span).clamp(0.0, 1.0)
        } else {
            1.0
        };
    }
    Some(out)
}

/// A peg's values at the current frame, for the Transform tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PegValues {
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

/// When a change in Node Properties reaches the scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ApplyMode {
    /// As you drag or type, every moment: one undo step a drag.
    #[default]
    Live,
    /// When you let go of a slider or finish typing.
    Release,
    /// Only when you press Apply.
    Button,
}

impl ApplyMode {
    pub const ALL: [ApplyMode; 3] = [ApplyMode::Live, ApplyMode::Release, ApplyMode::Button];

    pub fn title(self) -> &'static str {
        match self {
            ApplyMode::Live => "Live",
            ApplyMode::Release => "On release",
            ApplyMode::Button => "On Apply",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnionAlignment {
    pub offset: [f32; 2],
    pub rotation: f32,
    pub scale: f32,
}

impl Default for OnionAlignment {
    fn default() -> Self {
        Self {
            offset: [0.0; 2],
            rotation: 0.0,
            scale: 1.0,
        }
    }
}

impl OnionAlignment {
    pub fn transform(self) -> Affine {
        Affine::translate(self.offset[0], self.offset[1])
            .compose(Affine::rotate_deg(self.rotation))
            .compose(Affine::scale(self.scale, self.scale))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Onion {
    pub on: bool,
    pub before: u32,
    pub after: u32,
    /// Opacity of the nearest onion drawing; farther ones fade from it.
    pub opacity: f32,
    pub alignment: [OnionAlignment; 2],
    pub alignment_edit: Option<([OnionAlignment; 2], usize)>,
}

/// Strokes picked with the Select tool, in one drawing.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub drawing: Option<Id>,
    pub strokes: Vec<Id>,
    cut_outline: Option<(Vec<Id>, Vec<[f32; 2]>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertExposure {
    New,
    Duplicate,
    Clone,
    Reuse(Id),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineSculpt {
    #[default]
    Push,
    Smooth,
    SmoothPressure,
    Thicken,
    Thin,
}

impl LineSculpt {
    pub const ALL: [Self; 5] = [
        Self::Push,
        Self::Smooth,
        Self::SmoothPressure,
        Self::Thicken,
        Self::Thin,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Push => "Push lines",
            Self::Smooth => "Smooth lines",
            Self::SmoothPressure => "Smooth line pressure",
            Self::Thicken => "Thicken lines",
            Self::Thin => "Thin lines",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Push => "line.sculpt.push",
            Self::Smooth => "line.sculpt.smooth",
            Self::SmoothPressure => "line.sculpt.smooth-pressure",
            Self::Thicken => "line.sculpt.thicken",
            Self::Thin => "line.sculpt.thin",
        }
    }
}

/// An eraser drag over a drawing's pixel paint, until it ends.
struct PixelGesture {
    /// The drawing's tiles when the drag began.
    before: Vec<PlacedImage>,
    /// The tiles erased so far, as they are now.
    tiles: std::collections::BTreeMap<[i32; 2], symphony_render::Pixmap>,
    /// Keys the erased tiles show under meanwhile (in memory only).
    interim: Vec<u64>,
}

// Keep the original geometry fingerprint for existing projects. Only encode
// per-stroke settings, never the point arrays or bitmap data.
fn assist_style(d: &symphony_core::stroke::Drawing) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut buf = Vec::new();
    for s in &d.strokes {
        buf.clear();
        serde_json::to_writer(
            &mut buf,
            &(s.art, s.kind, s.min_width, s.max_width, s.tips, s.texture),
        )
        .expect("serializing brush properties into memory");
        buf.hash(&mut h);
        s.points.len().hash(&mut h);
        for p in &s.points {
            for x in [p.width_offset, p.pen.tilt, p.pen.azimuth, p.pen.rotation] {
                x.to_bits().hash(&mut h);
            }
        }
    }
    for f in &d.fills {
        (f.art as u8).hash(&mut h);
        for c in &f.contours {
            c.len().hash(&mut h);
        }
    }
    h.finish()
}

fn assist_unchanged(d: &symphony_core::stroke::Drawing, made: &symphony_core::tween::Made) -> bool {
    d.image.is_none()
        && d.paint.is_empty()
        && d.text.is_empty()
        && d.strokes.iter().all(|s| s.shape.is_empty())
        && d.fills.iter().all(|f| f.linked.is_none())
        && symphony_core::tween::print(d) == made.print
        && made
            .style_print
            .is_none_or(|stamp| assist_style(d) == stamp)
}

pub struct Session {
    pub doc: Scene,
    pub history: History,
    pub path: Option<PathBuf>,
    pub saved_version: u64,
    /// Identifies this session's autosave file (E7.5).
    pub key: String,
    pub frame: u32,
    pub playing: bool,
    pub selected: usize,
    pub selected_node: Option<NodeId>,
    /// The drawing tool to return to after working on a peg.
    pub last_drawing_tool: Tool,
    pub reveal_node_track: Option<NodeId>,
    pub tool: Tool,
    pub brush: BrushSettings,
    pub pencil: BrushSettings,
    /// Eraser size (pressure between minimum and maximum) and the tip left
    /// on cut pencil lines (Harmony's Tip Style).
    pub eraser: BrushSettings,
    pub eraser_tip: symphony_core::stroke::Tip,
    /// Eraser options: all art layers (Harmony's Apply to Line and Colour
    /// Art), every visible Timeline layer under the eraser, and every
    /// drawing of the layer (all frames).
    pub erase_all_art: bool,
    /// The Brush paints pixels (a pixel brush) instead of vector lines.
    pub pixel_brush: bool,
    pub lasso_fill: bool,
    /// An eraser drag over pixel paint: each drawing's tiles as they're
    /// being erased (several, when it erases every layer).
    pixel_gestures: std::collections::BTreeMap<Id, PixelGesture>,
    pub erase_all_layers: bool,
    pub erase_all_frames: bool,
    /// Line Editor: radius (scene units, like tool sizes), how strongly a
    /// push moves points, and the points picked with Shift
    /// (stroke, point index).
    pub line_edit_radius: f32,
    pub line_edit_strength: f32,
    pub line_sculpt: LineSculpt,
    pub point_reduction: f32,
    pub show_selected_points: bool,
    /// The guide direction lines follow, picked with the arrow keys as in
    /// Harmony (its place among the directions); `None`: the closest.
    pub guide_axis: Option<usize>,
    /// Finding a vanishing point from a sketch: the edges dragged so far
    /// (guide units). `None`: not finding one.
    pub guide_find: Option<Vec<[[f32; 2]; 2]>>,
    pub cutter_mode: bool,
    pub line_points: Vec<(Id, usize)>,
    /// Lines pushed during the current drag, slimmed again on release.
    line_touched: Vec<Id>,
    pub swatch: Id,
    /// Pressure response, as a gamma (E4.1). 1 = linear.
    pub pressure_gamma: f32,
    pub onion: Onion,
    /// Harmony's Brush Size Cursor preference (DESIGN D8.11).
    pub brush_size_cursor: bool,
    /// When Node Properties changes reach the scene (Preferences →
    /// Workflow).
    pub apply_mode: ApplyMode,
    /// The in-between matches being looked at and fixed (views/tween_edit.rs).
    pub match_edit: Option<crate::views::tween_edit::MatchEdit>,
    /// Symphony profile: Brush and Pencil are two modes of one Pen tool
    /// (one toolbar button, a mode switch in Tool Properties). Each mode
    /// keeps its own settings and presets. Set from the profile each frame.
    pub pen_modes: bool,
    /// Light table: the other layers' drawings show faintly behind the
    /// one being drawn, in the Drawing view.
    pub light_table: bool,
    /// Playback plays only these frames (first, last), when set.
    pub play_range: Option<(u32, u32)>,
    /// Playback starts over at the end (else it stops there).
    pub loop_playback: bool,
    /// The Pen's mode the last time it was used (Brush or Pencil).
    pub last_pen: Tool,
    pub animate: bool,
    pub selection: Selection,
    pub paint_mode: PaintMode,
    pub colour_inside_lines: bool,
    pub link_bucket_fills: bool,
    /// Harmony's Show Strokes (K): reveal invisible strokes.
    pub show_strokes: bool,
    /// Harmony's Respect Protected Colours (Shift+S), on by default.
    pub respect_protected: bool,
    /// The art layer tools draw and edit on (Harmony's Art Layer toolbar).
    pub art: ArtLayer,
    /// Preview All Enabled Art Layers (P): show the other art layers as
    /// reference in the Drawing view. The Camera view always shows all.
    pub art_preview: bool,
    /// Preference: Support Overlay and Underlay Arts (off, as in Harmony).
    pub overlay_underlay: bool,
    /// Preference: tool sizes are screen points, so the brush looks the
    /// same size at any zoom. Off by default: sizes are scene units.
    pub size_follows_zoom: bool,
    /// Preference: how much of a drawn line's detail to keep, 0.1..=1.0.
    /// Lower keeps fewer points; lines are drawn as smooth curves through
    /// them either way. 1.0 keeps every pen sample.
    pub stroke_detail: f32,
    /// Preference: canvas colours (stage, the area around it, and the
    /// onion skin tints for previous and next drawings).
    pub colours: CanvasColours,
    /// Select tool options, as in Harmony: Marquee instead of Lasso, and
    /// Easy Drag (drag from anywhere inside the box).
    pub marquee_mode: bool,
    pub easy_drag: bool,
    /// What the Line tool draws.
    pub line_shape: LineShape,
    /// Copied strokes (Cut/Copy/Paste).
    pub clipboard: Vec<Stroke>,
    drawing_clipboard: Option<symphony_core::stroke::Drawing>,
    /// Colour zones copied with the strokes.
    pub clipboard_fills: Vec<symphony_core::stroke::Fill>,
    /// A Smart Chart point copied with Copy while a chart is edited.
    pub chart_clipboard: Option<symphony_core::chart::ChartPoint>,
    /// The Text tool's font, size, style and alignment.
    pub text_style: crate::vector_import::TextStyle,
    /// Last action, for the status bar ("Undo Brush stroke").
    pub notice: Option<String>,
    /// A panel's "?" asked for the manual at this page and section; the
    /// app opens it on the next frame.
    pub manual_request: Option<(&'static str, Option<String>)>,
    /// Whose code the code editor has open.
    pub code_editor: Option<CodeTarget>,
}

/// Code the code editor can open: a code node's, or a peg's Code motion
/// (the peg, and which of its motions).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CodeTarget {
    Node(symphony_core::graph::NodeId),
    Motion(symphony_core::graph::NodeId, usize),
}

fn new_key() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("scene-{n:x}")
}

impl Session {
    /// A new scene with one layer called "Drawing", like Harmony's new scene.
    pub fn new_scene() -> Self {
        let mut doc = Scene::new(Settings::default());
        let mut history = History::default();
        let snap = doc.make_layer("Drawing", 0);
        history.apply(&mut doc, "Add layer", vec![Edit::AddLayer(Box::new(snap))]);
        Self::from_doc(doc, None)
    }

    pub fn from_doc(doc: Scene, path: Option<PathBuf>) -> Self {
        let swatch = doc.palette.swatches.first().map(|s| s.id).unwrap_or(Id(0));
        Session {
            saved_version: doc.version,
            doc,
            history: History::default(),
            path,
            key: new_key(),
            frame: 1,
            playing: false,
            selected: 0,
            selected_node: None,
            last_drawing_tool: Tool::Brush,
            reveal_node_track: None,
            tool: Tool::Brush,
            brush: BrushSettings {
                min_width: 0.6,
                max_width: 10.0,
                smoothing: 0.4,
                stabilization: Stabilization::Off,
                preserve_corners: false,
                tips: Tips::default(),
                stencil: None,
                texture: None,
            },
            pencil: BrushSettings {
                min_width: 2.0,
                max_width: 3.0,
                smoothing: 0.3,
                stabilization: Stabilization::Off,
                preserve_corners: false,
                tips: Tips::default(),
                stencil: None,
                texture: None,
            },
            eraser: BrushSettings {
                min_width: 8.0,
                max_width: 20.0,
                smoothing: 0.0,
                stabilization: Stabilization::Off,
                preserve_corners: false,
                tips: Tips::default(),
                stencil: None,
                texture: None,
            },
            eraser_tip: symphony_core::stroke::Tip::Round,
            erase_all_art: false,
            pixel_brush: false,
            lasso_fill: false,
            pixel_gestures: Default::default(),
            erase_all_layers: false,
            erase_all_frames: false,
            line_edit_radius: 40.0,
            line_edit_strength: 1.0,
            line_sculpt: LineSculpt::Push,
            point_reduction: 1.0,
            show_selected_points: false,
            guide_axis: None,
            guide_find: None,
            cutter_mode: false,
            line_points: Vec::new(),
            line_touched: Vec::new(),
            swatch,
            pressure_gamma: 1.0,
            onion: Onion {
                on: false,
                before: 1,
                after: 1,
                opacity: 0.45,
                alignment: Default::default(),
                alignment_edit: None,
            },
            brush_size_cursor: true,
            apply_mode: ApplyMode::default(),
            match_edit: None,
            pen_modes: false,
            light_table: false,
            play_range: None,
            loop_playback: true,
            last_pen: Tool::Brush,
            selection: Selection::default(),
            paint_mode: PaintMode::Paint,
            colour_inside_lines: false,
            link_bucket_fills: true,
            show_strokes: false,
            respect_protected: true,
            art: ArtLayer::LineArt,
            art_preview: true,
            overlay_underlay: false,
            size_follows_zoom: false,
            stroke_detail: 0.6,
            colours: CanvasColours::default(),
            marquee_mode: false,
            line_shape: LineShape::Line,
            easy_drag: true,
            clipboard: Vec::new(),
            drawing_clipboard: None,
            clipboard_fills: Vec::new(),
            chart_clipboard: None,
            text_style: Default::default(),
            animate: true,
            notice: None,
            manual_request: None,
            code_editor: None,
        }
    }

    /// The demo scene used for screenshots and first impressions.
    pub fn demo() -> Self {
        let mut s = Self::new_scene();
        s.doc.settings.length = 48;
        s.rename_layer(0, "Head");
        s.add_layer_named("Body", 1);
        s.add_layer_named("BG", 2);
        let art: [(usize, Vec<Vec<Point>>, usize); 3] = [
            (
                0,
                vec![
                    demo_circle(0.0, -180.0, 110.0),
                    demo_circle(-38.0, -195.0, 12.0),
                    demo_circle(38.0, -195.0, 12.0),
                ],
                0,
            ),
            (
                1,
                vec![demo_line(&[
                    (-90.0, -60.0),
                    (-120.0, 120.0),
                    (-60.0, 300.0),
                    (60.0, 300.0),
                    (120.0, 120.0),
                    (90.0, -60.0),
                ])],
                0,
            ),
            (
                2,
                vec![demo_line(&[
                    (-900.0, 380.0),
                    (-300.0, 340.0),
                    (300.0, 360.0),
                    (900.0, 330.0),
                ])],
                4,
            ),
        ];
        for (layer, strokes, swatch) in art {
            s.put_demo_art(layer, strokes, swatch, 48);
        }
        // Paint the head with skin, so the demo shows ink and paint.
        let line = s.swatch;
        s.swatch = s.doc.palette.swatches[1].id;
        s.paint_at(0, 1, 0.0, -130.0, 1.0);
        s.swatch = line;
        let mut peg = s.doc.peg(0).cloned().unwrap_or_default();
        peg.x.set_key(1, 0.0);
        peg.x.set_key(24, 120.0);
        peg.x.set_key(48, 0.0);
        s.set_peg(0, peg);
        s.history.clear();
        s.saved_version = s.doc.version;
        s
    }

    /// Brush strokes on `layer`'s drawing at frame 1, held for `frames`.
    /// An empty Brush stroke in the current colour, `width` wide
    /// (screenshot scenes fill in its points).
    pub fn new_demo_stroke(&mut self, width: f32) -> Stroke {
        Stroke {
            id: self.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch: self.swatch,
            min_width: width,
            max_width: width,
            points: Vec::new(),
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        }
    }

    fn put_demo_art(&mut self, layer: usize, strokes: Vec<Vec<Point>>, swatch: usize, frames: u32) {
        self.put_demo_strokes(layer, strokes, swatch, frames, (1.0, 9.0));
    }

    fn put_demo_strokes(
        &mut self,
        layer: usize,
        strokes: Vec<Vec<Point>>,
        swatch: usize,
        frames: u32,
        (min_width, max_width): (f32, f32),
    ) {
        let swatch = self.doc.palette.swatches[swatch].id;
        for points in strokes {
            let st = Stroke {
                id: self.doc.ids.fresh(),
                kind: StrokeKind::Brush,
                art: Default::default(),
                swatch,
                min_width,
                max_width,
                points,
                tips: Default::default(),
                texture: None,
                shape: Vec::new(),
            };
            self.commit_stroke(layer, 1, st);
        }
        let col = self.doc.layers[layer].column;
        if let Some(d) = self.doc.exposed(layer, 1) {
            if let Some(c) = self.doc.xsheet.column_mut(col) {
                c.expose(d, 1, frames);
            }
        }
    }

    /// The website's showcase scene: a bouncing ball and the ground. Plain
    /// shapes on purpose; the public pages show no placeholder character.
    pub fn showcase_ball() -> Self {
        let mut s = Self::new_scene();
        s.doc.settings.length = 36;
        s.rename_layer(0, "Ball");
        s.add_layer_named("Ground", 1);
        // The ball sits where the bounce chart starts (see main.rs).
        s.put_demo_art(0, vec![demo_circle(-720.0, -200.0, 62.0)], 0, 36);
        s.put_demo_art(
            1,
            vec![demo_line(&[(-900.0, 312.0), (0.0, 308.0), (900.0, 312.0)])],
            4,
            36,
        );
        let line = s.swatch;
        s.swatch = s.doc.palette.swatches[5].id;
        s.paint_at(0, 1, -720.0, -200.0, 1.0);
        s.swatch = line;
        s.history.clear();
        s.saved_version = s.doc.version;
        s
    }

    /// The website's smart-rig demo: a whole skeleton (spine, neck, head,
    /// arms, legs) whose hips bob and sway while its feet stay planted.
    /// Only the legs and hips have drawings; the rest shows as bones. The
    /// feet are held by Locked anchors, and every frame moves the hips with
    /// the same solve as dragging the skeleton in Camera. Plain shapes;
    /// the public pages show no placeholder character.
    pub fn showcase_rig() -> Self {
        use symphony_core::rig::{AnchorKind, Bone};
        const FRAMES: u32 = 24;
        const HIP_Y: f32 = -60.0;
        const LEG: f32 = 200.0;
        let mut s = Self::new_scene();
        s.doc.settings.length = FRAMES;
        s.animate = true;
        s.rename_layer(0, "Ground");
        for (i, name) in ["Left foot", "Right foot", "Left leg", "Right leg", "Hips"]
            .into_iter()
            .enumerate()
        {
            s.add_layer_named(name, i + 1);
        }
        let capsule = |a: (f32, f32), b: (f32, f32), n: usize| -> Vec<Point> {
            (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    Point {
                        x: a.0 + (b.0 - a.0) * t,
                        y: a.1 + (b.1 - a.1) * t,
                        pressure: 1.0,
                        width_offset: 0.0,
                        pen: Default::default(),
                    }
                })
                .collect()
        };
        let bone = |length: f32, rest_angle: f32, origin: [f32; 2]| {
            NodeKind::Bone(Bone {
                length,
                rest_angle,
                origin,
                bend_radius: 110.0,
                ..Bone::default()
            })
        };

        let g = &mut s.doc.graph;
        let skeleton = g.add("Body rig", NodeKind::Skeleton(PegParams::default()));
        // Spine up from the hips, then the neck and head.
        let chain = |g: &mut symphony_core::graph::Graph,
                     parent: NodeId,
                     parts: &[(&str, f32, f32)],
                     origin: [f32; 2]| {
            let mut up = parent;
            let mut ids = Vec::new();
            for &(name, length, angle) in parts {
                let id = g.add(name, bone(length, angle, origin));
                g.connect(up, id, 0);
                ids.push(id);
                up = id;
            }
            ids
        };
        let spine = chain(
            g,
            skeleton,
            &[
                ("Spine", 150.0, -90.0),
                ("Chest", 110.0, 0.0),
                ("Neck", 45.0, 0.0),
                ("Head", 85.0, 0.0),
            ],
            [0.0, HIP_Y],
        );
        let chest = spine[1];
        // Shoulders out to the sides, arms hanging from them with the
        // elbows a little bent.
        let arms: Vec<Vec<NodeId>> = [("Left", -90.0, -78.0, 18.0), ("Right", 90.0, 78.0, -18.0)]
            .into_iter()
            .map(|(side, shoulder, arm, elbow)| {
                chain(
                    g,
                    chest,
                    &[
                        (&format!("{side} shoulder"), 60.0, shoulder),
                        (&format!("{side} upper arm"), 120.0, arm),
                        (&format!("{side} forearm"), 110.0, elbow),
                    ],
                    [0.0; 2],
                )
            })
            .collect();
        // Legs hang straight in their rest pose, so their drawings can be
        // straight; a little bend sets which way the knees go (forward).
        let legs = [-60.0_f32, 60.0];
        let shins: Vec<NodeId> = legs
            .iter()
            .map(|&x| {
                let ids = chain(
                    g,
                    skeleton,
                    &[("thigh", LEG, 90.0), ("shin", LEG, 0.0)],
                    [x, HIP_Y],
                );
                for (id, turn) in [(ids[0], -12.0), (ids[1], 24.0)] {
                    if let Some(NodeKind::Bone(b)) = g.node_mut(id).map(|n| &mut n.kind) {
                        b.rotation.set_key(1, turn);
                    }
                }
                ids[1]
            })
            .collect();
        for (i, &shin) in shins.iter().enumerate() {
            let side = if i == 0 { "Left" } else { "Right" };
            let thigh = g.parent_bone(shin).unwrap_or(shin);
            for (id, part) in [(thigh, "thigh"), (shin, "shin")] {
                if let Some(n) = g.node_mut(id) {
                    n.name = format!("{side} {part}");
                }
            }
        }

        // Drawings: the legs (straight, as rest), the hips, the shoes where
        // the ankles start, and the ground.
        for (i, &x) in legs.iter().enumerate() {
            let leg = capsule((x, HIP_Y), (x, HIP_Y + 2.0 * LEG), 40);
            s.put_demo_strokes(3 + i, vec![leg], 2, FRAMES, (46.0, 46.0));
            let node = s.doc.layers[3 + i].node;
            s.doc.graph.connect(shins[i], node, 0);
        }
        let hips = capsule((-95.0, HIP_Y - 10.0), (95.0, HIP_Y - 10.0), 12);
        s.put_demo_strokes(5, vec![hips], 2, FRAMES, (80.0, 80.0));
        let hips_node = s.doc.layers[5].node;
        s.doc.graph.connect(skeleton, hips_node, 0);
        s.frame = 1;
        for (i, &shin) in shins.iter().enumerate() {
            let (x, y) = s
                .doc
                .graph
                .bone_pose(shin, 1)
                .map_or((0.0, 0.0), |p| p.tip());
            let shoe = capsule((x - 10.0, y + 22.0), (x + 60.0, y + 26.0), 8);
            s.put_demo_strokes(1 + i, vec![shoe], 0, FRAMES, (44.0, 44.0));
            crate::views::rig_edit::set_anchor_mode(&mut s, shin, Some(AnchorKind::Locked));
        }
        let floor = s
            .doc
            .graph
            .bone_pose(shins[0], 1)
            .map_or(300.0, |p| p.tip().1 + 52.0);
        s.put_demo_art(
            0,
            vec![demo_line(&[
                (-700.0, floor + 4.0),
                (0.0, floor),
                (700.0, floor + 4.0),
            ])],
            4,
            FRAMES,
        );

        // Key the starting pose on frame 1 (peg, anchors), so the keys the
        // moves below add don't reach back to it.
        if let Some(NodeKind::Skeleton(peg)) = s.doc.graph.node_mut(skeleton).map(|n| &mut n.kind) {
            peg.x.set_key(1, 0.0);
            peg.y.set_key(1, 0.0);
        }
        for &shin in &shins {
            if let Some(NodeKind::Bone(b)) = s.doc.graph.node_mut(shin).map(|n| &mut n.kind) {
                if let Some(anchor) = b.anchor.as_mut() {
                    for v in anchor.target.iter_mut() {
                        let at = v.at(1);
                        v.set_key(1, at);
                    }
                }
            }
        }
        // The hips bob down twice a loop and sway once, moved the way a
        // drag in Camera moves them: the anchors hold the feet.
        for f in 2..=FRAMES + 1 {
            let t = (f - 1) as f32 / FRAMES as f32 * std::f32::consts::TAU;
            s.frame = f;
            crate::views::rig_edit::translate_skeleton(
                &mut s,
                skeleton,
                [45.0 * t.sin(), 30.0 - 30.0 * (2.0 * t).cos()],
            );
        }
        // The upper body: a little counter-sway, and arms swinging with
        // the forearms trailing.
        for f in 1..=FRAMES + 1 {
            let t = (f - 1) as f32 / FRAMES as f32 * std::f32::consts::TAU;
            let mut key = |id: NodeId, value: f32| {
                if let Some(NodeKind::Bone(b)) = s.doc.graph.node_mut(id).map(|n| &mut n.kind) {
                    b.rotation.set_key(f, value);
                }
            };
            key(spine[0], -6.0 * t.sin());
            key(spine[2], 5.0 * t.sin());
            for (i, arm) in arms.iter().enumerate() {
                let side = if i == 0 { 1.0 } else { -1.0 };
                key(arm[1], 8.0 * side * t.sin());
                key(arm[2], 9.0 * side * (t - 0.8).sin());
            }
        }
        s.frame = 1;
        s.tool = Tool::Transform;
        s.selected_node = Some(skeleton);
        s.history.clear();
        s.saved_version = s.doc.version;
        s
    }

    pub fn dirty(&self) -> bool {
        self.doc.version != self.saved_version
    }

    pub fn name(&self) -> String {
        self.path
            .as_deref()
            .map(symphony_io::project_name)
            .unwrap_or_else(|| "Untitled scene".into())
    }

    pub fn length(&self) -> u32 {
        self.doc.settings.length
    }

    pub fn layer_count(&self) -> usize {
        self.doc.layers.len()
    }

    pub fn layer_name(&self, i: usize) -> &str {
        self.doc.column(i).map(|c| c.name.as_str()).unwrap_or("")
    }

    pub fn layer_visible(&self, i: usize) -> bool {
        self.doc.column(i).is_some_and(|c| c.visible)
    }

    /// Name of the drawing exposed on `layer` at `frame`.
    pub fn drawing_name(&self, layer: usize, frame: u32) -> Option<&str> {
        let id = self.doc.exposed(layer, frame)?;
        self.doc.drawings.get(&id).map(|d| d.name.as_str())
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.notice = Some(text.into());
    }

    // ---- Undo ------------------------------------------------------------

    pub fn toggle_onion(&mut self) {
        self.onion.on = !self.onion.on;
        if !self.onion.on {
            self.onion.alignment_edit = None;
        }
    }

    pub fn begin_onion_alignment(&mut self) {
        if self.onion.before == 0 && self.onion.after == 0 {
            self.note("Show a previous or next drawing to align onion skins.");
            return;
        }
        self.onion.on = true;
        // Reopening Align through Search must preserve Escape's original snapshot.
        if self.onion.alignment_edit.is_none() {
            let (prev, next) = self.onion_drawings();
            let side = usize::from(self.onion.before == 0 || (prev.is_empty() && !next.is_empty()));
            self.onion.alignment_edit = Some((self.onion.alignment, side));
        }
    }

    pub fn undo(&mut self) {
        // The status bar says what was undone and how much history is left.
        match self.history.undo(&mut self.doc) {
            Some(name) => {
                self.selection.cut_outline = None;
                let left = self.history.undo_len();
                self.note(if left == 0 {
                    format!("Undid {name} · nothing more to undo")
                } else {
                    format!("Undid {name} · {left} more")
                });
            }
            None => self.note("Nothing to undo"),
        }
        self.clamp_selection();
    }

    pub fn redo(&mut self) {
        match self.history.redo(&mut self.doc) {
            Some(name) => {
                self.selection.cut_outline = None;
                self.note(format!("Redid {name}"));
            }
            None => self.note("Nothing to redo"),
        }
        self.clamp_selection();
    }

    /// End the current gesture (drag, erase), so it undoes as one step.
    /// The Camera lens's focal distance in guide units (the frame's width
    /// seen across its field of view), at the current frame.
    pub fn guide_focal(&self) -> f32 {
        let fov = self.doc.camera_fov.at(self.frame);
        let fov = if fov.is_finite() {
            fov.clamp(6.0, 150.0)
        } else {
            60.0
        };
        symphony_core::guide::focal_of_fov(self.doc.settings.width.max(1) as f32, fov)
    }

    /// Change the drawing guides, undoably. `gesture`: part of an ongoing
    /// drag or edit, one undo step until `end_gesture`.
    pub fn set_guides(&mut self, after: symphony_core::guide::Guides, gesture: bool) {
        if after == self.doc.guides {
            return;
        }
        let edit = Edit::SetGuides {
            before: Box::new(self.doc.guides.clone()),
            after: Box::new(after),
        };
        if gesture {
            self.history
                .apply_merged(&mut self.doc, "Change guides", "guides", edit);
        } else {
            self.history
                .apply(&mut self.doc, "Change guides", vec![edit]);
        }
    }

    /// Add a guide of `kind`, placed for the Camera's lens, and make it
    /// the one being edited.
    pub fn add_guide(&mut self, kind: symphony_core::guide::GuideKind) {
        let mut guides = self.doc.guides.clone();
        let (w, h) = (
            self.doc.settings.width as f32,
            self.doc.settings.height as f32,
        );
        guides.list.push(symphony_core::guide::Guide::new(
            kind,
            w,
            h,
            self.guide_focal(),
        ));
        guides.current = guides.list.len() - 1;
        guides.shown = true;
        self.set_guides(guides, false);
    }

    /// Set the Camera's field of view (keyed at this frame when it's
    /// animated) and lens, as part of a gesture.
    pub fn set_camera_lens(&mut self, fov: f32, lens: symphony_core::camera::Lens) {
        use symphony_core::anim::Value;
        let before = self.doc.camera_fov.clone();
        let mut after = before.clone();
        if (fov - before.at(self.frame)).abs() > 1e-4 {
            if matches!(before, Value::Keys(_)) {
                after.set_key(self.frame, fov);
            } else {
                after = Value::Constant(fov);
            }
        }
        if after != before {
            self.history.apply_merged(
                &mut self.doc,
                "Change Camera lens",
                "guide-lens",
                Edit::SetCameraFov { before, after },
            );
        }
        if lens != self.doc.camera.lens {
            let before = self.doc.camera.clone();
            let mut after = before.clone();
            after.lens = lens;
            self.history.apply_merged(
                &mut self.doc,
                "Change Camera lens",
                "guide-lens",
                Edit::SetCamera {
                    before: Box::new(before),
                    after: Box::new(after),
                },
            );
        }
    }

    pub fn end_gesture(&mut self) {
        self.finish_pixel_erase();
        self.history.seal();
    }

    /// Make sure the folder new paint tiles are written to is one the
    /// scene looks in.
    fn paint_dir(&mut self) -> Option<std::path::PathBuf> {
        let dir = crate::import::cache_dir()?;
        if !self.doc.media_dirs.contains(&dir) {
            self.doc.media_dirs.push(dir.clone());
        }
        Some(dir)
    }

    /// New tiles for `drawing`: kept in the scene's media under their
    /// content key, held in memory and written to disk off the UI thread.
    /// Blank tiles are dropped. Returns the drawing's tile list after.
    fn place_tiles(
        &mut self,
        drawing: Id,
        changed: Vec<([i32; 2], symphony_render::Pixmap)>,
    ) -> Option<Vec<PlacedImage>> {
        use symphony_render::paint;
        let dir = self.paint_dir()?;
        let mut after = self.doc.drawings.get(&drawing)?.paint.clone();
        let mut writes = Vec::new();
        for (t, pix) in changed {
            after.retain(|p| paint::tile_of(p) != t);
            if paint::is_blank(&pix) {
                continue;
            }
            let key = paint::key_of(&pix);
            let pix = std::sync::Arc::new(pix);
            paint::hold(key, pix.clone());
            self.doc.media.entry(key).or_insert(Media {
                kind: MediaKind::Image,
                file: paint::file_name(key),
                name: "Pixel paint".into(),
                size: [paint::TILE, paint::TILE],
                seconds: 0.0,
            });
            after.push(PlacedImage {
                media: key,
                rect: paint::tile_rect(t),
            });
            writes.push((key, pix));
        }
        paint::write(dir, writes);
        Some(after)
    }

    /// A pixel brush stroke: stamped into the pixels of the drawing at
    /// (`layer`, `frame`) instead of kept as a line. One undo step.
    pub fn paint_stroke(&mut self, layer: usize, frame: u32, stroke: Stroke) {
        let Some(col) = self.doc.layers.get(layer).map(|l| l.column) else {
            return;
        };
        let mut edits = Vec::new();
        let drawing = match self.doc.exposed(layer, frame) {
            Some(d) => d,
            None => {
                let d = self.doc.make_drawing(col);
                let id = d.id;
                edits.push(Edit::AddDrawing { drawing: d });
                edits.push(Edit::SetCells {
                    column: col,
                    from: frame,
                    before: vec![None],
                    after: vec![Some(id)],
                });
                id
            }
        };
        let before = self
            .doc
            .drawings
            .get(&drawing)
            .map(|d| d.paint.clone())
            .unwrap_or_default();
        let changed = symphony_render::paint::bake(&self.doc, &before, &stroke);
        if changed.is_empty() {
            return;
        }
        // A new drawing has to exist before its tiles can be listed.
        if !edits.is_empty() {
            self.history
                .apply(&mut self.doc, "Pixel brush stroke", edits);
            edits = Vec::new();
        }
        let Some(after) = self.place_tiles(drawing, changed) else {
            return;
        };
        edits.push(Edit::SetPaint {
            drawing,
            before,
            after,
        });
        self.history
            .apply(&mut self.doc, "Pixel brush stroke", edits);
    }

    /// The eraser over pixel paint (discs in drawing units). Tiles change
    /// live in memory; the drag becomes one undo step when it ends.
    fn erase_pixels(&mut self, drawing: Id, discs: &[symphony_vector::cut::Disc]) {
        use symphony_render::paint;
        let Some(start) = self.doc.drawings.get(&drawing).map(|d| d.paint.clone()) else {
            return;
        };
        if start.is_empty() && !self.pixel_gestures.contains_key(&drawing) {
            return;
        }
        let gesture = self
            .pixel_gestures
            .entry(drawing)
            .or_insert_with(|| PixelGesture {
                before: start,
                tiles: Default::default(),
                interim: Vec::new(),
            });
        let Some(reach) = discs
            .iter()
            .map(|(c, r)| [c[0] - r, c[1] - r, c[0] + r, c[1] + r])
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
        else {
            return;
        };
        let px = [
            (reach[0] * paint::SCALE).floor() as i32 - 1,
            (reach[1] * paint::SCALE).floor() as i32 - 1,
            (reach[2] * paint::SCALE).ceil() as i32 + 1,
            (reach[3] * paint::SCALE).ceil() as i32 + 1,
        ];
        let mut touched = Vec::new();
        for t in paint::covered_tiles(px) {
            let Some(existing) = gesture.before.iter().find(|p| paint::tile_of(p) == t) else {
                continue;
            };
            let pix = match gesture.tiles.entry(t) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let Some(pix) = paint::tile_pixels(&self.doc, Some(existing)) else {
                        continue;
                    };
                    e.insert(pix)
                }
            };
            let art = self.doc.settings.pixel_art;
            let erased = if art.on {
                paint::erase_cells(pix, t, discs, art.size.max(1) as f32)
            } else {
                paint::erase(pix, t, discs)
            };
            if erased {
                touched.push(t);
            }
        }
        if touched.is_empty() {
            return;
        }
        // Show the erased tiles now under keys of their own (not saved).
        let mut shown = self.doc.drawings[&drawing].paint.clone();
        for t in touched {
            let pix = std::sync::Arc::new(gesture.tiles[&t].clone());
            let key = (1u64 << 63) | self.doc.ids.fresh().0;
            paint::hold(key, pix);
            gesture.interim.push(key);
            if let Some(tile) = shown.iter_mut().find(|p| paint::tile_of(p) == t) {
                if let Some(old) = gesture.interim.iter().position(|k| *k == tile.media) {
                    paint::release(gesture.interim.remove(old));
                }
                tile.media = key;
            }
        }
        if let Some(d) = self.doc.drawings.get_mut(&drawing) {
            d.paint = shown;
        }
    }

    /// The eraser drag over pixel paint ended: its tiles become real ones
    /// (written to disk) in the same undo step as the rest of the erase.
    fn finish_pixel_erase(&mut self) {
        for (drawing, g) in std::mem::take(&mut self.pixel_gestures) {
            if let Some(d) = self.doc.drawings.get_mut(&drawing) {
                d.paint = g.before.clone();
            }
            let changed: Vec<_> = g.tiles.into_iter().collect();
            if let Some(after) = self.place_tiles(drawing, changed) {
                if after != g.before {
                    self.history.apply_merged(
                        &mut self.doc,
                        "Erase",
                        "erase",
                        Edit::SetPaint {
                            drawing,
                            before: g.before,
                            after,
                        },
                    );
                }
            }
            for key in g.interim {
                symphony_render::paint::release(key);
            }
        }
    }

    pub fn clamp_selection(&mut self) {
        self.frame = self.frame.clamp(1, self.length().max(1));
        if self.doc.palette.get(self.swatch).is_none() {
            if let Some(first) = self.doc.palette.swatches.first() {
                self.swatch = first.id;
            }
        }
        self.selected = self.selected.min(self.layer_count().saturating_sub(1));
    }

    // ---- Drawing ---------------------------------------------------------

    /// Add a finished stroke. On an empty cell this creates the next
    /// numbered drawing there first, like Harmony, all in one undo step.
    pub fn commit_stroke(&mut self, layer: usize, frame: u32, stroke: Stroke) {
        self.commit_strokes(layer, frame, vec![stroke]);
    }

    /// Add strokes (a line and the copies a symmetry, pattern or loop
    /// guide makes of it) as one undo step.
    pub fn commit_strokes(&mut self, layer: usize, frame: u32, strokes: Vec<Stroke>) {
        let Some(col) = self.doc.layers.get(layer).map(|l| l.column) else {
            return;
        };
        let Some(kind) = strokes.first().map(|s| s.kind) else {
            return;
        };
        let name = match kind {
            StrokeKind::Brush => "Brush stroke",
            StrokeKind::Pencil => "Pencil stroke",
            StrokeKind::Invisible => "Close gap",
        };
        let mut edits = Vec::new();
        let drawing = match self.doc.exposed(layer, frame) {
            Some(d) => d,
            None => {
                let d = self.doc.make_drawing(col);
                let id = d.id;
                edits.push(Edit::AddDrawing { drawing: d });
                edits.push(Edit::SetCells {
                    column: col,
                    from: frame,
                    before: vec![None],
                    after: vec![Some(id)],
                });
                id
            }
        };
        edits.extend(
            strokes
                .into_iter()
                .map(|stroke| Edit::AddStroke { drawing, stroke }),
        );
        self.history.apply(&mut self.doc, name, edits);
    }

    /// Add typed text to the drawing at (`layer`, `frame`) as letter
    /// shapes (vector strokes in the current colour, on the current art
    /// layer), with its top-left (or aligned) point at `at` in drawing
    /// space. One undo step. Returns how many shapes it made.
    pub fn add_text(&mut self, layer: usize, frame: u32, at: [f32; 2], text: &str) -> usize {
        self.write_text(layer, frame, Affine::translate(at[0], at[1]), text, None)
    }

    pub fn write_text(
        &mut self,
        layer: usize,
        frame: u32,
        transform: Affine,
        text: &str,
        previous: Option<Id>,
    ) -> usize {
        let shapes = crate::vector_import::text_shapes(text, &self.text_style);
        let existing = self
            .doc
            .exposed(layer, frame)
            .and_then(|id| self.doc.drawings.get(&id));
        let before = previous
            .and_then(|id| existing?.text.iter().find(|object| object.id == id))
            .cloned();
        if (previous.is_some() && before.is_none())
            || (shapes.is_empty() && !text.trim().is_empty())
        {
            return 0;
        }
        if before
            .as_ref()
            .is_some_and(|object| object.text == text && object.style == self.text_style)
        {
            return 0;
        }
        if shapes.is_empty() && before.is_none() {
            return 0;
        }
        let Some(col) = self.doc.layers.get(layer).map(|l| l.column) else {
            return 0;
        };
        let mut edits = Vec::new();
        let drawing = match self.doc.exposed(layer, frame) {
            Some(d) => d,
            None => {
                let d = self.doc.make_drawing(col);
                let id = d.id;
                edits.push(Edit::AddDrawing { drawing: d });
                edits.push(Edit::SetCells {
                    column: col,
                    from: frame,
                    before: vec![None],
                    after: vec![Some(id)],
                });
                id
            }
        };
        let (art, swatch) = before
            .as_ref()
            .and_then(|object| {
                let drawing = self.doc.drawings.get(&drawing)?;
                let glyph = drawing
                    .strokes
                    .iter()
                    .find(|stroke| object.glyphs.contains(&stroke.id))?;
                Some((glyph.art, glyph.swatch))
            })
            .unwrap_or((self.art, self.swatch));
        let mut glyphs = Vec::new();
        let mut replacement = Vec::new();
        for shape in shapes {
            let shape = shape
                .into_iter()
                .map(|ring| {
                    ring.into_iter()
                        .map(|p| {
                            let (x, y) = transform.apply(p[0], p[1]);
                            [x, y]
                        })
                        .collect()
                })
                .collect();
            let id = self.doc.ids.fresh();
            glyphs.push(id);
            replacement.push(Stroke {
                id,
                kind: StrokeKind::Brush,
                art,
                swatch,
                min_width: 1.0,
                max_width: 1.0,
                points: Vec::new(),
                tips: Default::default(),
                texture: None,
                shape,
            });
        }
        if let Some(object) = &before {
            if let Some(drawing_doc) = self.doc.drawings.get(&drawing) {
                let existing = drawing_doc
                    .strokes
                    .iter()
                    .enumerate()
                    .filter(|(_, stroke)| object.glyphs.contains(&stroke.id));
                let mut existing = existing.rev().peekable();
                while let Some((index, stroke)) = existing.next() {
                    if existing.peek().is_none() {
                        edits.push(Edit::ReplaceStroke {
                            drawing,
                            index,
                            before: stroke.clone(),
                            after: std::mem::take(&mut replacement),
                        });
                    } else {
                        edits.push(Edit::RemoveStroke {
                            drawing,
                            index,
                            stroke: stroke.clone(),
                        });
                    }
                }
            }
        }
        edits.extend(
            replacement
                .into_iter()
                .map(|stroke| Edit::AddStroke { drawing, stroke }),
        );
        let count = glyphs.len();
        let after = (!glyphs.is_empty()).then(|| symphony_core::stroke::TextObject {
            id: before
                .as_ref()
                .map_or_else(|| self.doc.ids.fresh(), |object| object.id),
            text: text.to_owned(),
            style: self.text_style.clone(),
            transform,
            glyphs,
        });
        let name = if before.is_some() {
            "Edit text"
        } else {
            "Add text"
        };
        edits.push(Edit::SetText {
            drawing,
            before,
            after,
        });
        self.history.apply(&mut self.doc, name, edits);
        count
    }

    /// Erase strokes by ID from `drawing`. Repeated calls during one eraser
    /// gesture undo as a single step.
    /// Harmony's Eraser on vector art, over discs in drawing space.
    /// Brush strokes and paint lose exactly the eraser's shape (they become
    /// outlines); pencil lines, textured strokes and invisible lines are cut
    /// along their centreline with the eraser's tip style. Works on the
    /// current art layer, or all of them with "Apply to all art layers".
    /// Pieces keep their depth; a whole drag is one undo step (call
    /// `end_gesture`).
    pub fn erase(&mut self, drawing: Id, eraser: &[symphony_vector::cut::Disc]) {
        use symphony_vector::shape;
        self.erase_pixels(drawing, eraser);
        let all_art = self.erase_all_art;
        let art = self.art;
        let tip = self.eraser_tip;
        let on = |a: ArtLayer| all_art || a == art;
        let Some(d) = self.doc.drawings.get(&drawing) else {
            return;
        };
        let poly = shape::eraser_shape(eraser);
        // The eraser's reach, to skip everything nowhere near it quickly.
        let Some(reach) = eraser
            .iter()
            .map(|(c, r)| ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r]))
            .reduce(|(a0, a1), (b0, b1)| {
                (
                    [a0[0].min(b0[0]), a0[1].min(b0[1])],
                    [a1[0].max(b1[0]), a1[1].max(b1[1])],
                )
            })
        else {
            return;
        };
        let near = |lo: [f32; 2], hi: [f32; 2]| {
            lo[0] <= reach.1[0] && lo[1] <= reach.1[1] && hi[0] >= reach.0[0] && hi[1] >= reach.0[1]
        };
        // What changes, worked out first (each stroke on its own, so
        // across the cores: building a stroke's outline the first time the
        // eraser touches it is the slow part), then applied one edit at a
        // time in drawing order.
        use rayon::prelude::*;
        let textures = &self.doc.textures;
        let candidates: Vec<&Stroke> = d
            .strokes
            .iter()
            .filter(|st| on(st.art))
            .filter(|st| symphony_vector::bounds(st).is_some_and(|(lo, hi)| near(lo, hi)))
            .collect();
        let work = |st: &&Stroke| -> Option<(Id, Vec<Stroke>)> {
            let st = *st;
            {
                // Brush strokes, textured or not, lose exactly the eraser's
                // shape; a textured one keeps its texture, clipped to it.
                if st.kind != StrokeKind::Brush {
                    return symphony_vector::cut::cut(st, eraser, tip).map(|p| (st.id, p));
                }
                // A vector brush's outline is its merged stamps.
                let outlines = match st.texture.filter(|t| t.vector) {
                    Some(tex) => symphony_vector::stamped::vector_brush_shapes(
                        st,
                        &tex,
                        tex.tip.and_then(|k| textures.get(&k)),
                    ),
                    None => shape::outline(st),
                };
                let mut hit = false;
                let mut left: Vec<shape::Shape> = Vec::new();
                for o in &outlines {
                    match shape::erase(o, &poly) {
                        Some(parts) => {
                            hit = true;
                            left.extend(parts);
                        }
                        None => left.push(o.clone()),
                    }
                }
                hit.then(|| {
                    let pieces = left
                        .into_iter()
                        .map(|sh| Stroke {
                            shape: sh,
                            ..st.clone()
                        })
                        .collect();
                    (st.id, pieces)
                })
            }
        };
        // A single stroke isn't worth waking the other cores for.
        let strokes: Vec<(Id, Vec<Stroke>)> = if candidates.len() > 1 {
            candidates.par_iter().filter_map(work).collect()
        } else {
            candidates.iter().filter_map(work).collect()
        };
        let fills: Vec<(Id, Vec<symphony_core::stroke::Fill>)> = d
            .fills
            .iter()
            .filter(|f| on(f.art))
            .filter_map(|f| {
                let parts = shape::erase(&f.contours, &poly)?;
                let pieces = parts
                    .into_iter()
                    .map(|contours| symphony_core::stroke::Fill {
                        contours,
                        linked: None,
                        ..f.clone()
                    })
                    .collect();
                Some((f.id, pieces))
            })
            .collect();
        for (id, mut pieces) in strokes {
            let Some(index) = self
                .doc
                .drawings
                .get(&drawing)
                .and_then(|d| d.strokes.iter().position(|x| x.id == id))
            else {
                continue;
            };
            let before = self.doc.drawings[&drawing].strokes[index].clone();
            for p in &mut pieces {
                p.id = self.doc.ids.fresh();
            }
            self.history.apply_merged(
                &mut self.doc,
                "Erase",
                "erase",
                Edit::ReplaceStroke {
                    drawing,
                    index,
                    before,
                    after: pieces,
                },
            );
        }
        for (id, mut pieces) in fills {
            let Some(index) = self
                .doc
                .drawings
                .get(&drawing)
                .and_then(|d| d.fills.iter().position(|x| x.id == id))
            else {
                continue;
            };
            let before = self.doc.drawings[&drawing].fills[index].clone();
            for p in &mut pieces {
                p.id = self.doc.ids.fresh();
            }
            self.history.apply_merged(
                &mut self.doc,
                "Erase",
                "erase",
                Edit::ReplaceFill {
                    drawing,
                    index,
                    before,
                    after: pieces,
                },
            );
        }
    }

    pub fn can_insert_exposure(&self) -> bool {
        self.doc
            .column(self.selected)
            .is_some_and(|column| !column.locked && column.len().max(self.frame) < 100_000)
    }

    /// Insert into one drawing layer and keep the rest of the scene in place.
    pub fn insert_exposure(&mut self, operation: InsertExposure) {
        if !self.can_insert_exposure() {
            self.note("The drawing layer is locked or has reached the scene frame limit");
            return;
        }
        let Some(column) = self.doc.column(self.selected) else {
            return;
        };
        let (column_id, last) = (column.id, column.len());
        let frame = self.frame + 1;
        let mut edits = Vec::new();
        let (id, title) = match operation {
            InsertExposure::Reuse(id) => {
                if !self
                    .doc
                    .drawings
                    .get(&id)
                    .is_some_and(|drawing| drawing.column == column_id)
                {
                    self.note("Choose a drawing from this layer");
                    return;
                }
                (id, "Reuse drawing")
            }
            InsertExposure::New => {
                let drawing = self.doc.make_drawing(column_id);
                let id = drawing.id;
                edits.push(Edit::AddDrawing { drawing });
                (id, "Insert new drawing")
            }
            InsertExposure::Clone => {
                let Some(id) = column.get(self.frame) else {
                    self.note("There’s no drawing in this frame to clone");
                    return;
                };
                (id, "Clone drawing")
            }
            InsertExposure::Duplicate => {
                let Some(source) = column
                    .get(self.frame)
                    .and_then(|id| self.doc.drawings.get(&id))
                    .cloned()
                else {
                    self.note("There’s no drawing in this frame to duplicate");
                    return;
                };
                let drawing = self.copy_drawing_to_column(source, column_id);
                let id = drawing.id;
                edits.push(Edit::AddDrawing { drawing });
                (id, "Duplicate drawing")
            }
        };
        let Some(cells) = Edit::splice(&self.doc, column_id, frame, 0, vec![Some(id)]) else {
            return;
        };
        edits.push(cells);
        let length = self.length();
        let end = frame.max(last + 1);
        if end > length {
            edits.push(Edit::SetLength {
                before: length,
                after: end,
            });
        }
        self.history.apply(&mut self.doc, title, edits);
        self.frame = frame;
        self.validate_selection();
    }

    fn copy_drawing_to_column(
        &mut self,
        source: symphony_core::stroke::Drawing,
        column_id: Id,
    ) -> symphony_core::stroke::Drawing {
        let mut drawing = self.doc.make_drawing(column_id);
        drawing.strokes = source.strokes;
        drawing.fills = source.fills;
        drawing.image = source.image;
        drawing.text = source.text;
        let mut ids = std::collections::BTreeMap::new();
        for stroke in &mut drawing.strokes {
            let fresh = self.doc.ids.fresh();
            ids.insert(stroke.id, fresh);
            stroke.id = fresh;
        }
        for fill in &mut drawing.fills {
            fill.id = self.doc.ids.fresh();
            if let Some(link) = &mut fill.linked {
                let mapped: Option<Vec<_>> =
                    link.strokes.iter().map(|id| ids.get(id).copied()).collect();
                if let Some(mapped) = mapped {
                    link.strokes = mapped;
                } else {
                    fill.linked = None;
                }
            }
        }
        drawing.text.retain_mut(|object| {
            let mapped: Option<Vec<_>> = object
                .glyphs
                .iter()
                .map(|id| ids.get(id).copied())
                .collect();
            let Some(mapped) = mapped else { return false };
            object.glyphs = mapped;
            object.id = self.doc.ids.fresh();
            true
        });
        drawing
    }

    pub fn copy_exposed_drawing(&mut self) {
        let Some(drawing) = self
            .doc
            .exposed(self.selected, self.frame)
            .and_then(|id| self.doc.drawings.get(&id))
        else {
            return;
        };
        self.drawing_clipboard = Some(drawing.clone());
        self.note("Copied drawing");
    }

    pub fn can_paste_drawing(&self) -> bool {
        self.drawing_clipboard.is_some()
            && self
                .doc
                .column(self.selected)
                .is_some_and(|column| !column.locked)
    }

    pub fn paste_drawing(&mut self) {
        if !self.can_paste_drawing() {
            return;
        }
        let Some(source) = self.drawing_clipboard.clone() else {
            return;
        };
        let Some(column) = self.doc.column(self.selected) else {
            return;
        };
        let (column, before) = (column.id, column.get(self.frame));
        let drawing = self.copy_drawing_to_column(source, column);
        let id = drawing.id;
        self.history.apply(
            &mut self.doc,
            "Paste drawing",
            vec![
                Edit::AddDrawing { drawing },
                Edit::SetCells {
                    column,
                    from: self.frame,
                    before: vec![before],
                    after: vec![Some(id)],
                },
            ],
        );
        self.validate_selection();
    }

    /// Harmony's Create Empty Drawing: a new drawing in the current cell.
    pub fn new_drawing(&mut self) {
        let Some(col) = self.open_column(self.selected) else {
            return;
        };
        let before = self.doc.exposed(self.selected, self.frame);
        let d = self.doc.make_drawing(col);
        let (id, name) = (d.id, d.name.clone());
        self.history.apply(
            &mut self.doc,
            "Create empty drawing",
            vec![
                Edit::AddDrawing { drawing: d },
                Edit::SetCells {
                    column: col,
                    from: self.frame,
                    before: vec![before],
                    after: vec![Some(id)],
                },
            ],
        );
        self.note(format!("Created drawing {name}"));
    }

    // ---- Ink and paint (M5) ---------------------------------------------

    /// The Paint tool at drawing-local (`x`, `y`). `cell` is about one
    /// screen pixel in drawing units, the precision of zone finding.
    pub fn paint_at(&mut self, layer: usize, frame: u32, x: f32, y: f32, cell: f32) {
        use symphony_vector::fill::{find_zone, ZoneError};
        let Some(drawing) = self.doc.exposed(layer, frame) else {
            self.note("There's no drawing here to paint");
            return;
        };
        let Some(d) = self.doc.drawings.get(&drawing) else {
            return;
        };
        let mode = self.paint_mode;
        let swatch = self.swatch;
        let art = self.art;
        // Borrow the actual ink so linked fills follow the original lines.
        let boundaries = || {
            d.strokes
                .iter()
                .filter(|st| {
                    st.art == art || (art == ArtLayer::ColourArt && st.art == ArtLayer::LineArt)
                })
                .collect::<Vec<_>>()
        };
        // Topmost existing zone under the point, on the current art layer.
        let existing = d
            .fills
            .iter()
            .enumerate()
            .rev()
            .find(|(_, f)| f.art == art && f.contains(x, y))
            .map(|(i, f)| (i, f.clone()));
        if let Some((_, fill)) = &existing {
            let changes = match mode {
                PaintMode::Unpaint => true,
                PaintMode::PaintUnpainted => false,
                _ => fill.swatch != swatch,
            };
            if changes && self.is_locked(fill.swatch) {
                self.note_protected(fill.swatch);
                return;
            }
        }
        // A smaller closed area drawn inside existing paint (a shadow in a
        // face) gets paint of its own on top, instead of recolouring the
        // whole zone under it.
        let existing = match (mode, existing) {
            (PaintMode::Paint | PaintMode::PaintUnpainted, Some((index, fill))) => {
                let strokes: Vec<&Stroke> = boundaries();
                let resolution = (cell * 0.5).clamp(0.5, 2.0);
                let inner = symphony_vector::fill::find_zone(&strokes, x, y, resolution)
                    .ok()
                    .filter(|zone| zone_area(zone) < zone_area(&fill.contours) * 0.9);
                // Already painted exactly there: that zone is the one under
                // the point.
                let painted = inner.as_ref().is_some_and(|zone| {
                    d.fills.iter().any(|f| {
                        f.art == art
                            && f.contains(x, y)
                            && (zone_area(&f.contours) - zone_area(zone)).abs()
                                < zone_area(zone) * 0.05
                    })
                });
                if inner.is_some() && !painted {
                    None
                } else {
                    Some((index, fill))
                }
            }
            (_, existing) => existing,
        };
        // (the zone under the point, now, if there's one: the smallest)
        let existing = existing.map(|(index, fill)| {
            d.fills
                .iter()
                .enumerate()
                .filter(|(_, f)| f.art == art && f.contains(x, y))
                .min_by(|a, b| zone_area(&a.1.contours).total_cmp(&zone_area(&b.1.contours)))
                .map_or((index, fill), |(i, f)| (i, f.clone()))
        });
        match (mode, existing) {
            (PaintMode::Unpaint, Some((index, fill))) => {
                self.history.apply(
                    &mut self.doc,
                    "Unpaint",
                    vec![Edit::RemoveFill {
                        drawing,
                        index,
                        fill,
                    }],
                );
            }
            (PaintMode::Paint | PaintMode::Repaint, Some((_, fill))) => {
                if fill.swatch != swatch {
                    self.history.apply(
                        &mut self.doc,
                        "Repaint",
                        vec![Edit::SetFillSwatch {
                            drawing,
                            fill: fill.id,
                            before: fill.swatch,
                            after: swatch,
                        }],
                    );
                }
            }
            (PaintMode::PaintUnpainted, Some(_))
            | (PaintMode::Unpaint | PaintMode::Repaint, None) => {
                // Harmony leaves these alone.
            }
            (PaintMode::Paint | PaintMode::PaintUnpainted, None) => {
                let strokes: Vec<&Stroke> = boundaries();
                let resolution = (cell * 0.5).clamp(0.5, 2.0);
                match find_zone(&strokes, x, y, resolution) {
                    Ok(contours) => {
                        let linked = self
                            .link_bucket_fills
                            .then(|| {
                                crate::paint_links::link(&strokes, &contours, [x, y], resolution)
                            })
                            .flatten();
                        let fill = symphony_core::stroke::Fill {
                            linked,
                            id: self.doc.ids.fresh(),
                            swatch,
                            art,
                            contours,
                        };
                        self.history.apply(
                            &mut self.doc,
                            "Paint",
                            vec![Edit::AddFill { drawing, fill }],
                        );
                    }
                    Err(ZoneError::Open) => self.note(
                        "This area isn't closed. Close the gap (Close Gap tool) and paint again.",
                    ),
                    Err(ZoneError::OnLine) => self.paint_line(drawing, x, y, cell),
                }
            }
        }
    }
}

/// The area a zone covers: its outline's, less its holes'.
fn zone_area(contours: &[Vec<[f32; 2]>]) -> f32 {
    let area = |c: &Vec<[f32; 2]>| {
        let n = c.len();
        (0..n)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum::<f32>()
            .abs()
            / 2.0
    };
    let mut parts = contours.iter().map(area);
    let outside = parts.next().unwrap_or(0.0);
    (outside - parts.sum::<f32>()).max(0.0)
}

impl Session {
    /// Paint on a line recolours the line itself, as in Harmony.
    fn paint_line(&mut self, drawing: Id, x: f32, y: f32, cell: f32) {
        let swatch = self.swatch;
        let Some(d) = self.doc.drawings.get(&drawing) else {
            return;
        };
        let art = self.art;
        let Some(st) = d.strokes.iter().rev().find(|st| {
            st.art == art
                && st.kind != StrokeKind::Invisible
                && symphony_vector::hits(st, x, y, cell * 2.0)
        }) else {
            return;
        };
        if st.swatch == swatch {
            return;
        }
        if self.is_locked(st.swatch) {
            let locked = st.swatch;
            self.note_protected(locked);
            return;
        }
        let before = st.clone();
        let mut after = st.clone();
        after.swatch = swatch;
        self.history.apply(
            &mut self.doc,
            "Paint line",
            vec![Edit::SetStrokes {
                drawing,
                before: vec![before],
                after: vec![after],
            }],
        );
    }

    /// Harmony's Close Gap: from a rough stroke near a gap, join the two
    /// nearest line ends with an invisible stroke. `reach` is how far from
    /// the rough stroke to look for line ends, in drawing units.
    pub fn close_gap(&mut self, layer: usize, frame: u32, rough: &[Point], reach: f32) {
        let Some(drawing) = self.doc.exposed(layer, frame) else {
            self.note("There's no drawing here to close a gap in");
            return;
        };
        let Some(d) = self.doc.drawings.get(&drawing) else {
            return;
        };
        let near = |p: &Point| {
            rough
                .iter()
                .map(|r| (r.x - p.x).hypot(r.y - p.y))
                .fold(f32::MAX, f32::min)
        };
        // Line ends close to the rough stroke, on the current art layer.
        // Colour Art lines are invisible strokes made from Line Art, so
        // they count there.
        let art = self.art;
        let ends: Vec<(usize, Point)> = d
            .strokes
            .iter()
            .enumerate()
            .filter(|(_, st)| st.art == art)
            .filter(|(_, st)| art != ArtLayer::LineArt || st.kind != StrokeKind::Invisible)
            .flat_map(|(i, st)| {
                st.points
                    .first()
                    .into_iter()
                    .chain(st.points.last())
                    .map(move |p| (i, *p))
            })
            .filter(|(_, p)| near(p) <= reach)
            .collect();
        let mut best: Option<(f32, Point, Point)> = None;
        for a in 0..ends.len() {
            for b in a + 1..ends.len() {
                let (pa, pb) = (ends[a].1, ends[b].1);
                let dist = (pa.x - pb.x).hypot(pa.y - pb.y);
                if dist > 1e-3 && best.is_none_or(|(bd, _, _)| dist < bd) {
                    best = Some((dist, pa, pb));
                }
            }
        }
        let Some((_, a, b)) = best else {
            self.note("No line ends near that stroke. Draw it closer to the gap.");
            return;
        };
        let stroke = Stroke {
            id: self.doc.ids.fresh(),
            kind: StrokeKind::Invisible,
            art,
            swatch: self.swatch,
            min_width: 0.0,
            max_width: 0.0,
            points: vec![Point { pressure: 1.0, ..a }, Point { pressure: 1.0, ..b }],
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        self.history.apply(
            &mut self.doc,
            "Close gap",
            vec![Edit::AddStroke { drawing, stroke }],
        );
        self.note("Gap closed");
    }

    pub fn shows_art(&self, art: ArtLayer, drawing_only: bool) -> bool {
        !drawing_only || self.art_preview || art == self.art || art == ArtLayer::Sketch
    }

    /// Hit-test the selected drawing in reverse paint order. A later sketch
    /// line must never steal the colour of a fill drawn on top of it.
    pub fn pick_colour(&mut self, drawing_only: bool, x: f32, y: f32, cell: f32) {
        let Some(d) = self
            .doc
            .exposed(self.selected, self.frame)
            .and_then(|d| self.doc.drawings.get(&d))
        else {
            return;
        };
        let visible = |id| self.doc.palette.get(id).is_some_and(|sw| sw.opacity > 0);
        let picked = ArtLayer::STACK
            .into_iter()
            .rev()
            .filter(|&art| self.shows_art(art, drawing_only))
            .find_map(|art| {
                d.strokes
                    .iter()
                    .rev()
                    .find(|st| {
                        st.art == art
                            && st.kind != StrokeKind::Invisible
                            && visible(st.swatch)
                            && st.texture.as_ref().is_none_or(|t| t.opacity > 0.0)
                            && symphony_vector::hits(st, x, y, cell * 2.0)
                    })
                    .map(|st| st.swatch)
                    .or_else(|| {
                        d.fills
                            .iter()
                            .rev()
                            .find(|f| f.art == art && visible(f.swatch) && f.contains(x, y))
                            .map(|f| f.swatch)
                    })
            });
        if let Some(sw) = picked {
            self.swatch = sw;
            let name = self
                .doc
                .palette
                .get(sw)
                .map(|w| w.name.clone())
                .unwrap_or_default();
            self.note(format!("Picked {name}"));
        }
    }

    // ---- Selection (Select tool) ------------------------------------------

    /// Drop the selection if it no longer points at the current drawing.
    pub fn validate_selection(&mut self) {
        let current = self.doc.exposed(self.selected, self.frame);
        if self.selection.drawing != current || current.is_none() {
            self.selection = Selection {
                drawing: current,
                strokes: Vec::new(),
                ..Selection::default()
            };
            return;
        }
        if let Some(d) = current.and_then(|d| self.doc.drawings.get(&d)) {
            // The selection holds strokes and colour zones (ids are unique
            // across both).
            self.selection.strokes.retain(|id| {
                d.strokes.iter().any(|st| st.id == *id) || d.fills.iter().any(|f| f.id == *id)
            });
        }
    }

    pub fn stylable_strokes(&self) -> impl Iterator<Item = &Stroke> {
        self.selected_strokes().into_iter().filter(|stroke| {
            stroke.shape.is_empty() && matches!(stroke.kind, StrokeKind::Brush | StrokeKind::Pencil)
        })
    }

    pub fn style_selected_strokes(&mut self, style: impl Fn(&mut Stroke)) {
        self.validate_selection();
        if self
            .doc
            .column(self.selected)
            .is_some_and(|column| column.locked)
        {
            return;
        }
        let Some(drawing) = self.selection.drawing else {
            return;
        };
        let (before, after): (Vec<_>, Vec<_>) = self
            .stylable_strokes()
            .filter_map(|stroke| {
                let mut next = stroke.clone();
                style(&mut next);
                (next != *stroke).then(|| (stroke.clone(), next))
            })
            .unzip();
        if before.is_empty() {
            return;
        }
        for texture in after.iter().filter_map(|stroke| stroke.texture) {
            for key in [texture.tip, texture.grain].into_iter().flatten() {
                crate::brush_import::ensure_texture(&mut self.doc, key);
            }
        }
        let ids = before.iter().map(|stroke| stroke.id).collect::<Vec<_>>();
        let mut edits = crate::paint_links::refit(&self.doc.drawings[&drawing], &after, &ids, None);
        edits.insert(
            0,
            Edit::SetStrokes {
                drawing,
                before,
                after,
            },
        );
        self.history
            .apply(&mut self.doc, "Change selected brush", edits);
    }

    pub fn selection_cut_outline(&self) -> Option<&[[f32; 2]]> {
        let (ids, points) = self.selection.cut_outline.as_ref()?;
        (ids == &self.selection.strokes).then_some(points.as_slice())
    }

    /// Selected colour zones (the Select tool picks zones as well as
    /// strokes, as in Harmony).
    pub fn selected_fills(&self) -> Vec<&symphony_core::stroke::Fill> {
        let Some(d) = self
            .selection
            .drawing
            .and_then(|d| self.doc.drawings.get(&d))
        else {
            return Vec::new();
        };
        d.fills
            .iter()
            .filter(|f| self.selection.strokes.contains(&f.id))
            .collect()
    }

    /// The box around everything selected, in drawing space.
    pub fn selection_bounds(&self) -> Option<([f32; 2], [f32; 2])> {
        let strokes = symphony_vector::bounds_of(self.selected_strokes());
        let fills = self
            .selected_fills()
            .into_iter()
            .flat_map(|f| f.contours.iter().flatten())
            .fold(None, |acc: Option<([f32; 2], [f32; 2])>, p| {
                Some(match acc {
                    None => (*p, *p),
                    Some((lo, hi)) => (
                        [lo[0].min(p[0]), lo[1].min(p[1])],
                        [hi[0].max(p[0]), hi[1].max(p[1])],
                    ),
                })
            });
        match (strokes, fills) {
            (Some((a0, a1)), Some((b0, b1))) => Some((
                [a0[0].min(b0[0]), a0[1].min(b0[1])],
                [a1[0].max(b1[0]), a1[1].max(b1[1])],
            )),
            (a, b) => a.or(b),
        }
    }

    pub fn selected_strokes(&self) -> Vec<&Stroke> {
        let Some(d) = self
            .selection
            .drawing
            .and_then(|d| self.doc.drawings.get(&d))
        else {
            return Vec::new();
        };
        d.strokes
            .iter()
            .filter(|st| self.selection.strokes.contains(&st.id))
            .collect()
    }

    pub fn select_all(&mut self) {
        self.validate_selection();
        if let Some(d) = self
            .selection
            .drawing
            .and_then(|d| self.doc.drawings.get(&d))
        {
            let art = self.art;
            self.selection.strokes = d
                .strokes
                .iter()
                .filter(|st| st.art == art)
                .map(|st| st.id)
                .chain(d.fills.iter().filter(|f| f.art == art).map(|f| f.id))
                .collect();
        }
    }

    pub fn deselect(&mut self) {
        self.selection.cut_outline = None;
        self.selection.strokes.clear();
    }

    /// Apply `m` (drawing-local) to the selected strokes as one undo step.
    pub fn transform_selection(&mut self, m: Affine, name: &str) {
        if self.open_column(self.selected).is_none() {
            return;
        }
        let Some(drawing) = self.selection.drawing else {
            return;
        };
        let before: Vec<Stroke> = self.selected_strokes().into_iter().cloned().collect();
        let fills: Vec<(usize, symphony_core::stroke::Fill)> = self
            .doc
            .drawings
            .get(&drawing)
            .map(|d| {
                d.fills
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| self.selection.strokes.contains(&f.id))
                    .map(|(i, f)| (i, f.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if before.is_empty() && fills.is_empty() {
            return;
        }
        let after: Vec<_> = before
            .iter()
            .map(|st| symphony_vector::transformed(st, m))
            .collect();
        let mut edits = self
            .doc
            .drawings
            .get(&drawing)
            .map_or_else(Vec::new, |doc| {
                crate::paint_links::refit(doc, &after, &self.selection.strokes, Some(m))
            });
        edits.insert(
            0,
            Edit::SetStrokes {
                drawing,
                before,
                after,
            },
        );
        // Zones move with the lines (same id, same depth).
        for (index, f) in fills {
            let mut moved = f.clone();
            moved.linked = None;
            for p in moved.contours.iter_mut().flatten() {
                let (x, y) = m.apply(p[0], p[1]);
                *p = [x, y];
            }
            edits.push(Edit::ReplaceFill {
                drawing,
                index,
                before: f,
                after: vec![moved],
            });
        }
        if let Some(d) = self.doc.drawings.get(&drawing) {
            for object in &d.text {
                if object
                    .glyphs
                    .iter()
                    .all(|id| self.selection.strokes.contains(id))
                {
                    let mut after = object.clone();
                    after.transform = m.compose(after.transform);
                    edits.push(Edit::SetText {
                        drawing,
                        before: Some(object.clone()),
                        after: Some(after),
                    });
                }
            }
        }
        if let Some((ids, outline)) = &mut self.selection.cut_outline {
            if ids == &self.selection.strokes {
                for point in outline {
                    *point = m.apply(point[0], point[1]).into();
                }
            }
        }
        self.history.apply(&mut self.doc, name, edits);
    }

    /// Flip the selection around its centre.
    pub fn flip_selection(&mut self, horizontal: bool) {
        let Some((lo, hi)) = self.selection_bounds() else {
            return;
        };
        let (cx, cy) = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
        let (sx, sy) = if horizontal { (-1.0, 1.0) } else { (1.0, -1.0) };
        let m = Affine::translate(cx, cy)
            .compose(Affine::scale(sx, sy))
            .compose(Affine::translate(-cx, -cy));
        self.transform_selection(
            m,
            if horizontal {
                "Flip horizontal"
            } else {
                "Flip vertical"
            },
        );
    }

    /// Apply the active swatch to selected lines and closed regions they enclose.
    pub fn fill_selection(&mut self) {
        if self.open_column(self.selected).is_none() {
            return;
        }
        let Some(drawing) = self.selection.drawing else {
            return;
        };
        let Some(exposure) = self.doc.drawings.get(&drawing) else {
            return;
        };
        let selected = self.selected_strokes();
        let mut edits = Vec::new();
        // Selected zones take the colour directly.
        for f in self.selected_fills() {
            if f.swatch != self.swatch && !self.is_locked(f.swatch) {
                edits.push(Edit::SetFillSwatch {
                    drawing,
                    fill: f.id,
                    before: f.swatch,
                    after: self.swatch,
                });
            }
        }
        for stroke in &selected {
            if stroke.kind != StrokeKind::Invisible
                && stroke.swatch != self.swatch
                && !self.is_locked(stroke.swatch)
            {
                edits.push(Edit::SetStrokeSwatch {
                    drawing,
                    stroke: stroke.id,
                    before: stroke.swatch,
                    after: self.swatch,
                });
            }
        }
        let mut new_fills = Vec::new();
        for art in ArtLayer::STACK {
            let boundary: Vec<_> = selected
                .iter()
                .copied()
                .filter(|stroke| stroke.art == art)
                .collect();
            for zone in symphony_vector::fill::enclosed_zones(&boundary, 1.0) {
                let [x, y] = zone.sample;
                if let Some(fill) = exposure
                    .fills
                    .iter()
                    .rev()
                    .find(|fill| fill.art == art && fill.contains(x, y))
                {
                    if fill.swatch != self.swatch && !self.is_locked(fill.swatch)
                        && !edits.iter().any(|edit| matches!(edit, Edit::SetFillSwatch { fill: id, .. } if *id == fill.id)) {
                        edits.push(Edit::SetFillSwatch { drawing, fill: fill.id, before: fill.swatch, after: self.swatch });
                    }
                } else if !new_fills.iter().any(|fill: &symphony_core::stroke::Fill| {
                    fill.art == art && fill.contains(x, y)
                }) {
                    new_fills.push(symphony_core::stroke::Fill {
                        linked: None,
                        id: Id(0),
                        swatch: self.swatch,
                        art,
                        contours: zone.contours,
                    });
                }
            }
        }
        for mut fill in new_fills {
            fill.id = self.doc.ids.fresh();
            edits.push(Edit::AddFill { drawing, fill });
        }
        self.history.apply(&mut self.doc, "Fill selection", edits);
    }

    pub fn delete_selection(&mut self) {
        if self.open_column(self.selected).is_none() {
            return;
        }
        let Some(drawing) = self.selection.drawing else {
            return;
        };
        let ids = std::mem::take(&mut self.selection.strokes);
        let Some(d) = self.doc.drawings.get(&drawing) else {
            return;
        };
        // Remove from the back so earlier indices stay valid on undo.
        let mut edits: Vec<Edit> = d
            .strokes
            .iter()
            .enumerate()
            .filter(|(_, st)| ids.contains(&st.id))
            .map(|(index, st)| Edit::RemoveStroke {
                drawing,
                index,
                stroke: st.clone(),
            })
            .collect();
        edits.reverse();
        let mut zones: Vec<Edit> = d
            .fills
            .iter()
            .enumerate()
            .filter(|(_, f)| ids.contains(&f.id))
            .map(|(index, f)| Edit::RemoveFill {
                drawing,
                index,
                fill: f.clone(),
            })
            .collect();
        zones.reverse();
        edits.extend(zones);
        self.history.apply(&mut self.doc, "Delete", edits);
    }

    /// The chart being edited on the canvas: selected, with Transform.
    pub fn edited_chart(&self) -> Option<NodeId> {
        let id = self
            .selected_node
            .filter(|_| self.tool == Tool::Transform)?;
        matches!(self.doc.graph.node(id)?.kind, NodeKind::Chart(_)).then_some(id)
    }

    fn edited_chart_data(&self) -> Option<(NodeId, &symphony_core::chart::Chart)> {
        let id = self.edited_chart()?;
        match &self.doc.graph.node(id)?.kind {
            NodeKind::Chart(c) => Some((id, c)),
            _ => None,
        }
    }

    /// Change the edited chart as one undo step, or say why not.
    fn edit_chart_point(
        &mut self,
        name: &str,
        merge: Option<String>,
        f: impl FnOnce(&mut symphony_core::chart::Chart, symphony_core::chart::PointId),
    ) -> bool {
        let Some((id, chart)) = self.edited_chart_data() else {
            return false;
        };
        if chart.locked {
            self.note("This chart is locked.");
            return true;
        }
        let Some(pid) = chart.point_on(self.frame).map(|p| p.id) else {
            self.note(format!("The chart has no point on frame {}.", self.frame));
            return true;
        };
        crate::views::chart_edit::edit(self, id, name, merge, |c| f(c, pid));
        true
    }

    /// Shift+B: the point on this frame becomes a breakdown, or a key again.
    pub fn chart_toggle_role(&mut self) {
        use symphony_core::chart::Role;
        self.edit_chart_point("Key or breakdown", None, |c, pid| {
            if let Some(p) = c.point_mut(pid) {
                p.role = match p.role {
                    Role::Key => Role::Breakdown,
                    Role::Breakdown => Role::Key,
                };
            }
        });
    }

    /// Shift+H: hold the point on this frame until the next one.
    pub fn chart_toggle_hold(&mut self) {
        self.edit_chart_point("Hold", None, |c, pid| {
            let last = c.points.last().map(|p| p.id) == Some(pid);
            if let Some(p) = c.point_mut(pid).filter(|_| !last) {
                p.timing.hold = !p.timing.hold;
            }
        });
    }

    pub fn chart_even_spacing(&mut self) {
        self.edit_chart_point("Even spacing", None, |c, pid| c.even_spacing(pid));
    }

    /// Arrows: move the point on this frame (stage units).
    pub fn chart_nudge(&mut self, d: [f32; 2]) -> bool {
        let Some(id) = self.edited_chart() else {
            return false;
        };
        // Repeated nudges of one point merge into one undo step.
        let key = format!("chart-nudge-{}-{}", id.0, self.frame);
        self.edit_chart_point("Nudge chart point", Some(key), |c, pid| {
            if let Some(p) = c.point_mut(pid) {
                p.pos = [p.pos[0] + d[0], p.pos[1] + d[1]];
            }
        });
        true
    }

    /// [ and ]: the whole edited chart a frame earlier or later.
    pub fn chart_shift(&mut self, delta: i64) {
        let Some((id, chart)) = self.edited_chart_data() else {
            return;
        };
        if chart.locked {
            self.note("This chart is locked.");
            return;
        }
        crate::views::chart_edit::edit(self, id, "Move chart in time", None, |c| {
            c.shift_frames(delta);
        });
    }

    /// Hide every Smart Chart's overlay, or show them all again.
    pub fn toggle_charts_visible(&mut self) {
        let charts: Vec<NodeId> = self
            .doc
            .graph
            .nodes()
            .filter(|(_, n)| matches!(n.kind, NodeKind::Chart(_)))
            .map(|(id, _)| id)
            .collect();
        let any_shown = charts.iter().any(|&id| {
            matches!(&self.doc.graph.node(id).map(|n| &n.kind),
                Some(NodeKind::Chart(c)) if c.visible)
        });
        let edits: Vec<Edit> = charts
            .into_iter()
            .filter_map(|id| {
                let before = self.doc.graph.node(id)?.clone();
                let mut after = before.clone();
                if let NodeKind::Chart(c) = &mut after.kind {
                    c.visible = !any_shown;
                }
                (after != before).then_some(Edit::SetNodeProperties { id, before, after })
            })
            .collect();
        if !edits.is_empty() {
            let name = if any_shown {
                "Hide Smart Charts"
            } else {
                "Show Smart Charts"
            };
            self.history.apply(&mut self.doc, name, edits);
        }
    }

    /// Copy while editing a chart: its point on this frame, or where the
    /// chart is on this frame as a new key. False when no chart is edited.
    pub fn copy_chart_point(&mut self) -> bool {
        use symphony_core::chart::{ChartCurve, Role};
        let Some((_, chart)) = self.edited_chart_data() else {
            return false;
        };
        let point = chart.point_on(self.frame).cloned().or_else(|| {
            let pos = ChartCurve::new(chart).position(self.frame as f32)?;
            let mut scratch = symphony_core::chart::Chart::default();
            let id = scratch.set_point(self.frame, pos, Role::Key);
            scratch.point(id).cloned()
        });
        match point {
            Some(p) => {
                self.note(format!("Copied the chart's point on frame {}", p.frame));
                self.chart_clipboard = Some(p);
            }
            None => self.note("This chart has no points to copy yet."),
        }
        true
    }

    /// Paste while editing a chart: the copied point's position, kind and
    /// handles on this frame (replacing a point already there). False when
    /// no chart is edited.
    pub fn paste_chart_point(&mut self) -> bool {
        let Some((id, chart)) = self.edited_chart_data() else {
            return false;
        };
        if chart.locked {
            self.note("This chart is locked.");
            return true;
        }
        let Some(copied) = self.chart_clipboard.clone() else {
            self.note("Copy a chart point first.");
            return true;
        };
        let frame = self.frame;
        crate::views::chart_edit::edit(self, id, "Paste chart point", None, |c| {
            let pid = c.set_point(frame, copied.pos, copied.role);
            if let Some(p) = c.point_mut(pid) {
                p.tangent = copied.tangent;
            }
        });
        true
    }

    /// Delete while editing a chart: its point on this frame. False when
    /// no chart is edited.
    pub fn delete_chart_point(&mut self) -> bool {
        let Some((id, chart)) = self.edited_chart_data() else {
            return false;
        };
        if let Some(pid) = chart
            .point_on(self.frame)
            .filter(|_| !chart.locked)
            .map(|p| p.id)
        {
            crate::views::chart_edit::edit(self, id, "Delete chart point", None, |c| {
                c.remove_point(pid);
            });
        }
        true
    }

    pub fn copy_selection(&mut self) {
        let strokes = self.selected_strokes();
        let fills = self.selected_fills();
        if strokes.is_empty() && fills.is_empty() {
            return;
        }
        let lines = strokes.into_iter().cloned().collect();
        self.clipboard_fills = fills.into_iter().cloned().collect();
        self.clipboard = lines;
        let (n, z) = (self.clipboard.len(), self.clipboard_fills.len());
        let plural = |k: usize| if k == 1 { "" } else { "s" };
        match (n, z) {
            (0, 0) => {}
            (n, 0) => self.note(format!("Copied {n} stroke{}", plural(n))),
            (0, z) => self.note(format!("Copied {z} colour zone{}", plural(z))),
            (n, z) => self.note(format!(
                "Copied {n} stroke{} and {z} colour zone{}",
                plural(n),
                plural(z)
            )),
        }
    }

    pub fn cut_selection(&mut self) {
        if self.open_column(self.selected).is_none() {
            return;
        }
        self.copy_selection();
        self.delete_selection();
    }

    /// Paste into the current cell (creating a drawing there if it's empty),
    /// with fresh IDs, and select what was pasted.
    pub fn paste(&mut self) {
        if self.clipboard.is_empty() && self.clipboard_fills.is_empty() {
            return;
        }
        let Some(col) = self.open_column(self.selected) else {
            return;
        };
        let mut edits = Vec::new();
        let drawing = match self.doc.exposed(self.selected, self.frame) {
            Some(d) => d,
            None => {
                let d = self.doc.make_drawing(col);
                let id = d.id;
                edits.push(Edit::AddDrawing { drawing: d });
                edits.push(Edit::SetCells {
                    column: col,
                    from: self.frame,
                    before: vec![None],
                    after: vec![Some(id)],
                });
                id
            }
        };
        let mut ids = Vec::new();
        for st in self.clipboard.clone() {
            let mut st = st;
            if self.doc.palette.get(st.swatch).is_none() {
                st.swatch = self.swatch;
            }
            st.id = self.doc.ids.fresh();
            ids.push(st.id);
            edits.push(Edit::AddStroke {
                drawing,
                stroke: st,
            });
        }
        for f in self.clipboard_fills.clone() {
            let mut f = f;
            if self.doc.palette.get(f.swatch).is_none() {
                f.swatch = self.swatch;
            }
            f.id = self.doc.ids.fresh();
            f.linked = None;
            ids.push(f.id);
            edits.push(Edit::AddFill { drawing, fill: f });
        }
        self.history.apply(&mut self.doc, "Paste", edits);
        self.selection = Selection {
            drawing: Some(drawing),
            strokes: ids,
            ..Selection::default()
        };
    }

    /// What the tools act on now: a selected peg node, or drawings.
    pub fn tool_context(&self) -> ToolContext {
        let peg = self
            .selected_node
            .and_then(|id| self.doc.graph.node(id))
            .is_some_and(|n| match &n.kind {
                symphony_core::graph::NodeKind::Peg(_)
                | symphony_core::graph::NodeKind::MeshWarp(_)
                | symphony_core::graph::NodeKind::Skeleton(_)
                | symphony_core::graph::NodeKind::Bone(_)
                // A Smart Chart is edited with Transform too.
                | symphony_core::graph::NodeKind::Chart(_) => true,
                // So is a code node with points to drag on the picture.
                symphony_core::graph::NodeKind::Code(code) => {
                    symphony_render::code::compiled(&code.source).is_ok_and(|p| {
                        p.settings()
                            .any(|u| u.control == symphony_code::Control::Point)
                    })
                }
                _ => false,
            });
        if peg {
            ToolContext::Peg
        } else {
            ToolContext::Drawing
        }
    }

    /// Keep the current tool one the context offers: picking a peg moves
    /// to Transform, going back to drawings returns to the last drawing
    /// tool.
    pub fn fit_tool_to_context(&mut self) {
        let context = self.tool_context();
        if self.tool.fits(context) {
            if context == ToolContext::Drawing {
                self.last_drawing_tool = self.tool;
            }
            return;
        }
        self.tool = match context {
            ToolContext::Peg => Tool::Transform,
            ToolContext::Drawing => self.last_drawing_tool,
        };
    }

    pub fn select_graph_node(&mut self, id: NodeId, reveal: bool) {
        self.selected_node = Some(id);
        if reveal {
            self.reveal_node_track = Some(id);
        }
        if let Some(layer) = self.doc.layers.iter().position(|layer| layer.node == id) {
            self.selected = layer;
            return;
        }
        if !matches!(
            self.doc.graph.node(id).map(|node| &node.kind),
            Some(
                NodeKind::Peg(_)
                    | NodeKind::MeshWarp(_)
                    | NodeKind::Skeleton(_)
                    | NodeKind::Bone(_)
            )
        ) {
            return;
        }
        let drives = |index| self.peg_drives_layer(id, index);
        if !drives(self.selected) {
            if let Some(layer) = (0..self.doc.layers.len())
                .find(|&i| drives(i))
                .or_else(|| self.doc.layers.iter().position(|layer| layer.peg == id))
            {
                self.selected = layer;
            }
        }
    }

    fn peg_drives_layer(&self, peg: NodeId, layer: usize) -> bool {
        let Some(layer) = self.doc.layers.get(layer) else {
            return false;
        };
        let mut upstream = self.doc.graph.input(layer.node, 0);
        let mut visited = std::collections::BTreeSet::new();
        while let Some(id) = upstream.filter(|id| visited.insert(*id)) {
            if id == peg {
                return true;
            }
            upstream = self.doc.graph.input(id, 0);
        }
        false
    }

    pub fn transform_peg_id(&self, layer: usize) -> Option<NodeId> {
        let node = self.doc.layers.get(layer)?.node;
        let id = self
            .selected_node
            .filter(|&id| self.peg_drives_layer(id, layer))
            .or_else(|| self.doc.graph.input(node, 0))?;
        matches!(self.doc.graph.node(id)?.kind, NodeKind::Peg(_)).then_some(id)
    }

    pub fn transform_peg(&self, layer: usize) -> Option<&PegParams> {
        let id = self.transform_peg_id(layer)?;
        match &self.doc.graph.node(id)?.kind {
            NodeKind::Peg(peg) => Some(peg),
            _ => None,
        }
    }

    pub fn set_selected_peg_tilt(&mut self, enabled: bool, angles: [f32; 2]) {
        if self
            .doc
            .column(self.selected)
            .is_some_and(|column| column.locked)
        {
            return;
        }
        let Some(id) = self.transform_peg_id(self.selected) else {
            return;
        };
        let Some(mut peg) = self.transform_peg(self.selected).cloned() else {
            return;
        };
        peg.tilt_enabled = enabled;
        if enabled {
            let tilt = peg
                .tilt
                .get_or_insert_with(|| Box::new([Value::default(), Value::default()]));
            for (value, angle) in tilt.iter_mut().zip(angles) {
                if value.at(self.frame) != angle {
                    match value {
                        Value::Constant(current) if !self.animate => *current = angle,
                        _ => value.set_key(self.frame, angle),
                    }
                }
            }
        }
        self.set_peg_by_id(id, peg);
    }

    pub fn set_selected_peg_face_camera(&mut self, enabled: bool) {
        if self
            .doc
            .column(self.selected)
            .is_some_and(|column| column.locked)
        {
            return;
        }
        let Some(id) = self.transform_peg_id(self.selected) else {
            return;
        };
        let Some(mut peg) = self.transform_peg(self.selected).cloned() else {
            return;
        };
        peg.face_camera = enabled;
        self.end_gesture();
        self.set_peg_by_id(id, peg);
        self.end_gesture();
    }

    // ---- Transform tool (layers, through their pegs) ----------------------

    /// Change the selected layer's peg in one gesture step. In Animate mode
    /// values are keyed on the current frame; otherwise constants change.
    pub fn adjust_peg(&mut self, layer: usize, f: impl FnOnce(&mut PegValues)) {
        let Some(mut p) = self.transform_peg(layer).cloned() else {
            return;
        };
        let frame = self.frame;
        let mut v = PegValues {
            x: p.x.at(frame),
            y: p.y.at(frame),
            rotation: p.rotation.at(frame),
            scale_x: p.scale_x.as_ref().map_or(1.0, |s| s.at(frame)),
            scale_y: p.scale_y.as_ref().map_or(1.0, |s| s.at(frame)),
        };
        let old = v;
        f(&mut v);
        let animate = self.animate;
        let set = |value: &mut Value, n: f32| match value {
            Value::Constant(c) if !animate => *c = n,
            _ => value.set_key(frame, n),
        };
        if v.x != old.x {
            set(&mut p.x, v.x);
        }
        if v.y != old.y {
            set(&mut p.y, v.y);
        }
        if v.rotation != old.rotation {
            set(&mut p.rotation, v.rotation);
        }
        if v.scale_x != old.scale_x {
            set(p.scale_x.get_or_insert(Value::Constant(1.0)), v.scale_x);
        }
        if v.scale_y != old.scale_y {
            set(p.scale_y.get_or_insert(Value::Constant(1.0)), v.scale_y);
        }
        if let Some(id) = self.transform_peg_id(layer) {
            self.set_peg_by_id(id, p);
        }
    }

    /// Put the peg's pivot at `pivot` (drawing space) if the peg has never
    /// been rotated or scaled, so turning a drawing happens around its middle.
    pub fn ensure_pivot(&mut self, layer: usize, pivot: (f32, f32)) {
        let Some(p) = self.transform_peg(layer).cloned() else {
            return;
        };
        let untouched = p.pivot == (0.0, 0.0)
            && matches!(p.rotation, Value::Constant(r) if r == 0.0)
            && p.scale_x.is_none()
            && p.scale_y.is_none();
        if untouched {
            let mut p = p;
            p.pivot = pivot;
            if let Some(id) = self.transform_peg_id(layer) {
                self.set_peg_by_id(id, p);
            }
        }
    }

    /// Move the pivot while compensating the peg's translation at this frame.
    pub fn relocate_peg_pivot(&mut self, layer: usize, pivot: (f32, f32)) {
        let Some(id) = self.transform_peg_id(layer) else {
            return;
        };
        let Some(mut peg) = self.transform_peg(layer).cloned() else {
            return;
        };
        if peg.pivot == pivot {
            return;
        }
        let before = peg.transform_at(self.frame);
        peg.pivot = pivot;
        let after = peg.transform_at(self.frame);
        for (value, correction) in [
            (&mut peg.x, before.tx - after.tx),
            (&mut peg.y, before.ty - after.ty),
        ] {
            if correction.abs() > 1e-5 {
                let corrected = value.at(self.frame) + correction;
                match value {
                    Value::Constant(current) if !self.animate => *current = corrected,
                    _ => value.set_key(self.frame, corrected),
                }
            }
        }
        self.set_peg_by_id(id, peg);
    }

    // ---- Timing ----------------------------------------------------------

    /// Hold the current drawing one frame longer (+1) or shorter (-1),
    /// shifting everything after it.
    pub fn change_exposure(&mut self, delta: i32) {
        let Some(column) = self.doc.column(self.selected) else {
            return;
        };
        if column.locked || (delta > 0 && !self.can_insert_exposure()) {
            self.note("The drawing layer is locked or has reached the scene frame limit");
            return;
        }
        let (col, last) = (column.id, column.len());
        let Some(d) = self.doc.exposed(self.selected, self.frame) else {
            self.note("There's no drawing in this cell to extend");
            return;
        };
        if delta > 0 {
            if let Some(e) = Edit::splice(&self.doc, col, self.frame, 0, vec![Some(d)]) {
                let mut edits = vec![e];
                let length = self.length();
                if last + 1 > length {
                    edits.push(Edit::SetLength {
                        before: length,
                        after: last + 1,
                    });
                }
                self.history.apply(&mut self.doc, "Extend exposure", edits);
            }
        } else {
            let column = self.doc.xsheet.column(col);
            let run = column
                .map(|c| c.run_end(self.frame) - c.run_start(self.frame) + 1)
                .unwrap_or(1);
            if run <= 1 {
                self.note("This drawing is only exposed for one frame");
                return;
            }
            if let Some(e) = Edit::splice(&self.doc, col, self.frame, 1, vec![]) {
                self.history
                    .apply(&mut self.doc, "Decrease exposure", vec![e]);
            }
        }
    }

    /// Empty the current cell of the selected layer (the drawing stays in
    /// the layer's drawings, ready to reuse).
    pub fn clear_cell(&mut self) {
        let Some(column) = self.doc.column(self.selected) else {
            return;
        };
        if column.locked {
            self.note("The drawing layer is locked");
            return;
        }
        let col = column.id;
        if self.doc.exposed(self.selected, self.frame).is_none() {
            self.note("This cell is already empty");
            return;
        }
        if let Some(e) = Edit::splice(&self.doc, col, self.frame, 1, vec![None]) {
            self.history.apply(&mut self.doc, "Clear exposure", vec![e]);
        }
    }

    /// A layer's column, if it's there and not locked (with a note if not).
    fn open_column(&mut self, layer: usize) -> Option<Id> {
        let column = self.doc.column(layer)?;
        if column.locked {
            self.note("The drawing layer is locked");
            return None;
        }
        Some(column.id)
    }

    /// Cells `from..` of `column` replaced by `cells`, and the scene made
    /// long enough for them.
    fn put_cells(&self, column: Id, from: u32, cells: Vec<Option<Id>>, edits: &mut Vec<Edit>) {
        let end = from + cells.len() as u32 - 1;
        let count = cells.len() as u32;
        if let Some(e) = Edit::splice(&self.doc, column, from, count, cells) {
            edits.push(e);
        }
        self.grow_to(end, edits);
    }

    /// Make the scene at least `frames` long.
    fn grow_to(&self, frames: u32, edits: &mut Vec<Edit>) {
        let length = self.length();
        let already = edits
            .iter()
            .any(|e| matches!(e, Edit::SetLength { after, .. } if *after >= frames));
        if frames > length && !already {
            edits.push(Edit::SetLength {
                before: length,
                after: frames,
            });
        }
    }

    /// Move (or copy) the cells `start..=end` of a layer so they begin at
    /// `to`, over whatever is there. Moving leaves the old cells empty.
    pub fn move_cells(&mut self, layer: usize, start: u32, end: u32, to: u32, copy: bool) {
        let Some(column) = self.open_column(layer) else {
            return;
        };
        let to = to.max(1);
        if to == start || end < start {
            return;
        }
        let Some(col) = self.doc.xsheet.column(column) else {
            return;
        };
        let n = end - start + 1;
        let (lo, hi) = (start.min(to), end.max(to + n - 1));
        let mut cells: Vec<Option<Id>> = (lo..=hi).map(|f| col.get(f)).collect();
        let block: Vec<Option<Id>> = (start..=end).map(|f| col.get(f)).collect();
        if !copy {
            for f in start..=end {
                cells[(f - lo) as usize] = None;
            }
        }
        for (k, cell) in block.into_iter().enumerate() {
            cells[(to - lo) as usize + k] = cell;
        }
        let mut edits = Vec::new();
        self.put_cells(column, lo, cells, &mut edits);
        let name = if copy { "Copy cells" } else { "Move cells" };
        self.history.apply(&mut self.doc, name, edits);
        self.frame = to;
    }

    /// Make the exposure that runs `start..=end` end at `new_end` instead,
    /// moving everything after it along (later, or earlier).
    pub fn set_exposure_end(&mut self, layer: usize, start: u32, end: u32, new_end: u32) {
        let Some(column) = self.open_column(layer) else {
            return;
        };
        let new_end = new_end.max(start);
        let Some(drawing) = self.doc.exposed(layer, start) else {
            return;
        };
        let mut edits = Vec::new();
        if new_end > end {
            let more = (new_end - end) as usize;
            if let Some(e) = Edit::splice(&self.doc, column, end + 1, 0, vec![Some(drawing); more])
            {
                edits.push(e);
            }
            let last = self.doc.xsheet.column(column).map_or(0, |c| c.len());
            self.grow_to(last + more as u32, &mut edits);
        } else if new_end < end {
            if let Some(e) = Edit::splice(&self.doc, column, new_end + 1, end - new_end, vec![]) {
                edits.push(e);
            }
        }
        self.history.apply(&mut self.doc, "Change exposure", edits);
    }

    /// Cells of each layer in `layers`, frames `a..=b`, after `change`
    /// (given them in order): one undo step called `name`.
    fn change_cells(
        &mut self,
        layers: &[usize],
        (a, b): (u32, u32),
        name: &str,
        change: impl Fn(Vec<Option<Id>>) -> Vec<Option<Id>>,
    ) {
        let (a, b) = (a.min(b).max(1), a.max(b).max(1));
        let mut edits = Vec::new();
        let mut locked = false;
        for &layer in layers {
            let Some(column) = self.doc.column(layer) else {
                continue;
            };
            if column.locked {
                locked = true;
                continue;
            }
            let id = column.id;
            let before: Vec<Option<Id>> = (a..=b).map(|f| column.get(f)).collect();
            let after = change(before.clone());
            if after == before {
                continue;
            }
            let count = before.len() as u32;
            if let Some(e) = Edit::splice(&self.doc, id, a, count, after) {
                edits.push(e);
            }
        }
        if locked {
            self.note("Locked layers were left as they are");
        }
        self.history.apply(&mut self.doc, name, edits);
    }

    /// Empty the cells (the drawings stay in the layer's drawings).
    pub fn clear_cells(&mut self, layers: &[usize], frames: (u32, u32)) {
        self.change_cells(layers, frames, "Clear cells", |cells| {
            vec![None; cells.len()]
        });
    }

    /// Hold the first drawing over all the cells.
    pub fn hold_cells(&mut self, layers: &[usize], frames: (u32, u32)) {
        self.change_cells(layers, frames, "Hold drawing", |cells| {
            vec![cells[0]; cells.len()]
        });
    }

    /// Play the cells backwards.
    pub fn reverse_cells(&mut self, layers: &[usize], frames: (u32, u32)) {
        self.change_cells(layers, frames, "Reverse cells", |mut cells| {
            cells.reverse();
            cells
        });
    }

    /// Take the frames out of each layer, pulling what's after them in.
    pub fn remove_cells(&mut self, layers: &[usize], (a, b): (u32, u32)) {
        let (a, b) = (a.min(b).max(1), a.max(b).max(1));
        let mut edits = Vec::new();
        for &layer in layers {
            let Some(column) = self.doc.column(layer).filter(|c| !c.locked) else {
                continue;
            };
            if let Some(e) = Edit::splice(&self.doc, column.id, a, b - a + 1, vec![]) {
                edits.push(e);
            }
        }
        self.history.apply(&mut self.doc, "Remove frames", edits);
    }

    /// Move (or copy) a node's key from one frame to another.
    pub fn move_node_key(&mut self, node: NodeId, from: u32, to: u32, copy: bool) {
        let to = to.max(1);
        if from == to {
            return;
        }
        let Some(before) = self.doc.graph.keys(node).cloned() else {
            return;
        };
        let mut after = before.clone();
        let Some(key) = (if copy {
            after.get(&from).cloned()
        } else {
            after.remove(&from)
        }) else {
            return;
        };
        after.insert(to, key);
        let mut edits = vec![Edit::SetNodeKeys {
            id: node,
            before,
            after,
        }];
        self.grow_to(to, &mut edits);
        let name = if copy { "Copy key" } else { "Move key" };
        self.history.apply(&mut self.doc, name, edits);
        self.frame = to;
    }

    /// Remove the current cell of the selected layer, pulling everything
    /// after it one frame earlier.
    pub fn remove_frame(&mut self) {
        let Some(column) = self.doc.column(self.selected) else {
            return;
        };
        if column.locked {
            self.note("The drawing layer is locked");
            return;
        }
        let (col, last) = (column.id, column.len());
        if self.frame > last {
            self.note("There's nothing on this frame to remove");
            return;
        }
        if let Some(e) = Edit::splice(&self.doc, col, self.frame, 1, vec![]) {
            self.history.apply(&mut self.doc, "Remove frame", vec![e]);
        }
    }

    /// Mute or unmute sound clip `k`.
    pub fn toggle_sound_mute(&mut self, k: usize) {
        let before = self.doc.sounds.clone();
        let mut after = before.clone();
        let Some(clip) = after.get_mut(k) else {
            return;
        };
        clip.muted = !clip.muted;
        let name = if clip.muted {
            "Mute sound"
        } else {
            "Unmute sound"
        };
        self.history
            .apply(&mut self.doc, name, vec![Edit::SetSounds { before, after }]);
    }

    /// Take sound clip `k` off the timeline.
    pub fn delete_sound(&mut self, k: usize) {
        let before = self.doc.sounds.clone();
        if k >= before.len() {
            return;
        }
        let mut after = before.clone();
        let gone = after.remove(k);
        self.history.apply(
            &mut self.doc,
            "Delete sound",
            vec![Edit::SetSounds { before, after }],
        );
        self.note(format!("Deleted {}. Undo brings it back.", gone.name));
    }

    /// The selected layer's drawings (its element), in Harmony's order:
    /// by name, with numbers compared as numbers ("2" before "10").
    pub fn element_drawings(&self, layer: usize) -> Vec<(Id, String)> {
        let Some(col) = self.doc.layers.get(layer).map(|l| l.column) else {
            return Vec::new();
        };
        let mut list: Vec<(Id, String)> = self
            .doc
            .drawings
            .values()
            .filter(|d| d.column == col)
            .map(|d| (d.id, d.name.clone()))
            .collect();
        list.sort_by(|a, b| natural(&a.1, &b.1));
        list
    }

    /// Harmony's drawing substitution: expose `drawing` from the current
    /// frame to the end of the current exposure (splitting it if the frame
    /// is mid-way through).
    pub fn swap_drawing(&mut self, layer: usize, frame: u32, drawing: Id) {
        let Some(col_id) = self.doc.layers.get(layer).map(|l| l.column) else {
            return;
        };
        let Some(col) = self.doc.xsheet.column(col_id) else {
            return;
        };
        let Some(current) = col.get(frame) else {
            self.note("There's no drawing in this cell to swap");
            return;
        };
        if current == drawing {
            return;
        }
        let end = col.run_end(frame);
        let before: Vec<Option<Id>> = (frame..=end).map(|f| col.get(f)).collect();
        let after = vec![Some(drawing); before.len()];
        self.history.apply_merged(
            &mut self.doc,
            "Swap drawing",
            &format!("swap-{}-{frame}", col_id.0),
            Edit::SetCells {
                column: col_id,
                from: frame,
                before,
                after,
            },
        );
    }

    /// Substitute Drawing Next (]) or Previous ([).
    pub fn substitute(&mut self, delta: i32) {
        let (layer, frame) = (self.selected, self.frame);
        let Some(current) = self.doc.exposed(layer, frame) else {
            self.note("There's no drawing in this cell to swap");
            return;
        };
        let list = self.element_drawings(layer);
        let Some(i) = list.iter().position(|(id, _)| *id == current) else {
            return;
        };
        let Some((next, name)) = i
            .checked_add_signed(delta as isize)
            .and_then(|j| list.get(j))
            .cloned()
        else {
            self.note(if delta > 0 {
                "This is the layer's last drawing"
            } else {
                "This is the layer's first drawing"
            });
            return;
        };
        self.swap_drawing(layer, frame, next);
        self.end_gesture();
        self.note(format!("Drawing {name}"));
    }

    /// Go to Next Drawing (G) or Previous Drawing (F): jump to the start of
    /// the next or previous exposure on the selected layer.
    pub fn go_to_drawing(&mut self, forward: bool) {
        let Some(col) = self.doc.column(self.selected) else {
            return;
        };
        let start = col.run_start(self.frame);
        let target = if forward {
            let mut f = col.run_end(self.frame) + 1;
            while f <= col.len() && col.get(f).is_none() {
                f += 1;
            }
            (f <= col.len()).then_some(f)
        } else {
            let mut f = start.saturating_sub(1);
            while f >= 1 && col.get(f).is_none() {
                f -= 1;
            }
            (f >= 1).then(|| col.run_start(f))
        };
        match target {
            Some(f) => self.frame = f,
            None => self.note(if forward {
                "No more drawings after this one"
            } else {
                "No drawings before this one"
            }),
        }
    }

    pub fn set_frame_rate(&mut self, fps: f32) {
        let before = self.doc.settings.fps;
        if before != fps {
            self.history.apply(
                &mut self.doc,
                "Change frame rate",
                vec![Edit::SetFrameRate { before, after: fps }],
            );
        }
    }

    /// Make room for new poses after the playhead, holding each visible
    /// exposure until the animator creates a new drawing in an inserted cell.
    pub fn save_bookmark(&mut self, mut bookmark: symphony_core::doc::Bookmark) {
        let before = self.doc.bookmarks.clone();
        let mut after = before.clone();
        if let Some(existing) = after.iter_mut().find(|entry| entry.id == bookmark.id) {
            *existing = bookmark;
        } else {
            bookmark.id = self.doc.ids.fresh();
            after.push(bookmark);
        }
        self.change_bookmarks(before, after);
    }

    pub fn remove_bookmark(&mut self, id: Id) {
        let before = self.doc.bookmarks.clone();
        let after = before
            .iter()
            .filter(|entry| entry.id != id)
            .cloned()
            .collect();
        self.change_bookmarks(before, after);
    }

    fn change_bookmarks(
        &mut self,
        before: Vec<symphony_core::doc::Bookmark>,
        mut after: Vec<symphony_core::doc::Bookmark>,
    ) {
        after.sort_by_key(|entry| (entry.start, entry.end, entry.id));
        if before != after {
            self.history.apply(
                &mut self.doc,
                "Edit bookmarks",
                vec![Edit::SetBookmarks { before, after }],
            );
        }
    }

    /// The peg right above a layer's drawing: the one that follows a
    /// Smart Chart for it.
    pub fn layer_peg(&self, layer: usize) -> Option<NodeId> {
        let node = self.doc.layers.get(layer)?.node;
        let peg = self.doc.graph.input(node, 0)?;
        matches!(self.doc.graph.node(peg)?.kind, NodeKind::Peg(_)).then_some(peg)
    }

    /// The peg whose space chart `chart` is drawn and edited in: the one
    /// following it for the selected layer, else its first follower. None
    /// when it drives nothing (it's then on the stage).
    pub fn chart_follower(&self, chart: NodeId) -> Option<NodeId> {
        let followers = self.doc.graph.chart_followers(chart);
        self.layer_peg(self.selected)
            .filter(|peg| followers.contains(peg))
            .or_else(|| followers.first().copied())
    }

    /// The chart layer `layer` follows, if any.
    pub fn layer_chart(&self, layer: usize) -> Option<NodeId> {
        let peg = self.layer_peg(layer)?;
        self.doc.graph.followed_chart(peg).map(|(id, _)| id)
    }

    /// Make `layer` follow `chart`, or nothing (None), as one undo step.
    /// False when the layer has no peg of its own to carry the motion.
    pub fn set_layer_chart(&mut self, layer: usize, chart: Option<NodeId>) -> bool {
        use symphony_core::graph::{Link, MOTION_PORT};
        let Some(peg) = self.layer_peg(layer) else {
            return false;
        };
        if chart.is_some_and(|c| !self.doc.graph.can_connect_to(c, peg, MOTION_PORT)) {
            return false;
        }
        let before = self.doc.graph.links().to_vec();
        let mut after: Vec<Link> = before
            .iter()
            .copied()
            .filter(|l| !(l.to == peg && l.port == MOTION_PORT))
            .collect();
        if let Some(from) = chart {
            after.push(Link {
                from,
                to: peg,
                port: MOTION_PORT,
            });
        }
        if before != after {
            let was_custom = self.doc.custom_wiring;
            let name = if chart.is_some() {
                "Follow chart"
            } else {
                "Stop following chart"
            };
            self.history.apply(
                &mut self.doc,
                name,
                vec![Edit::RewireNodes {
                    before,
                    after,
                    was_custom,
                }],
            );
        }
        true
    }

    /// From search: the selected layer follows the selected chart, or the
    /// newest one.
    pub fn follow_chart(&mut self) {
        let is_chart = |s: &Self, id: NodeId| {
            matches!(
                s.doc.graph.node(id).map(|n| &n.kind),
                Some(NodeKind::Chart(_))
            )
        };
        let chart = self
            .selected_node
            .filter(|&id| is_chart(self, id))
            .or_else(|| {
                let ids: Vec<NodeId> = self.doc.graph.nodes().map(|(id, _)| id).collect();
                ids.into_iter().rev().find(|&id| is_chart(self, id))
            });
        let Some(chart) = chart else {
            self.notice = Some("There's no Smart Chart to follow yet.".into());
            return;
        };
        let name = self
            .doc
            .column(self.selected)
            .map_or_else(String::new, |c| c.name.clone());
        self.notice = Some(if self.set_layer_chart(self.selected, Some(chart)) {
            format!("{name} follows the chart.")
        } else {
            format!("{name} has no peg to follow the chart with.")
        });
    }

    /// Where each drawing starts in `layer`: a cell whose drawing differs
    /// from the cell before it. Empty cells between keys don't matter.
    fn key_starts(&self, layer: usize) -> Vec<(u32, Id)> {
        let Some(column) = self.doc.column(layer) else {
            return Vec::new();
        };
        let mut keys = Vec::new();
        let mut previous = None;
        for frame in 1..=column.len() {
            let cell = column.get(frame);
            if let Some(d) = cell.filter(|_| cell != previous) {
                keys.push((frame, d));
            }
            previous = cell;
        }
        keys
    }

    /// The key on or before the playhead on the selected layer and the
    /// next key, however many empty frames lie between:
    /// (layer, key A, its first frame, key B, its first frame).
    fn keys_around(&self) -> Result<(usize, Id, u32, Id, u32), String> {
        let layer = self.selected;
        if self.doc.layers.get(layer).is_none() {
            return Err("Select a drawing layer first.".into());
        }
        let keys = self.key_starts(layer);
        let i = keys
            .iter()
            .rposition(|&(f, _)| f <= self.frame)
            .ok_or("Go to a key drawing first: nothing is drawn on or before this frame.")?;
        let (from, a) = keys[i];
        let (to, b) = keys
            .get(i + 1)
            .copied()
            .ok_or("Draw the next key later in this layer first: nothing follows this drawing.")?;
        Ok((layer, a, from, b, to))
    }

    /// The gaps between keys inside the chosen cells: each pair of keys
    /// with a chosen frame between them, on each chosen layer. One chosen
    /// frame on a key counts as the gap after it.
    fn keys_in(&self, layers: &[usize], (a, b): (u32, u32)) -> Vec<(usize, Id, u32, Id, u32)> {
        let (a, b) = (a.min(b), a.max(b));
        let mut gaps = Vec::new();
        for &layer in layers {
            let keys = self.key_starts(layer);
            for w in keys.windows(2) {
                let ((from, ka), (to, kb)) = (w[0], w[1]);
                // A frame strictly between the keys is chosen, or (one
                // frame chosen) the key itself.
                let between = from < b && to > a;
                if from + 1 < to && (between || (a == b && from == a)) {
                    gaps.push((layer, ka, from, kb, to));
                }
            }
        }
        gaps
    }

    /// The in-betweens around frame `frame` of `column`, if any.
    fn tween_at(&self, column: Id, frame: u32) -> Option<usize> {
        self.doc
            .tweens
            .iter()
            .position(|t| t.column == column && (t.from_frame..t.to_frame).contains(&frame))
    }

    /// The in-betweens around the playhead on the selected layer.
    fn tween_here(&self) -> Option<usize> {
        let column = self.doc.layers.get(self.selected)?.column;
        self.tween_at(column, self.frame)
    }

    /// Draw in-betweens between the key on or before the playhead and the
    /// next, on ones, twos or threes (docs/plans/inbetweening.md). The
    /// frames between may be empty or hold the first key. One undo step.
    pub fn make_inbetweens(&mut self, step: u32) -> Result<(), String> {
        let gap = self.keys_around()?;
        self.make_tweens(&[gap], step).map(|_| ())
    }

    /// Draw in-betweens in every gap between keys inside the chosen cells
    /// (Timeline): all of them in one undo step. How many sets were made.
    pub fn make_inbetweens_in(
        &mut self,
        layers: &[usize],
        frames: (u32, u32),
        step: u32,
    ) -> Result<usize, String> {
        let gaps = self.keys_in(layers, frames);
        if gaps.is_empty() {
            return Err(
                "Choose cells from one key to the next: there are no two keys in them.".into(),
            );
        }
        self.make_tweens(&gaps, step)
    }

    /// Draw in-betweens in each gap (layer, key A, from, key B, to); gaps
    /// that already have them or have no room are passed over. One undo
    /// step. How many were made, or why none could be.
    fn make_tweens(
        &mut self,
        gaps: &[(usize, Id, u32, Id, u32)],
        step: u32,
    ) -> Result<usize, String> {
        use symphony_core::tween::{self, Made, Tween};
        let step = step.max(1);
        let mut edits = Vec::new();
        let mut tweens = Vec::new();
        let mut added: Vec<Id> = Vec::new();
        let mut why = None;
        for &(layer, a, from, b, to) in gaps {
            let Some(column) = self.doc.layers.get(layer).map(|l| l.column) else {
                continue;
            };
            if self.doc.column(layer).is_some_and(|c| c.locked) {
                why.get_or_insert_with(|| "The drawing layer is locked.".to_owned());
                continue;
            }
            if a == b {
                why.get_or_insert_with(|| {
                    "The next key is the same drawing: nothing to draw between.".to_owned()
                });
                continue;
            }
            if (from..to).any(|f| self.tween_at(column, f).is_some()) {
                why.get_or_insert_with(|| {
                    "These keys already have in-betweens: update or remove them.".to_owned()
                });
                continue;
            }
            if to - from <= step {
                why.get_or_insert_with(|| {
                    format!(
                        "No room: the keys are {} frame{} apart.",
                        to - from,
                        if to - from == 1 { "" } else { "s" }
                    )
                });
                continue;
            }
            let (Some(key_a), Some(key_b)) = (
                self.doc.drawings.get(&a).cloned(),
                self.doc.drawings.get(&b).cloned(),
            ) else {
                why.get_or_insert_with(|| "A key drawing is missing.".to_owned());
                continue;
            };
            let mut tween = Tween {
                id: self.doc.ids.fresh(),
                column,
                from: a,
                to: b,
                from_frame: from,
                to_frame: to,
                step,
                ease: [0.0, 0.0],
                pairs: tween::match_keys(&key_a, &key_b, &[]),
                made: Vec::new(),
            };
            // Every frame after the key up to the next: the key itself
            // until the first in-between (so an empty frame there shows
            // it), then each in-between for `step` frames.
            let mut cells: Vec<Option<Id>> = vec![Some(a); (to - from - 1) as usize];
            let frames: Vec<u32> = tween.frames().collect();
            for frame in frames {
                let mut drawing = self.doc.make_drawing(column);
                let (strokes, fills) = tween::blend(
                    &key_a,
                    &key_b,
                    &tween.pairs,
                    tween.progress(frame),
                    &mut self.doc.ids,
                );
                drawing.strokes = strokes;
                drawing.fills = fills;
                for f in frame..(frame + step).min(to) {
                    cells[(f - from - 1) as usize] = Some(drawing.id);
                }
                tween.made.push(Made {
                    frame,
                    drawing: drawing.id,
                    print: tween::print(&drawing),
                    style_print: Some(assist_style(&drawing)),
                });
                // Names follow the drawings already made, one at a time.
                edits.push(Edit::AddDrawing {
                    drawing: drawing.clone(),
                });
                added.push(drawing.id);
                self.doc.drawings.insert(drawing.id, drawing);
            }
            let Some(col) = self.doc.xsheet.column(column) else {
                continue;
            };
            let before: Vec<Option<Id>> = (from + 1..to).map(|f| col.get(f)).collect();
            edits.push(Edit::SetCells {
                column,
                from: from + 1,
                before,
                after: cells,
            });
            tweens.push(tween);
        }
        // The drawings went in to name the next one; the edits add them.
        for id in &added {
            self.doc.drawings.remove(id);
        }
        if tweens.is_empty() {
            return Err(why.unwrap_or_else(|| "No keys to draw between.".to_owned()));
        }
        let count = tweens.len();
        let before = self.doc.tweens.clone();
        let mut after = before.clone();
        after.extend(tweens);
        edits.push(Edit::SetTweens { before, after });
        self.history.apply(&mut self.doc, "Motion Assist", edits);
        Ok(count)
    }

    /// Match the keys again (keeping the pairs set by hand) and redraw the
    /// in-betweens around the playhead, except any changed by hand.
    pub fn update_inbetweens(&mut self) -> Result<usize, String> {
        let index = self
            .tween_here()
            .ok_or("No in-betweens here: go to a frame between two keys that have them.")?;
        self.retween(index, "Update Motion Assist", true, |a, b, pairs| {
            symphony_core::tween::match_keys(a, b, pairs)
        })
    }

    /// Change in-betweens `index`'s pairs with `change` (given both keys
    /// and the pairs as matched now), then, with `redraw`, draw them again
    /// except any changed by hand (how many were kept is returned). One
    /// undo step.
    pub fn retween(
        &mut self,
        index: usize,
        name: &str,
        redraw: bool,
        change: impl FnOnce(
            &symphony_core::stroke::Drawing,
            &symphony_core::stroke::Drawing,
            &[symphony_core::tween::Pair],
        ) -> Vec<symphony_core::tween::Pair>,
    ) -> Result<usize, String> {
        use symphony_core::tween;
        let mut tween = self
            .doc
            .tweens
            .get(index)
            .cloned()
            .ok_or("Those in-betweens are gone.")?;
        if self
            .doc
            .xsheet
            .column(tween.column)
            .is_some_and(|c| c.locked)
        {
            return Err("The drawing layer is locked.".into());
        }
        let (Some(key_a), Some(key_b)) = (
            self.doc.drawings.get(&tween.from).cloned(),
            self.doc.drawings.get(&tween.to).cloned(),
        ) else {
            return Err("A key drawing is missing.".into());
        };
        let now = tween::match_keys(&key_a, &key_b, &tween.pairs);
        tween.pairs = change(&key_a, &key_b, &now);
        let mut edits = Vec::new();
        let mut kept = 0;
        if redraw {
            let mut made_list = std::mem::take(&mut tween.made);
            for made in made_list.iter_mut() {
                let Some(current) = self.doc.drawings.get(&made.drawing) else {
                    continue;
                };
                if !assist_unchanged(current, made) {
                    kept += 1;
                    continue;
                }
                let before = Box::new((current.strokes.clone(), current.fills.clone()));
                let t = tween.progress(made.frame);
                let (strokes, fills) =
                    tween::blend(&key_a, &key_b, &tween.pairs, t, &mut self.doc.ids);
                let mut redrawn = current.clone();
                redrawn.strokes.clone_from(&strokes);
                redrawn.fills.clone_from(&fills);
                made.print = tween::print(&redrawn);
                made.style_print = Some(assist_style(&redrawn));
                edits.push(Edit::SetArtwork {
                    drawing: made.drawing,
                    before,
                    after: Box::new((strokes, fills)),
                });
            }
            tween.made = made_list;
        }
        let before = self.doc.tweens.clone();
        let mut after = before.clone();
        after[index] = tween;
        if edits.is_empty() && after == before {
            return Ok(kept);
        }
        edits.push(Edit::SetTweens { before, after });
        self.history.apply(&mut self.doc, name, edits);
        Ok(kept)
    }

    /// Look at and fix which line matches which for the in-betweens
    /// around the playhead (docs/plans/inbetweening.md, milestone 2).
    pub fn open_matches(&mut self) -> Result<(), String> {
        let index = self.tween_here().ok_or(
            "No in-betweens here: make them first, then fix their matches from a frame between the keys.",
        )?;
        self.match_edit = Some(crate::views::tween_edit::MatchEdit::new(
            self.doc.tweens[index].id,
        ));
        Ok(())
    }

    /// Remove only untouched generated exposures. Keep all artwork in the library.
    pub fn remove_inbetweens(&mut self) -> Result<(), String> {
        let index = self
            .tween_here()
            .ok_or("No in-betweens here: go to a frame between two keys that have them.")?;
        let tween = self.doc.tweens[index].clone();
        let span = tween.to_frame - tween.from_frame;
        // Keep exposed breakdowns, replacement drawings and intentional blanks.
        // Each surviving exposure holds until the next surviving change.
        let col = self
            .doc
            .xsheet
            .column(tween.column)
            .ok_or("Missing drawing layer.")?;
        if col.locked {
            return Err("The drawing layer is locked.".into());
        }
        let untouched: std::collections::HashSet<_> = tween
            .made
            .iter()
            .filter(|m| {
                self.doc
                    .drawings
                    .get(&m.drawing)
                    .is_some_and(|d| assist_unchanged(d, m))
            })
            .map(|m| m.drawing)
            .collect();
        let mut hold = col.get(tween.from_frame);
        let cells = (tween.from_frame..tween.to_frame)
            .map(|frame| {
                let current = col.get(frame);
                if !current.is_some_and(|id| untouched.contains(&id)) {
                    hold = current;
                }
                hold
            })
            .collect();
        let mut edits = Vec::new();
        if let Some(e) = Edit::splice(&self.doc, tween.column, tween.from_frame, span, cells) {
            edits.push(e);
        }
        let before = self.doc.tweens.clone();
        let mut after = before.clone();
        after.remove(index);
        edits.push(Edit::SetTweens { before, after });
        self.history
            .apply(&mut self.doc, "Remove Motion Assist", edits);
        Ok(())
    }

    pub fn insert_inbetweens(&mut self, count: u32) {
        let before = self.length();
        if count == 0 || count > 100_000u32.saturating_sub(before) {
            return;
        }
        let from = self.frame + 1;
        let mut edits = vec![Edit::SetLength {
            before,
            after: before + count,
        }];
        for column in &self.doc.xsheet.columns {
            let held = column.get(self.frame);
            if held.is_some() || column.len() >= from {
                edits.extend(Edit::splice(
                    &self.doc,
                    column.id,
                    from,
                    0,
                    vec![held; count as usize],
                ));
            }
        }
        self.retime_scene(Retime::Insert { from, count }, &mut edits);
        self.history
            .apply(&mut self.doc, "Insert in-betweens", edits);
        self.frame = from;
    }

    /// The opposite of [`Self::insert_inbetweens`]: take `count` frames
    /// out of the whole scene from the playhead on. Every layer loses
    /// them, and keys, bookmarks and charts after them move earlier, so
    /// a gap closes up everywhere at once. Keys on the removed frames go.
    pub fn remove_frames(&mut self, count: u32) {
        let before = self.length();
        let from = self.frame.max(1);
        let count = count.min((before + 1).saturating_sub(from));
        if count == 0 || count >= before {
            self.note("A scene keeps at least one frame");
            return;
        }
        let mut edits = vec![Edit::SetLength {
            before,
            after: before - count,
        }];
        for column in &self.doc.xsheet.columns {
            if column.len() >= from {
                edits.extend(Edit::splice(&self.doc, column.id, from, count, vec![]));
            }
        }
        self.retime_scene(Retime::Remove { from, count }, &mut edits);
        let name = if count == 1 {
            "Remove frame"
        } else {
            "Remove frames"
        };
        self.history.apply(&mut self.doc, name, edits);
        self.frame = from.min(before - count);
    }

    /// Move everything timed on the scene's frames (bookmarks, camera
    /// keys, node keys, pegs, bones, charts) to follow frames inserted or
    /// removed on every layer.
    fn retime_scene(&self, retime: Retime, edits: &mut Vec<Edit>) {
        let keys = |value: &mut Value| {
            if let Value::Keys(keys) = value {
                keys.retain(|key| retime.frame(key.frame).is_some());
                for key in keys.iter_mut() {
                    key.frame = retime.frame(key.frame).unwrap_or(key.frame);
                }
            }
        };
        if !self.doc.tweens.is_empty() {
            let before = self.doc.tweens.clone();
            let mut after = before.clone();
            for tween in &mut after {
                tween.from_frame = retime.squeeze(tween.from_frame);
                tween.to_frame = retime.squeeze(tween.to_frame);
                tween.made.retain(|made| retime.frame(made.frame).is_some());
                for made in &mut tween.made {
                    made.frame = retime.squeeze(made.frame);
                }
            }
            // Keys that met (the gap between them removed) have nothing
            // between them any more.
            after.retain(|tween| tween.to_frame > tween.from_frame);
            if after != before {
                edits.push(Edit::SetTweens { before, after });
            }
        }
        if !self.doc.bookmarks.is_empty() {
            let before = self.doc.bookmarks.clone();
            let mut after = before.clone();
            for bookmark in &mut after {
                bookmark.start = retime.squeeze(bookmark.start);
                bookmark.end = retime.squeeze(bookmark.end);
            }
            if after != before {
                edits.push(Edit::SetBookmarks { before, after });
            }
        }
        let mut camera_motion = self.doc.camera_motion.clone();
        for value in [
            &mut camera_motion.x,
            &mut camera_motion.y,
            &mut camera_motion.dolly,
        ] {
            keys(value);
        }
        if camera_motion != self.doc.camera_motion {
            edits.push(Edit::SetCameraMotion {
                before: self.doc.camera_motion.clone(),
                after: camera_motion,
            });
        }
        let mut fov = self.doc.camera_fov.clone();
        keys(&mut fov);
        if fov != self.doc.camera_fov {
            edits.push(Edit::SetCameraFov {
                before: self.doc.camera_fov.clone(),
                after: fov,
            });
        }
        // The Camera's keyed settings (a focus pull, an exposure change).
        let mut camera = self.doc.camera.clone();
        for (_, value) in camera.values_mut() {
            keys(value);
        }
        if camera != self.doc.camera {
            edits.push(Edit::SetCamera {
                before: Box::new(self.doc.camera.clone()),
                after: Box::new(camera),
            });
        }
        for (id, node) in self.doc.graph.nodes() {
            if let Some(before) = self.doc.graph.keys(id) {
                let after = before
                    .iter()
                    .filter_map(|(&frame, &key)| Some((retime.frame(frame)?, key)))
                    .collect();
                if *before != after {
                    edits.push(Edit::SetNodeKeys {
                        id,
                        before: before.clone(),
                        after,
                    });
                }
            }
            let mut after = node.clone();
            match &mut after.kind {
                NodeKind::Peg(peg) | NodeKind::Skeleton(peg) => {
                    for value in [&mut peg.x, &mut peg.y, &mut peg.z, &mut peg.rotation]
                        .into_iter()
                        .chain(peg.scale_x.iter_mut())
                        .chain(peg.scale_y.iter_mut())
                        .chain(peg.tilt.iter_mut().flat_map(|angles| angles.iter_mut()))
                    {
                        keys(value);
                    }
                }
                NodeKind::Bone(bone) => bone.values_mut().for_each(keys),
                // A chart keeps up with the drawings it was placed on.
                NodeKind::Chart(chart) => match retime {
                    Retime::Insert { from, count } => chart.insert_frames(from, count),
                    Retime::Remove { from, count } => chart.remove_frames(from, count),
                },
                _ => continue,
            }
            if &after != node {
                edits.push(Edit::SetNodeProperties {
                    id,
                    before: node.clone(),
                    after,
                });
            }
        }
    }

    pub fn set_length(&mut self, length: u32) {
        let before = self.doc.settings.length;
        if before != length {
            self.history.apply_merged(
                &mut self.doc,
                "Change scene length",
                "length",
                Edit::SetLength {
                    before,
                    after: length,
                },
            );
        }
    }

    /// Distinct drawings before and after the current one on the selected
    /// layer, nearest first, for onion skin.
    pub fn onion_drawings(&self) -> (Vec<Id>, Vec<Id>) {
        let Some(col) = self.doc.column(self.selected) else {
            return (vec![], vec![]);
        };
        let current = col.get(self.frame);
        let walk = |frames: &mut dyn Iterator<Item = u32>, n: u32| {
            let mut out: Vec<Id> = Vec::new();
            if n == 0 {
                return out;
            }
            for f in frames {
                if let Some(d) = col.get(f) {
                    if Some(d) != current && !out.contains(&d) {
                        out.push(d);
                        if out.len() as u32 >= n {
                            break;
                        }
                    }
                }
            }
            out
        };
        let end = col.len().min(self.length());
        let before = walk(
            &mut (1..=end.min(self.frame.saturating_sub(1))).rev(),
            self.onion.before,
        );
        let after = walk(&mut (self.frame.saturating_add(1)..=end), self.onion.after);
        (before, after)
    }

    /// Add or remove one earlier (`before`) or later drawing from onion skin.
    pub fn onion_step(&mut self, before: bool, delta: i32) {
        let n = if before {
            self.onion.before
        } else {
            self.onion.after
        };
        self.onion_set(before, n.saturating_add_signed(delta).min(9));
    }

    /// Harmony's "Onion Skin: N Previous/Next" shortcuts set a count and show it.
    pub fn onion_set(&mut self, before: bool, n: u32) {
        if before {
            self.onion.before = n;
        } else {
            self.onion.after = n;
        }
        if let Some((_, side)) = &mut self.onion.alignment_edit {
            if self.onion.before == 0 && self.onion.after == 0 {
                self.onion.alignment_edit = None;
            } else if n == 0 {
                *side = usize::from(before);
            }
        }
        self.onion.on = true;
    }

    // ---- Layers ----------------------------------------------------------

    fn add_layer_named(&mut self, name: &str, index: usize) {
        let snap = self.doc.make_layer(name, index);
        self.history.apply(
            &mut self.doc,
            "Add layer",
            vec![Edit::AddLayer(Box::new(snap))],
        );
    }

    /// Place imported images: each group becomes a layer above the
    /// selected one. A single image is a drawing held for the whole scene
    /// (a background or reference); a sequence is a drawing per frame from
    /// the current frame, lengthening the scene if needed. Pictures fit the
    /// camera frame, centred. One undo step for everything.
    pub fn import_images(&mut self, groups: Vec<crate::import::ImageGroup>) -> usize {
        use symphony_core::doc::{Media, MediaKind};
        use symphony_core::stroke::PlacedImage;
        let (sw, sh) = (
            self.doc.settings.width.max(1) as f32,
            self.doc.settings.height.max(1) as f32,
        );
        let mut edits = Vec::new();
        let mut placed = 0;
        let mut length = self.length();
        let index = self.selected.min(self.layer_count());
        for g in &groups {
            if g.frames.is_empty() {
                continue;
            }
            // A single picture filling most of the frame is a background:
            // it goes to the bottom. Anything else goes above the
            // selected layer.
            let fills_frame = !g.layered && g.frames.len() == 1 && {
                let [iw, ih] = g.frames[0].size;
                let (iw, ih) = (iw as f32, ih as f32);
                let k = (sw / iw).min(sh / ih);
                iw * k * ih * k >= 0.9 * sw * sh
            };
            // (Insertion clamps, so "past the end" is the bottom.)
            let at = if fills_frame { usize::MAX } else { index };
            let snap = self.doc.make_layer(&g.name, at);
            let column = snap.layer.column;
            edits.push(Edit::AddLayer(Box::new(snap)));
            let single = g.frames.len() == 1;
            let start = if single { 1 } else { self.frame };
            let mut cells: Vec<Option<Id>> = Vec::new();
            for f in &g.frames {
                self.doc.media.entry(f.key).or_insert(Media {
                    kind: MediaKind::Image,
                    file: f.file.clone(),
                    name: f.name.clone(),
                    size: f.size,
                    seconds: 0.0,
                });
                let (iw, ih) = (f.size[0] as f32, f.size[1] as f32);
                let k = (sw / iw).min(sh / ih);
                let (w, h) = (iw * k, ih * k);
                let mut d = self.doc.make_drawing(column);
                d.image = Some(PlacedImage {
                    media: f.key,
                    rect: [-w / 2.0, -h / 2.0, w, h],
                });
                cells.push(Some(d.id));
                edits.push(Edit::AddDrawing { drawing: d });
                placed += 1;
            }
            if single {
                cells = vec![cells[0]; length.max(1) as usize];
            }
            let end = start + cells.len() as u32 - 1;
            if end > length {
                edits.push(Edit::SetLength {
                    before: length,
                    after: end,
                });
                length = end;
            }
            edits.push(Edit::SetCells {
                column,
                from: start,
                before: vec![None; cells.len()],
                after: cells,
            });
        }
        if !edits.is_empty() {
            let name = if placed == 1 {
                "Import image"
            } else {
                "Import images"
            };
            self.history.apply(&mut self.doc, name, edits);
        }
        placed
    }

    /// Add vector drawings made from imported files (SVG, or vectorized
    /// pictures): one layer per group, a drawing per frame, fitted to the
    /// scene like a picture. Colour zones go on Colour Art, lines on Line
    /// Art; their colours join the palette (an existing swatch of the same
    /// colour is reused). One undo step. Returns the drawings added.
    pub fn import_vectors(&mut self, groups: Vec<crate::import::VectorGroup>) -> usize {
        use crate::vector_import::Part;
        use symphony_core::stroke::{ArtLayer, Fill};
        let (sw, sh) = (
            self.doc.settings.width.max(1) as f32,
            self.doc.settings.height.max(1) as f32,
        );
        let mut palette = self.doc.palette.clone();
        let mut palette_changed = false;
        let mut edits = Vec::new();
        let mut placed = 0;
        let mut length = self.length();
        let index = self.selected.min(self.layer_count());
        for g in &groups {
            if g.frames.is_empty() {
                continue;
            }
            let snap = self.doc.make_layer(&g.name, index);
            let column = snap.layer.column;
            edits.push(Edit::AddLayer(Box::new(snap)));
            let single = g.frames.len() == 1;
            let start = if single { 1 } else { self.frame };
            let mut cells: Vec<Option<Id>> = Vec::new();
            for art in &g.frames {
                let [w, h] = art.size;
                let k = (sw / w.max(1e-3)).min(sh / h.max(1e-3));
                let place = |p: [f32; 2]| [(p[0] - w / 2.0) * k, (p[1] - h / 2.0) * k];
                let mut d = self.doc.make_drawing(column);
                for piece in &art.pieces {
                    let [r, gg, b, a] = piece.rgba;
                    let swatch = match palette
                        .swatches
                        .iter()
                        .find(|sw| sw.rgb == [r, gg, b] && sw.opacity == a)
                    {
                        Some(sw) => sw.id,
                        None => {
                            let id = self.doc.ids.fresh();
                            palette.swatches.push(symphony_core::palette::Swatch {
                                id,
                                name: format!("Imported #{r:02X}{gg:02X}{b:02X}"),
                                rgb: [r, gg, b],
                                opacity: a,
                                protected: false,
                                dynamics: None,
                            });
                            palette_changed = true;
                            id
                        }
                    };
                    let shape: Vec<Vec<[f32; 2]>> = piece
                        .shape
                        .iter()
                        .map(|ring| ring.iter().map(|&p| place(p)).collect())
                        .collect();
                    match piece.part {
                        Part::Zone => d.fills.push(Fill {
                            linked: None,
                            id: self.doc.ids.fresh(),
                            swatch,
                            art: ArtLayer::ColourArt,
                            contours: shape,
                        }),
                        Part::Line => d.strokes.push(Stroke {
                            id: self.doc.ids.fresh(),
                            kind: StrokeKind::Brush,
                            art: ArtLayer::LineArt,
                            swatch,
                            min_width: 1.0,
                            max_width: 1.0,
                            points: Vec::new(),
                            tips: Default::default(),
                            texture: None,
                            shape,
                        }),
                    }
                }
                cells.push(Some(d.id));
                edits.push(Edit::AddDrawing { drawing: d });
                placed += 1;
            }
            if single {
                cells = vec![cells[0]; length.max(1) as usize];
            }
            let end = start + cells.len() as u32 - 1;
            if end > length {
                edits.push(Edit::SetLength {
                    before: length,
                    after: end,
                });
                length = end;
            }
            edits.push(Edit::SetCells {
                column,
                from: start,
                before: vec![None; cells.len()],
                after: cells,
            });
        }
        if palette_changed {
            edits.insert(
                0,
                Edit::SetPalette {
                    before: self.doc.palette.clone(),
                    after: palette,
                },
            );
        }
        if !edits.is_empty() {
            self.history
                .apply(&mut self.doc, "Import as vector drawing", edits);
        }
        placed
    }

    /// Change the camera frame's black bars (one undo step per change).
    pub fn set_bars(&mut self, after: symphony_core::doc::Bars) {
        let before = self.doc.settings.bars;
        if before != after {
            self.history.apply(
                &mut self.doc,
                "Black bars",
                vec![Edit::SetBars { before, after }],
            );
        }
    }

    /// Place imported sounds on the timeline from the current frame,
    /// lengthening the scene to fit. One undo step.
    pub fn import_sounds(&mut self, sounds: Vec<crate::import::StagedSound>) -> usize {
        use symphony_core::doc::{Media, MediaKind, SoundClip};
        if sounds.is_empty() {
            return 0;
        }
        let before = self.doc.sounds.clone();
        let mut after = before.clone();
        let fps = self.doc.settings.fps.max(1.0);
        let mut end = self.length();
        for s in &sounds {
            self.doc.media.entry(s.key).or_insert(Media {
                kind: MediaKind::Sound,
                file: s.file.clone(),
                name: s.name.clone(),
                size: [0, 0],
                seconds: s.seconds,
            });
            after.push(SoundClip {
                media: s.key,
                name: s.name.clone(),
                start: self.frame,
                muted: false,
            });
            let last = self.frame + (s.seconds * fps).ceil() as u32;
            end = end.max(last.saturating_sub(1));
        }
        let mut edits = vec![Edit::SetSounds { before, after }];
        if end > self.length() {
            edits.push(Edit::SetLength {
                before: self.length(),
                after: end,
            });
        }
        let name = if sounds.len() == 1 {
            "Import sound"
        } else {
            "Import sounds"
        };
        self.history.apply(&mut self.doc, name, edits);
        sounds.len()
    }

    /// Add a layer above the selected one, like Harmony's Add Drawing Layer.
    pub fn add_layer(&mut self) {
        self.add_layer_at(None);
    }

    pub fn add_layer_at(&mut self, position: Option<[f32; 2]>) {
        self.add_drawing_layer(position, None);
    }

    pub fn add_layer_for_bone(&mut self, bone: NodeId, peg_at: [f32; 2], drawing_at: [f32; 2]) {
        self.add_drawing_layer(Some(drawing_at), Some((bone, peg_at)));
    }

    fn add_drawing_layer(&mut self, position: Option<[f32; 2]>, bone: Option<(NodeId, [f32; 2])>) {
        let n = (1..)
            .find(|n| (0..self.layer_count()).all(|i| self.layer_name(i) != format!("Drawing {n}")))
            .unwrap_or(1);
        let index = self.selected.min(self.layer_count());
        let mut layer = self.doc.make_layer(&format!("Drawing {n}"), index);
        let node = layer.layer.node;
        let peg = layer.layer.peg;
        if let Some((from, _)) = bone {
            layer.links.push(symphony_core::graph::Link {
                from,
                to: peg,
                port: 0,
            });
        }
        let mut edits = vec![Edit::AddLayer(Box::new(layer))];
        if let Some((_, after)) = bone {
            edits.push(Edit::MoveNode {
                id: peg,
                before: None,
                after,
            });
        }
        if let Some(after) = position {
            edits.push(Edit::MoveNode {
                id: node,
                before: None,
                after,
            });
        }
        self.history.apply(&mut self.doc, "Add layer", edits);
        self.selected = index;
    }

    /// Move layer `from` to position `to` in the stack, undoably; the
    /// selection follows the layer.
    pub fn move_layer(&mut self, from: usize, to: usize) {
        let n = self.layer_count();
        if from >= n || to >= n || from == to {
            return;
        }
        let name = self.layer_name(from).to_owned();
        self.history.apply(
            &mut self.doc,
            "Move layer",
            vec![symphony_core::history::Edit::MoveLayer { from, to }],
        );
        self.selected = to;
        self.note(format!("Moved {name}"));
    }

    pub fn delete_layer(&mut self, i: usize) {
        if self.layer_count() <= 1 {
            self.note("A scene needs at least one layer");
            return;
        }
        if let Some(snap) = self.doc.snapshot_layer(i) {
            let name = self.layer_name(i).to_owned();
            self.history.apply(
                &mut self.doc,
                "Delete layer",
                vec![Edit::RemoveLayer(Box::new(snap))],
            );
            self.clamp_selection();
            self.note(format!("Deleted {name}. Undo brings it back."));
        }
    }

    pub fn rename_layer(&mut self, i: usize, name: &str) {
        let name = name.trim();
        let Some(col) = self.doc.column(i) else {
            return;
        };
        if name.is_empty() || name == col.name {
            return;
        }
        let (column, before) = (col.id, col.name.clone());
        self.history.apply(
            &mut self.doc,
            "Rename layer",
            vec![Edit::Rename {
                column,
                before,
                after: name.into(),
            }],
        );
    }

    pub fn toggle_visible(&mut self, i: usize) {
        let Some(col) = self.doc.column(i) else {
            return;
        };
        let (column, before) = (col.id, col.visible);
        let name = if before { "Hide layer" } else { "Show layer" };
        self.history.apply(
            &mut self.doc,
            name,
            vec![Edit::SetVisible {
                column,
                before,
                after: !before,
            }],
        );
    }

    // ---- Pegs and colour -------------------------------------------------

    /// Set a peg's parameters. Repeated calls during one drag merge.
    pub fn set_peg(&mut self, layer: usize, after: PegParams) {
        let Some(l) = self.doc.layers.get(layer).copied() else {
            return;
        };
        self.set_peg_by_id(l.peg, after);
    }

    fn set_peg_by_id(&mut self, id: NodeId, after: PegParams) {
        let Some(NodeKind::Peg(before)) = self.doc.graph.node(id).map(|node| &node.kind) else {
            return;
        };
        if *before != after {
            let before = before.clone();
            self.history.apply_merged(
                &mut self.doc,
                "Move peg",
                &format!("peg-{}", id.0),
                Edit::SetPeg {
                    node: id,
                    before,
                    after,
                },
            );
        }
    }

    fn apply_palette(
        &mut self,
        name: &str,
        palette: symphony_core::palette::Palette,
        mut edits: Vec<Edit>,
    ) {
        edits.push(Edit::SetPalette {
            before: self.doc.palette.clone(),
            after: palette,
        });
        self.history.apply(&mut self.doc, name, edits);
    }

    /// Set a swatch's dynamic colour. A drag of one of its sliders is one
    /// undo step, as for its colour.
    pub fn set_swatch_dynamics(
        &mut self,
        id: Id,
        dynamics: Option<Box<symphony_core::dynamics::Dynamics>>,
    ) {
        let mut palette = self.doc.palette.clone();
        let Some(sw) = palette.swatches.iter_mut().find(|sw| sw.id == id) else {
            return;
        };
        if sw.dynamics == dynamics {
            return;
        }
        sw.dynamics = dynamics;
        let edit = Edit::SetPalette {
            before: self.doc.palette.clone(),
            after: palette,
        };
        self.history.apply_merged(
            &mut self.doc,
            "Dynamic colour",
            &format!("dynamics-{}", id.0),
            edit,
        );
    }

    pub fn add_swatch(&mut self) {
        let [r, g, b, opacity] = self.doc.swatch_rgba(self.swatch);
        let id = self.doc.ids.fresh();
        let mut palette = self.doc.palette.clone();
        palette.swatches.push(symphony_core::palette::Swatch {
            id,
            name: "New colour".into(),
            rgb: [r, g, b],
            opacity,
            protected: false,
            dynamics: None,
        });
        self.apply_palette("Add colour", palette, Vec::new());
        self.swatch = id;
    }

    /// The current tool's size (Pencil, Eraser, or the Brush for the
    /// rest), changed by `f` and kept in range; the minimum follows.
    pub fn scale_tool_size(&mut self, f: impl Fn(f32) -> f32) {
        let min = if self.tool == Tool::Eraser { 1.0 } else { 0.5 };
        let b = self.tool_settings_mut();
        let old = b.max_width.max(0.01);
        let new = f(old).clamp(min, crate::views::panels::MAX_TOOL_SIZE);
        b.min_width = (b.min_width * new / old).min(new);
        b.max_width = new;
        self.notice = Some(format!("Tool size {new:.1}"));
    }

    /// The settings of the tool in use: Pencil, Eraser, or the Brush.
    pub fn tool_settings_mut(&mut self) -> &mut BrushSettings {
        match self.tool {
            Tool::Pencil => &mut self.pencil,
            Tool::Eraser => &mut self.eraser,
            _ => &mut self.brush,
        }
    }

    /// Add a colour to the palette and make it current.
    pub fn add_colour(&mut self, undo_name: &str, name: String, rgba: [u8; 4]) -> Id {
        let [r, g, b, opacity] = rgba;
        let id = self.doc.ids.fresh();
        let mut palette = self.doc.palette.clone();
        palette.swatches.push(symphony_core::palette::Swatch {
            id,
            name,
            rgb: [r, g, b],
            opacity,
            protected: false,
            dynamics: None,
        });
        self.apply_palette(undo_name, palette, Vec::new());
        self.swatch = id;
        id
    }

    /// Add several colours as one step (a suggested set from a colour
    /// editor), making the first one current.
    pub fn add_colours(&mut self, undo_name: &str, colours: Vec<(String, [u8; 4])>) {
        let mut palette = self.doc.palette.clone();
        let mut first = None;
        for (name, [r, g, b, opacity]) in colours {
            let id = self.doc.ids.fresh();
            first.get_or_insert(id);
            palette.swatches.push(symphony_core::palette::Swatch {
                id,
                name,
                rgb: [r, g, b],
                opacity,
                protected: false,
                dynamics: None,
            });
        }
        let Some(first) = first else { return };
        self.apply_palette(undo_name, palette, Vec::new());
        self.swatch = first;
    }

    #[cfg(target_os = "macos")]
    pub fn use_screen_colour(&mut self, rgb: [u8; 3]) {
        if let Some(swatch) = self
            .doc
            .palette
            .swatches
            .iter()
            .find(|swatch| swatch.rgb == rgb && swatch.opacity == 255)
        {
            self.swatch = swatch.id;
            return;
        }
        let [r, g, b] = rgb;
        self.add_colour(
            "Pick screen colour",
            format!("#{r:02X}{g:02X}{b:02X}"),
            [r, g, b, 255],
        );
    }

    pub fn rename_swatch(&mut self, id: Id, name: &str) {
        let mut palette = self.doc.palette.clone();
        let Some(swatch) = palette.get_mut(id) else {
            return;
        };
        let name = name.trim();
        if name.is_empty() || swatch.name == name {
            return;
        }
        swatch.name = name.into();
        self.apply_palette("Rename colour", palette, Vec::new());
    }

    pub fn move_swatch(&mut self, id: Id, delta: isize) {
        let mut palette = self.doc.palette.clone();
        let Some(index) = palette.swatches.iter().position(|sw| sw.id == id) else {
            return;
        };
        let Some(next) = index
            .checked_add_signed(delta)
            .filter(|i| *i < palette.swatches.len())
        else {
            return;
        };
        palette.swatches.swap(index, next);
        self.apply_palette("Move colour", palette, Vec::new());
    }

    pub fn delete_swatch(&mut self, id: Id, replacement: Id) {
        let mut palette = self.doc.palette.clone();
        if id == replacement || palette.get(id).is_none() || palette.get(replacement).is_none() {
            return;
        }
        palette.swatches.retain(|sw| sw.id != id);
        let mut edits = Vec::new();
        for (&drawing, d) in &self.doc.drawings {
            for st in d.strokes.iter().filter(|s| s.swatch == id) {
                edits.push(Edit::SetStrokeSwatch {
                    drawing,
                    stroke: st.id,
                    before: id,
                    after: replacement,
                });
            }
            for fill in d.fills.iter().filter(|f| f.swatch == id) {
                edits.push(Edit::SetFillSwatch {
                    drawing,
                    fill: fill.id,
                    before: id,
                    after: replacement,
                });
            }
        }
        self.apply_palette("Remove colour", palette, edits);
        if self.swatch == id {
            self.swatch = replacement;
        }
    }

    /// Harmony's L: switch between Line Art and Colour Art.
    pub fn switch_line_colour_art(&mut self) {
        self.art = match self.art {
            ArtLayer::LineArt => ArtLayer::ColourArt,
            _ => ArtLayer::LineArt,
        };
        self.after_art_change();
    }

    /// Harmony's colon: switch between Overlay and Underlay (when enabled).
    pub fn switch_overlay_underlay(&mut self) {
        if !self.overlay_underlay {
            self.note("Overlay and Underlay are off. Turn on Support Overlay and Underlay Arts in Preferences.");
            return;
        }
        self.art = match self.art {
            ArtLayer::Overlay => ArtLayer::Underlay,
            _ => ArtLayer::Overlay,
        };
        self.after_art_change();
    }

    pub fn set_art(&mut self, art: ArtLayer) {
        if self.art != art {
            self.art = art;
            self.after_art_change();
        }
    }

    /// How strongly the Sketch art layer shows while drawing on another
    /// art layer (full while drawing on it).
    pub fn sketch_opacity(&self) -> f32 {
        if self.art == ArtLayer::Sketch {
            1.0
        } else {
            SKETCH_BEHIND
        }
    }

    /// Tools work on one art layer, so a selection on another is dropped.
    fn after_art_change(&mut self) {
        self.selection.strokes.clear();
        self.note(format!("Drawing on {}", art_name(self.art)));
    }

    /// Harmony's Create Colour Art from Line Art (*): copy the selected
    /// Line Art lines, or all of them, into Colour Art as invisible strokes
    /// that close paint zones there. One undo step.
    pub fn create_colour_art(&mut self, layer: usize, frame: u32) {
        if self.open_column(layer).is_none() {
            return;
        }
        let Some(drawing) = self.doc.exposed(layer, frame) else {
            self.note("There's no drawing here");
            return;
        };
        let Some(d) = self.doc.drawings.get(&drawing) else {
            return;
        };
        let chosen: Vec<Stroke> = d
            .strokes
            .iter()
            .filter(|st| st.art == ArtLayer::LineArt)
            .filter(|st| {
                self.selection.drawing != Some(drawing)
                    || self.selection.strokes.is_empty()
                    || self.selection.strokes.contains(&st.id)
            })
            .cloned()
            .collect();
        if chosen.is_empty() {
            self.note("There's no Line Art to create Colour Art from");
            return;
        }
        let n = chosen.len();
        let mut edits = Vec::with_capacity(n);
        for mut st in chosen {
            st.id = self.doc.ids.fresh();
            st.art = ArtLayer::ColourArt;
            st.kind = StrokeKind::Invisible;
            st.texture = None;
            edits.push(Edit::AddStroke {
                drawing,
                stroke: st,
            });
        }
        self.history
            .apply(&mut self.doc, "Create Colour Art from Line Art", edits);
        self.note(format!(
            "Created {n} Colour Art stroke{} from Line Art",
            if n == 1 { "" } else { "s" }
        ));
    }

    // ---- Line Editor ------------------------------------------------------

    /// Strokes of `drawing` the Line Editor can change: vector lines on the
    /// current art layer, including cut outlines when the edit supports them.
    /// Only strokes whose bounds come within `reach` of `near` (when given)
    /// are copied, so a drag stays fast on busy drawings.
    fn editable(&self, drawing: Id, near: Option<([f32; 2], f32)>, contours: bool) -> Vec<Stroke> {
        let art = self.art;
        let close = |st: &Stroke| {
            let Some((c, r)) = near else { return true };
            symphony_vector::bounds(st).is_some_and(|(lo, hi)| {
                c[0] + r >= lo[0] && c[0] - r <= hi[0] && c[1] + r >= lo[1] && c[1] - r <= hi[1]
            })
        };
        self.doc
            .drawings
            .get(&drawing)
            .map(|d| {
                d.strokes
                    .iter()
                    .filter(|st| st.art == art && (contours || st.shape.is_empty()) && close(st))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn commit_line_edit(&mut self, drawing: Id, before: Vec<Stroke>, after: Vec<Stroke>) {
        if before != after {
            self.history.apply_merged(
                &mut self.doc,
                "Edit lines",
                "line-edit",
                Edit::SetStrokes {
                    drawing,
                    before,
                    after,
                },
            );
        }
    }

    /// Push: points within `radius` of `at` follow `delta`, fully at the
    /// centre and fading smoothly to nothing at the edge. Lines get extra
    /// points near the brush first, so they bend smoothly.
    pub fn line_push(&mut self, drawing: Id, at: [f32; 2], radius: f32, delta: [f32; 2]) {
        let strength = self.line_edit_strength.clamp(0.0, 1.0);
        let r = radius.max(1e-3);
        let weight = |p: &Point| {
            let d = (p.x - at[0]).hypot(p.y - at[1]) / r;
            if d >= 1.0 {
                0.0
            } else {
                // Smooth falloff: 1 at the centre, 0 at the edge, no step.
                let t = 1.0 - d;
                t * t * (3.0 - 2.0 * t) * strength
            }
        };
        let mut before = Vec::new();
        let mut after = Vec::new();
        for st in self.editable(drawing, Some((at, r)), true) {
            if !st.shape.is_empty() {
                let mut moved = st.clone();
                let mut changed = false;
                for point in moved.shape.iter_mut().flatten() {
                    let w = weight(&Point {
                        x: point[0],
                        y: point[1],
                        ..Point::default()
                    });
                    if w > 0.0 {
                        point[0] += delta[0] * w;
                        point[1] += delta[1] * w;
                        changed = true;
                    }
                }
                if changed {
                    // Keep the stamp path aligned with the edited contour.
                    for p in &mut moved.points {
                        let w = weight(p);
                        p.x += delta[0] * w;
                        p.y += delta[1] * w;
                    }
                    if !self.line_touched.contains(&st.id) {
                        self.line_touched.push(st.id);
                    }
                    before.push(st);
                    after.push(moved);
                }
                continue;
            }
            if !st.points.iter().any(|p| weight(p) > 0.0)
                && !st.points.windows(2).any(|w| {
                    // A long segment can pass through the brush with both
                    // ends outside it.
                    let mid = Point {
                        x: (w[0].x + w[1].x) * 0.5,
                        y: (w[0].y + w[1].y) * 0.5,
                        pressure: 1.0,
                        width_offset: 0.0,
                        pen: Default::default(),
                    };
                    weight(&mid) > 0.0
                })
            {
                continue;
            }
            let mut moved = st.clone();
            moved.points = densify_near(&st.points, at, r, r * 0.25);
            for p in &mut moved.points {
                let w = weight(p);
                p.x += delta[0] * w;
                p.y += delta[1] * w;
            }
            if !self.line_touched.contains(&st.id) {
                self.line_touched.push(st.id);
            }
            before.push(st);
            after.push(moved);
        }
        self.commit_line_edit(drawing, before, after);
    }

    pub fn line_sculpt(
        &mut self,
        drawing: Id,
        at: [f32; 2],
        radius: f32,
        mode: LineSculpt,
        amount: f32,
    ) {
        let amount = (amount * self.line_edit_strength).clamp(0.0, 1.0);
        let mut before = Vec::new();
        let mut after = Vec::new();
        for stroke in self.editable(drawing, Some((at, radius)), false) {
            if stroke.kind == StrokeKind::Invisible {
                continue;
            }
            let mut next = stroke.clone();
            for (index, point) in next.points.iter_mut().enumerate() {
                let t = (1.0 - (point.x - at[0]).hypot(point.y - at[1]) / radius.max(1e-3))
                    .clamp(0.0, 1.0);
                let strength = amount * t * t * (3.0 - 2.0 * t);
                if strength == 0.0 {
                    continue;
                }
                match mode {
                    LineSculpt::Smooth => {
                        if index > 0 && index + 1 < stroke.points.len() {
                            let a = stroke.points[index - 1];
                            let b = stroke.points[index + 1];
                            point.x += ((a.x + b.x) * 0.5 - point.x) * strength * 0.5;
                            point.y += ((a.y + b.y) * 0.5 - point.y) * strength * 0.5;
                        }
                    }
                    LineSculpt::SmoothPressure => {
                        if index > 0 && index + 1 < stroke.points.len() {
                            let average = (stroke.points[index - 1].pressure
                                + stroke.points[index + 1].pressure)
                                * 0.5;
                            point.pressure += (average - point.pressure) * strength;
                        }
                    }
                    LineSculpt::Thicken => point.width_offset += strength * radius * 0.25,
                    LineSculpt::Thin => {
                        let available = (stroke.point_width(point) - 0.1).max(0.0);
                        point.width_offset -= (strength * radius * 0.25).min(available);
                    }
                    LineSculpt::Push => {}
                }
            }
            if next != stroke {
                if !self.line_touched.contains(&stroke.id) {
                    self.line_touched.push(stroke.id);
                }
                before.push(stroke);
                after.push(next);
            }
        }
        self.commit_line_edit(drawing, before, after);
    }

    /// Shift-paint: add the points within `radius` of `at` to the
    /// Line Editor's selection.
    pub fn line_select(&mut self, drawing: Id, at: [f32; 2], radius: f32) {
        for st in self.editable(drawing, Some((at, radius)), true) {
            let mut select = |i, [x, y]: [f32; 2]| {
                if (x - at[0]).hypot(y - at[1]) <= radius && !self.line_points.contains(&(st.id, i))
                {
                    self.line_points.push((st.id, i));
                }
            };
            if st.shape.is_empty() {
                for (i, p) in st.points.iter().enumerate() {
                    select(i, [p.x, p.y]);
                }
            } else {
                for (i, &p) in st.shape.iter().flatten().enumerate() {
                    select(i, p);
                }
            }
        }
    }

    /// Move only the selected points.
    pub fn line_move_selected(&mut self, drawing: Id, delta: [f32; 2]) {
        let mut before = Vec::new();
        let mut after = Vec::new();
        let picked_ids: Vec<Id> = self.line_points.iter().map(|(id, _)| *id).collect();
        for st in self
            .editable(drawing, None, true)
            .into_iter()
            .filter(|st| picked_ids.contains(&st.id))
        {
            let picked: Vec<usize> = self
                .line_points
                .iter()
                .filter(|(id, _)| *id == st.id)
                .map(|(_, i)| *i)
                .collect();
            if picked.is_empty() {
                continue;
            }
            let mut moved = st.clone();
            for i in picked {
                if moved.shape.is_empty() {
                    if let Some(p) = moved.points.get_mut(i) {
                        p.x += delta[0];
                        p.y += delta[1];
                    }
                } else if let Some(p) = moved.shape.iter_mut().flatten().nth(i) {
                    p[0] += delta[0];
                    p[1] += delta[1];
                }
            }
            if !self.line_touched.contains(&st.id) {
                self.line_touched.push(st.id);
            }
            before.push(st);
            after.push(moved);
        }
        self.commit_line_edit(drawing, before, after);
    }

    fn reduction_target(&self) -> Option<(Id, Vec<Id>)> {
        if self.doc.column(self.selected)?.locked {
            return None;
        }
        if self.tool == Tool::LineEditor && !self.line_points.is_empty() {
            let drawing = self.doc.exposed(self.selected, self.frame)?;
            return Some((
                drawing,
                self.line_points.iter().map(|(id, _)| *id).collect(),
            ));
        }
        Some((self.selection.drawing?, self.selection.strokes.clone()))
    }

    pub fn has_selected_points(&self) -> bool {
        self.selected_strokes()
            .iter()
            .any(|stroke| !stroke.points.is_empty() || !stroke.shape.is_empty())
            || !self.selected_fills().is_empty()
    }

    pub fn cut_area(&mut self, drawing: Id, polygon: Vec<[f32; 2]>, add: bool, remove: bool) {
        if self.open_column(self.selected).is_none() {
            return;
        }
        use symphony_vector::shape;
        let Some(doc) = self.doc.drawings.get(&drawing) else {
            return;
        };
        let clip = shape::from_polygons(vec![polygon.clone()], true);
        if clip.is_empty() {
            return;
        }
        let clip: Vec<_> = clip.into_iter().flatten().collect();
        let Some(bounds) =
            clip.iter()
                .flatten()
                .copied()
                .fold(None, |acc: Option<([f32; 2], [f32; 2])>, p| {
                    Some(acc.map_or((p, p), |(lo, hi)| {
                        (
                            [lo[0].min(p[0]), lo[1].min(p[1])],
                            [hi[0].max(p[0]), hi[1].max(p[1])],
                        )
                    }))
                })
        else {
            return;
        };
        let mut picked = Vec::new();
        let mut edits = Vec::new();
        let mut selection = if add || remove {
            self.selection.strokes.clone()
        } else {
            Vec::new()
        };
        for (index, stroke) in doc.strokes.iter().enumerate().rev().filter(|(_, stroke)| {
            stroke.art == self.art
                && symphony_vector::bounds(stroke).is_some_and(|(lo, hi)| {
                    (0..2).all(|axis| lo[axis] <= bounds.1[axis] && hi[axis] >= bounds.0[axis])
                })
        }) {
            let outlines = match stroke.texture.filter(|texture| texture.vector) {
                Some(texture) => symphony_vector::stamped::vector_brush_shapes(
                    stroke,
                    &texture,
                    texture.tip.and_then(|id| self.doc.textures.get(&id)),
                ),
                None => shape::outline(stroke),
            };
            let Some((inside, outside)) = shape::split(&outlines, &clip) else {
                continue;
            };
            if outside.is_empty() {
                picked.push(stroke.id);
                continue;
            }
            let was_selected = selection.contains(&stroke.id);
            selection.retain(|id| *id != stroke.id);
            let pieces = symphony_vector::cut::split_path(stroke, &clip)
                .filter(|pieces| {
                    pieces.iter().filter(|(inside, _)| *inside).count() == inside.len()
                        && pieces.iter().filter(|(inside, _)| !inside).count() == outside.len()
                })
                .unwrap_or_else(|| {
                    outside
                        .into_iter()
                        .map(|shape| (false, shape))
                        .chain(inside.into_iter().map(|shape| (true, shape)))
                        .map(|(inside, shape)| {
                            (
                                inside,
                                Stroke {
                                    shape,
                                    ..stroke.clone()
                                },
                            )
                        })
                        .collect()
                });
            let after = pieces
                .into_iter()
                .map(|(inside, mut piece)| {
                    let id = self.doc.ids.fresh();
                    if inside {
                        picked.push(id);
                    }
                    if was_selected && (!remove || !inside) {
                        selection.push(id);
                    }
                    piece.id = id;
                    piece
                })
                .collect();
            edits.push(Edit::ReplaceStroke {
                drawing,
                index,
                before: stroke.clone(),
                after,
            });
        }
        for (index, fill) in doc
            .fills
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, fill)| fill.art == self.art)
        {
            let Some((inside, outside)) = shape::split(std::slice::from_ref(&fill.contours), &clip)
            else {
                continue;
            };
            if outside.is_empty() {
                picked.push(fill.id);
                continue;
            }
            let was_selected = selection.contains(&fill.id);
            selection.retain(|id| *id != fill.id);
            let after = outside
                .into_iter()
                .map(|shape| (false, shape))
                .chain(inside.into_iter().map(|shape| (true, shape)))
                .map(|(inside, contours)| {
                    let id = self.doc.ids.fresh();
                    if inside {
                        picked.push(id);
                    }
                    if was_selected && (!remove || !inside) {
                        selection.push(id);
                    }
                    symphony_core::stroke::Fill {
                        id,
                        contours,
                        linked: None,
                        ..fill.clone()
                    }
                })
                .collect();
            edits.push(Edit::ReplaceFill {
                drawing,
                index,
                before: fill.clone(),
                after,
            });
        }
        self.history.apply(&mut self.doc, "Cut artwork", edits);
        if remove {
            selection.retain(|id| !picked.contains(id));
        } else {
            selection.extend(picked);
            selection.sort_unstable();
            selection.dedup();
        }
        self.selection.cut_outline =
            (!add && !remove && !selection.is_empty()).then(|| (selection.clone(), polygon));
        self.selection.strokes = selection;
    }

    pub fn can_reduce_points(&self) -> bool {
        self.reduction_target().is_some_and(|(drawing, ids)| {
            self.doc.drawings.get(&drawing).is_some_and(|doc| {
                doc.strokes.iter().any(|stroke| {
                    ids.contains(&stroke.id) && stroke.shape.is_empty() && stroke.points.len() > 2
                })
            })
        })
    }

    pub fn reduce_points(&mut self) {
        let Some((drawing, ids)) = self.reduction_target() else {
            return;
        };
        let Some(doc) = self.doc.drawings.get(&drawing) else {
            return;
        };
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut removed = 0;
        for stroke in doc
            .strokes
            .iter()
            .filter(|stroke| ids.contains(&stroke.id) && stroke.shape.is_empty())
        {
            let points = symphony_vector::curve::simplify(
                &stroke.points,
                self.point_reduction,
                stroke.max_width - stroke.min_width,
            );
            if points.len() < stroke.points.len() {
                removed += stroke.points.len() - points.len();
                before.push(stroke.clone());
                after.push(Stroke {
                    points,
                    ..stroke.clone()
                });
            }
        }
        if removed == 0 {
            self.note("No points could be removed at that tolerance");
            return;
        }
        let mut edits = crate::paint_links::refit(doc, &after, &[], None);
        edits.insert(
            0,
            Edit::SetStrokes {
                drawing,
                before,
                after,
            },
        );
        self.history
            .apply(&mut self.doc, "Reduce stroke points", edits);
        self.line_points.clear();
        self.note(format!("Removed {removed} stroke points"));
    }

    /// After a push: slim the lines it touched back down to the stroke
    /// detail setting (the push added points to bend smoothly).
    pub fn line_edit_finish(&mut self, drawing: Id, tolerance: f32) {
        let mut before = Vec::new();
        let mut after = Vec::new();
        let touched = std::mem::take(&mut self.line_touched);
        for st in self
            .editable(drawing, None, false)
            .into_iter()
            .filter(|st| touched.contains(&st.id))
        {
            let span = st.max_width - st.min_width;
            let slim = symphony_vector::curve::simplify(&st.points, tolerance, span);
            if slim.len() < st.points.len() {
                let mut s2 = st.clone();
                s2.points = slim;
                before.push(st);
                after.push(s2);
            }
        }
        // Part of the same gesture, so the whole drag is one undo step.
        self.commit_line_edit(drawing, before, after);
        if let Some(doc) = self.doc.drawings.get(&drawing) {
            let changed: Vec<_> = doc
                .strokes
                .iter()
                .filter(|stroke| touched.contains(&stroke.id))
                .cloned()
                .collect();
            for edit in crate::paint_links::refit(doc, &changed, &[], None) {
                self.history
                    .apply_merged(&mut self.doc, "Edit lines", "line-edit", edit);
            }
        }
        self.end_gesture();
    }

    /// The thickness profile of the one selected pencil line, for Harmony's
    /// New Thickness Stencil.
    pub fn selected_stencil(&self) -> Option<Stencil> {
        let [id] = self.selection.strokes.as_slice() else {
            return None;
        };
        let d = self.doc.drawings.get(&self.selection.drawing?)?;
        let st = d.strokes.iter().find(|st| st.id == *id)?;
        (st.kind == StrokeKind::Pencil)
            .then(|| stencil_from(st))
            .flatten()
    }

    /// Does painting have to leave this swatch's zones and lines alone?
    pub fn is_locked(&self, swatch: Id) -> bool {
        self.respect_protected && self.doc.palette.get(swatch).is_some_and(|sw| sw.protected)
    }

    fn note_protected(&mut self, swatch: Id) {
        let name = self
            .doc
            .palette
            .get(swatch)
            .map_or_else(String::new, |sw| sw.name.clone());
        self.note(format!(
            "{name} is protected. Unprotect it in the Colour view, or turn off Respect Protected Colours (Shift+S)."
        ));
    }

    /// Harmony's Protect Colour, from the Colour view. Undoable, like any
    /// palette change.
    pub fn toggle_protect_swatch(&mut self, id: Id) {
        let mut palette = self.doc.palette.clone();
        let Some(sw) = palette.get_mut(id) else {
            return;
        };
        sw.protected = !sw.protected;
        let name = if sw.protected {
            "Protect colour"
        } else {
            "Unprotect colour"
        };
        self.apply_palette(name, palette, Vec::new());
    }

    pub fn toggle_respect_protected(&mut self) {
        self.respect_protected = !self.respect_protected;
        self.note(if self.respect_protected {
            "Respecting protected colours"
        } else {
            "Protected colours can be painted over"
        });
    }

    /// Recolour a swatch. Every stroke using it changes (E2.3).
    pub fn set_swatch(&mut self, swatch: Id, rgba: [u8; 4]) {
        let before = self.doc.swatch_rgba(swatch);
        if before != rgba {
            self.history.apply_merged(
                &mut self.doc,
                "Edit swatch",
                &format!("swatch-{}", swatch.0),
                Edit::SetSwatch {
                    swatch,
                    before,
                    after: rgba,
                },
            );
        }
    }
}

/// A demo ring of pen points (`demo` and `showcase_ball`).
fn demo_circle(cx: f32, cy: f32, r: f32) -> Vec<Point> {
    (0..=48)
        .map(|i| {
            let t = i as f32 / 48.0 * std::f32::consts::TAU;
            Point {
                x: cx + r * t.cos(),
                y: cy + r * t.sin(),
                pressure: 0.55 + 0.45 * (t * 1.5).sin().abs(),
                width_offset: 0.0,
                pen: Default::default(),
            }
        })
        .collect()
}

/// A demo line through `pts`, with varying pressure.
fn demo_line(pts: &[(f32, f32)]) -> Vec<Point> {
    pts.iter()
        .enumerate()
        .map(|(i, &(x, y))| Point {
            x,
            y,
            pressure: 0.3 + 0.7 * ((i as f32) * 0.9).sin().abs(),
            width_offset: 0.0,
            pen: Default::default(),
        })
        .collect()
}

/// Frames put into or taken out of every layer at once.
#[derive(Clone, Copy, Debug)]
enum Retime {
    Insert { from: u32, count: u32 },
    Remove { from: u32, count: u32 },
}

impl Retime {
    /// Where something on frame `f` goes; `None` when its frame is removed.
    fn frame(self, f: u32) -> Option<u32> {
        match self {
            Self::Insert { from, count } if f >= from => Some(f.saturating_add(count)),
            Self::Remove { from, count } if f >= from + count => Some(f - count),
            Self::Remove { from, .. } if f >= from => None,
            _ => Some(f),
        }
    }

    /// Like [`Self::frame`], but a removed frame becomes the first frame
    /// after the gap, for ranges (bookmarks) that should shrink, not vanish.
    fn squeeze(self, f: u32) -> u32 {
        match self {
            Self::Remove { from, .. } => self.frame(f).unwrap_or(from),
            Self::Insert { .. } => self.frame(f).unwrap_or(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pixel brush stroke across the middle of the stage.
    fn pixel_line(s: &mut Session) -> Stroke {
        let mut st = s.new_demo_stroke(24.0);
        st.texture = Some(symphony_core::stroke::StrokeTexture {
            spacing: 0.1,
            ..Default::default()
        });
        st.points = (0..=20)
            .map(|i| Point {
                x: -200.0 + i as f32 * 20.0,
                y: 0.0,
                pressure: 1.0,
                width_offset: 0.0,
                pen: Default::default(),
            })
            .collect();
        st
    }

    fn camera(s: &Session) -> Vec<u8> {
        symphony_render::render_camera(&s.doc, s.frame, 192, 108, None)
            .unwrap()
            .data()
            .to_vec()
    }

    /// Alpha of the camera picture at the stage centre (where the line is).
    fn centre_alpha(s: &Session) -> u8 {
        let img = camera(s);
        img[((54 * 192 + 96) * 4 + 3) as usize]
    }

    #[test]
    fn wet_paint_and_smear_across_tiles() {
        use symphony_core::stroke::Medium;
        let mut s = Session::new_scene();
        let mut st = pixel_line(&mut s);
        st.texture.as_mut().unwrap().medium = Medium::Smear;
        s.paint_stroke(s.selected, s.frame, st.clone());
        assert_eq!(s.history.undo_len(), 0);
        st.texture.as_mut().unwrap().medium = Medium::Wash;
        s.paint_stroke(s.selected, s.frame, st.clone());
        let washed = paint_alphas(&s);
        assert!(washed.iter().any(|a| *a > 0 && *a < 255));
        s.undo();
        st.texture.as_mut().unwrap().medium = Medium::Bloom;
        s.paint_stroke(s.selected, s.frame, st.clone());
        let before = paint_alphas(&s);
        assert_ne!(washed, before);
        st.texture.as_mut().unwrap().medium = Medium::Smear;
        for p in &mut st.points {
            p.y = p.x;
            p.x = 0.;
        }
        s.paint_stroke(s.selected, s.frame, st);
        let after = paint_alphas(&s);
        assert_ne!(after, before);
        s.undo();
        assert_eq!(paint_alphas(&s), before);
        s.redo();
        assert_eq!(paint_alphas(&s), after);
    }

    #[test]
    fn a_pixel_stroke_paints_pixels_not_a_line() {
        let mut s = Session::new_scene();
        s.doc.settings.bars.on = false;
        let blank = camera(&s);
        let st = pixel_line(&mut s);
        s.paint_stroke(s.selected, s.frame, st);
        let d = s.doc.exposed(s.selected, s.frame).expect("a drawing");
        let drawing = &s.doc.drawings[&d];
        assert!(drawing.strokes.is_empty(), "no vector line");
        assert!(!drawing.paint.is_empty(), "painted tiles");
        assert_ne!(camera(&s), blank, "the paint shows");
        s.undo();
        let empty = s
            .doc
            .exposed(s.selected, s.frame)
            .is_none_or(|d| s.doc.drawings[&d].paint.is_empty());
        assert!(empty, "one undo step");
    }

    /// Every pixel of the drawing's paint tiles, as alpha.
    fn paint_alphas(s: &Session) -> Vec<u8> {
        let d = s.doc.exposed(s.selected, s.frame).expect("a drawing");
        s.doc.drawings[&d]
            .paint
            .iter()
            .filter_map(|t| symphony_render::paint::tile_pixels(&s.doc, Some(t)))
            .flat_map(|p| p.data().chunks(4).map(|c| c[3]).collect::<Vec<_>>())
            .collect()
    }

    #[test]
    fn pixel_art_lays_whole_hard_edged_pixels() {
        let mut s = Session::new_scene();
        s.doc.settings.pixel_art.on = true;
        s.doc.settings.pixel_art.size = 8;
        let mut st = pixel_line(&mut s);
        // A thin diagonal line.
        st.min_width = 1.0;
        st.max_width = 1.0;
        for (i, p) in st.points.iter_mut().enumerate() {
            p.y = i as f32 * 7.0;
        }
        s.paint_stroke(s.selected, s.frame, st);
        let alphas = paint_alphas(&s);
        let painted = alphas.iter().filter(|&&a| a > 0).count();
        assert!(painted > 0);
        assert!(alphas.iter().all(|&a| a == 0 || a == 255), "no soft edges");
        // Whole cells: 8 stage pixels are 16 tile pixels a side.
        let side = (8.0 * symphony_render::paint::SCALE) as usize;
        assert_eq!(painted % (side * side), 0, "{painted} isn't whole cells");
        // The eraser clears whole cells too.
        let d = s.doc.exposed(s.selected, s.frame).unwrap();
        s.erase(d, &[([0.0, 70.0], 3.0)]);
        s.end_gesture();
        let alphas = paint_alphas(&s);
        assert!(alphas.iter().all(|&a| a == 0 || a == 255));
        let left = alphas.iter().filter(|&&a| a > 0).count();
        assert!(left < painted && left % (side * side) == 0);
    }

    #[test]
    fn the_eraser_clears_painted_pixels_in_one_step() {
        let mut s = Session::new_scene();
        let st = pixel_line(&mut s);
        s.paint_stroke(s.selected, s.frame, st);
        let d = s.doc.exposed(s.selected, s.frame).unwrap();
        let painted = s.doc.drawings[&d].paint.clone();
        let before = camera(&s);
        for x in [-60.0, -30.0, 0.0, 30.0, 60.0] {
            s.erase(d, &[([x, 0.0], 40.0)]);
        }
        s.end_gesture();
        assert_ne!(camera(&s), before, "erased");
        assert_ne!(s.doc.drawings[&d].paint, painted);
        s.undo();
        assert_eq!(s.doc.drawings[&d].paint, painted, "one undo step");
    }

    #[test]
    fn painted_pixels_save_and_open_with_the_project() {
        let mut s = Session::new_scene();
        let mut st = pixel_line(&mut s);
        st.texture.as_mut().unwrap().medium = symphony_core::stroke::Medium::Wash;
        s.paint_stroke(s.selected, s.frame, st);
        let before = camera(&s);
        assert!(centre_alpha(&s) > 0);
        symphony_render::paint::flush();
        let dir = std::env::temp_dir().join(format!("symphony-paint-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.join("Paint.symphony");
        symphony_io::save(&s.doc, &project).unwrap();
        assert!(project.join("media").is_dir(), "tiles copied in");
        let back = symphony_io::open(&project).unwrap();
        let mut reopened = Session::new_scene();
        reopened.doc = back;
        reopened.frame = s.frame;
        reopened.selected = s.selected;
        assert_eq!(camera(&reopened), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restyling_preserves_the_selected_path_and_palette_link() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        s.select_all();
        let before = s.stylable_strokes().next().unwrap().clone();
        s.style_selected_strokes(|stroke| {
            stroke.max_width *= 2.0;
            stroke.tips.start = symphony_core::stroke::Tip::Flat;
        });
        let after = s.stylable_strokes().next().unwrap();
        assert_eq!(after.points, before.points);
        assert_eq!(after.swatch, before.swatch);
        assert_eq!(after.max_width, before.max_width * 2.0);
        assert_eq!(after.tips.start, symphony_core::stroke::Tip::Flat);
        s.undo();
        assert_eq!(s.stylable_strokes().next(), Some(&before));
    }

    #[test]
    fn camera_facing_strokes_render_when_the_plane_is_edge_on() {
        for texture in [None, Some(symphony_core::stroke::StrokeTexture::default())] {
            let mut s = Session::new_scene();
            s.doc.settings.width = 240;
            s.doc.settings.height = 240;
            square_drawing(&mut s);
            let drawing = s.doc.exposed(0, 1).unwrap();
            let stroke = &mut s.doc.drawings.get_mut(&drawing).unwrap().strokes[0];
            stroke.texture = texture;
            stroke.max_width = 8.0;
            s.set_selected_peg_tilt(true, [0.0, 90.0]);
            s.end_gesture();
            let edge_on = symphony_render::render_frame(&s.doc, 1, 240, 240).unwrap();
            s.set_selected_peg_face_camera(true);
            let facing = symphony_render::render_frame(&s.doc, 1, 240, 240).unwrap();
            assert_ne!(edge_on, facing);
            s.undo();
            assert_eq!(
                symphony_render::render_frame(&s.doc, 1, 240, 240).unwrap(),
                edge_on
            );
        }
    }

    #[test]
    fn bookmarks_follow_scene_frame_insertions_and_undo() {
        let mut s = Session::new_scene();
        s.save_bookmark(symphony_core::doc::Bookmark {
            id: Id(0),
            name: "Beat".into(),
            start: 2,
            end: 8,
            colour: None,
            notes: "Hold".into(),
        });
        let original = s.doc.bookmarks[0].clone();
        s.frame = 4;
        s.insert_inbetweens(3);
        assert_eq!((s.doc.bookmarks[0].start, s.doc.bookmarks[0].end), (2, 11));
        s.undo();
        assert_eq!(s.doc.bookmarks.as_slice(), std::slice::from_ref(&original));
        s.remove_bookmark(original.id);
        assert!(s.doc.bookmarks.is_empty());
        s.undo();
        assert_eq!(s.doc.bookmarks, [original]);
    }

    #[test]
    fn thinning_keeps_the_path_and_undoes_as_one_gesture() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let drawing = s.doc.exposed(0, 1).unwrap();
        let before = s.doc.drawings[&drawing].strokes[0].clone();
        let point = before.points[0];
        for _ in 0..2 {
            s.line_sculpt(drawing, [point.x, point.y], 12.0, LineSculpt::Thin, 0.2);
        }
        s.line_edit_finish(drawing, 0.0);
        let after = &s.doc.drawings[&drawing].strokes[0];
        assert_eq!(after.points[0].pressure, point.pressure);
        assert!(after.point_width(&after.points[0]) < before.min_width);
        assert_eq!(after.min_width, before.min_width);
        assert_eq!(after.max_width, before.max_width);
        assert!(before
            .points
            .iter()
            .zip(&after.points)
            .all(|(a, b)| (a.x, a.y) == (b.x, b.y)));
        let edited = after.clone();
        let reopened: Stroke =
            serde_json::from_slice(&serde_json::to_vec(&edited).unwrap()).unwrap();
        assert_eq!(reopened, edited);
        s.undo();
        assert_eq!(s.doc.drawings[&drawing].strokes[0], before);
        s.redo();
        assert_eq!(s.doc.drawings[&drawing].strokes[0], edited);
        s.undo();

        s.line_sculpt(drawing, [point.x, point.y], 12.0, LineSculpt::Thicken, 1.0);
        let thickened = &s.doc.drawings[&drawing].strokes[0];
        assert!(thickened.point_width(&thickened.points[0]) > before.max_width);
        assert_eq!(thickened.points[0].pressure, point.pressure);
    }

    #[test]
    fn cutter_outline_points_remain_editable() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let id = s.doc.exposed(0, 1).unwrap();
        s.validate_selection();
        s.cut_area(
            id,
            vec![[50.0, 9.0], [70.0, 9.0], [70.0, 9.9], [50.0, 9.9]],
            false,
            false,
        );
        let fragment = s.selected_strokes()[0].clone();
        let point = fragment.shape[0][0];
        s.line_select(id, point, 0.01);
        assert!(s.line_points.contains(&(fragment.id, 0)));
        s.line_move_selected(id, [2.0, 3.0]);
        s.line_edit_finish(id, 0.0);
        assert_eq!(
            s.selected_strokes()[0].shape[0][0],
            [point[0] + 2.0, point[1] + 3.0]
        );
        s.undo();
        assert!(s.doc.drawings[&id].strokes.contains(&fragment));
    }

    #[test]
    fn onion_alignment_changes_only_the_ghost_transform() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let before = symphony_render::render_frame(&s.doc, 1, 160, 90).unwrap();
        s.onion.alignment[0] = OnionAlignment {
            offset: [40.0, -8.0],
            rotation: 90.0,
            scale: 2.0,
        };
        let (x, y) = s.onion.alignment[0].transform().apply(4.0, 0.0);
        assert!((x - 40.0).abs() < 1e-4 && y.abs() < 1e-4);
        assert_eq!(s.onion.alignment[1].transform(), Affine::IDENTITY);
        let after = symphony_render::render_frame(&s.doc, 1, 160, 90).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn cutter_splits_line_and_fill_selects_inside_and_undoes_together() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        s.validate_selection();
        let id = s.doc.exposed(0, 1).unwrap();
        let before = s.doc.drawings[&id].clone();
        let trace = vec![[50.0, 0.0], [100.0, 0.0], [100.0, 100.0], [50.0, 100.0]];
        s.cut_area(id, trace.clone(), false, false);
        assert_eq!(s.selection_cut_outline(), Some(trace.as_slice()));
        assert_eq!(s.doc.drawings[&id].strokes.len(), 2);
        assert_eq!(s.doc.drawings[&id].fills.len(), 2);
        assert_eq!(s.selected_strokes().len(), 1);
        assert!(s.selected_strokes()[0].shape.is_empty());
        assert!(s.selected_strokes()[0].points.len() > 1);
        assert!(s.selected_fills()[0].contains(65.0, 50.0));
        assert!(!s.selected_fills()[0].contains(35.0, 50.0));
        s.transform_selection(Affine::translate(4.0, 7.0), "Move selection");
        assert_eq!(s.selection_cut_outline().unwrap()[0], [54.0, 7.0]);
        s.undo();
        s.undo();
        assert_eq!(s.doc.drawings[&id], before);
    }

    #[test]
    fn text_can_be_rewritten_after_move_and_restored_by_undo() {
        let mut s = Session::new_scene();
        s.text_style.family = "Space Grotesk".into();
        assert!(s.add_text(0, 1, [10.0, 20.0], "Original") > 0);
        let drawing = s.doc.exposed(0, 1).unwrap();
        let original = s.doc.drawings[&drawing].text[0].clone();
        s.selection = Selection {
            drawing: Some(drawing),
            strokes: original.glyphs.clone(),
            ..Selection::default()
        };
        s.transform_selection(Affine::translate(60.0, 2.0), "Move text");
        let moved = s.doc.drawings[&drawing].text[0].clone();
        assert_eq!(moved.transform.tx, 70.0);
        assert!(s.write_text(0, 1, moved.transform, "Revised", Some(moved.id)) > 0);
        let edited = &s.doc.drawings[&drawing].text[0];
        assert_eq!(edited.text, "Revised");
        assert_eq!(edited.id, original.id);
        assert_eq!(edited.transform, moved.transform);
        s.undo();
        assert_eq!(s.doc.drawings[&drawing].text, [moved]);
    }

    #[test]
    fn paint_follows_moved_lines_and_undo_restores_the_fill() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        let drawing = s.doc.exposed(0, 1).unwrap();
        let before = s.doc.drawings[&drawing].fills[0].clone();
        assert!(before.linked.is_some());
        let strokes = s.doc.drawings[&drawing]
            .strokes
            .iter()
            .map(|stroke| stroke.id)
            .collect();
        s.selection = Selection {
            drawing: Some(drawing),
            strokes,
            ..Selection::default()
        };
        s.transform_selection(Affine::translate(100.0, 0.0), "Move lines");
        let moved = &s.doc.drawings[&drawing].fills[0];
        assert!(moved.contains(150.0, 50.0) && !moved.contains(50.0, 50.0));
        s.undo();
        assert_eq!(s.doc.drawings[&drawing].fills[0], before);
    }

    #[test]
    fn linked_fill_is_refitted_to_reshaped_points() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        let drawing = s.doc.exposed(0, 1).unwrap();
        let before = s.doc.drawings[&drawing].fills[0].clone();
        s.line_select(drawing, [90.0, 10.0], 3.0);
        s.line_select(drawing, [90.0, 90.0], 3.0);
        s.line_move_selected(drawing, [30.0, 0.0]);
        s.line_edit_finish(drawing, 0.0);
        assert!(s.doc.drawings[&drawing].fills[0].contains(105.0, 50.0));
        s.undo();
        assert_eq!(s.doc.drawings[&drawing].fills[0], before);
        assert_eq!(s.doc.drawings[&drawing].strokes[0].points[1].x, 90.0);
    }

    #[test]
    fn moving_a_layer_restacks_it_and_undoes_in_one_step() {
        let mut s = Session::new_scene();
        s.add_layer();
        s.add_layer();
        let names = |s: &Session| {
            (0..s.layer_count())
                .map(|i| s.layer_name(i).to_owned())
                .collect::<Vec<_>>()
        };
        let before = names(&s);
        let bottom = s.doc.layers[2];
        s.move_layer(2, 0);
        let after = names(&s);
        assert_eq!(after[0], before[2]);
        assert_eq!(&after[1..], &before[..2]);
        // The Composite stacks in the same order (port 0 is in front).
        assert_eq!(s.doc.graph.input(s.doc.composite, 0), Some(bottom.node));
        // Xsheet columns follow the layer order.
        assert_eq!(s.doc.xsheet.columns[0].id, bottom.column);
        assert_eq!(s.selected, 0, "the selection follows");
        s.undo();
        assert_eq!(names(&s), before);
        assert_eq!(s.doc.graph.input(s.doc.composite, 2), Some(bottom.node));
    }

    #[test]
    fn cloned_exposure_shares_artwork_and_paste_copies_to_another_layer() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let original = s.doc.exposed(0, 1).unwrap();
        s.copy_exposed_drawing();
        s.insert_exposure(InsertExposure::Clone);
        assert_eq!(s.doc.exposed(0, 2), Some(original));
        let stroke = line(&mut s, 0.0, 10.0);
        s.commit_stroke(0, 2, stroke);
        assert_eq!(s.doc.drawings[&original].strokes.len(), 2);
        s.add_layer();
        s.paste_drawing();
        let pasted = s.doc.exposed(s.selected, 2).unwrap();
        assert_ne!(pasted, original);
        assert_eq!(s.doc.drawings[&pasted].strokes.len(), 1);
        assert_ne!(
            s.doc.drawings[&pasted].strokes[0].id,
            s.doc.drawings[&original].strokes[0].id
        );
        s.undo();
        assert_eq!(s.doc.exposed(s.selected, 2), None);
        assert_eq!(s.doc.exposed(1, 2), Some(original));
    }

    #[test]
    fn timeline_duplicate_and_reuse_have_different_drawing_identity() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let original = s.doc.exposed(0, 1).unwrap();
        let original_stroke = s.doc.drawings[&original].strokes[0].id;
        s.insert_exposure(InsertExposure::Duplicate);
        let copy = s.doc.exposed(0, 2).unwrap();
        assert_ne!(original, copy);
        assert_ne!(s.doc.drawings[&copy].strokes[0].id, original_stroke);
        assert_eq!(
            s.doc.drawings[&copy].strokes[0].points,
            s.doc.drawings[&original].strokes[0].points
        );
        s.insert_exposure(InsertExposure::Reuse(original));
        assert_eq!(s.doc.exposed(0, 3), Some(original));
        s.undo();
        assert_eq!(s.doc.exposed(0, 3), None);
        s.undo();
        assert_eq!(s.doc.exposed(0, 2), None);
        assert!(!s.doc.drawings.contains_key(&copy));
    }

    #[test]
    fn inserting_at_the_scene_end_extends_the_scene_and_undo_restores_length() {
        let mut s = Session::new_scene();
        let end = s.length();
        s.frame = end;
        s.insert_exposure(InsertExposure::New);
        assert_eq!(s.frame, end + 1);
        assert_eq!(s.length(), end + 1);
        assert!(s.doc.exposed(0, end + 1).is_some());
        s.undo();
        assert_eq!(s.frame, end);
        assert_eq!(s.length(), end);
        assert_eq!(s.doc.exposed(0, end + 1), None);
    }

    #[test]
    fn selected_upstream_peg_moves_the_layer_without_editing_artwork() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let layer = s.doc.layers[0];
        let drawing = s.doc.exposed(0, s.frame).unwrap();
        let strokes = s.doc.drawings[&drawing].strokes.clone();
        let upstream = s.doc.graph.add("Rig", NodeKind::Peg(PegParams::default()));
        s.doc.graph.connect(upstream, layer.peg, 0);
        s.select_graph_node(upstream, true);
        s.adjust_peg(0, |peg| peg.x += 24.0);
        assert_eq!(
            s.doc.graph.world_transform(layer.node, s.frame).unwrap().tx,
            24.0
        );
        assert_eq!(s.doc.drawings[&drawing].strokes, strokes);
        assert_eq!(s.selected_node, Some(upstream));
        assert_eq!(s.reveal_node_track, Some(upstream));
    }

    /// Two keys on the first layer: a line at frame 1, the same line moved
    /// 40 right at frame 9.
    fn two_keys() -> Session {
        let mut s = Session::new_scene();
        let layer = s.doc.layers[0];
        let swatch = s.doc.palette.swatches[0].id;
        let key = |s: &mut Session, dx: f32| {
            let mut d = s.doc.make_drawing(layer.column);
            d.strokes.push(Stroke {
                id: s.doc.ids.fresh(),
                kind: StrokeKind::Brush,
                art: ArtLayer::default(),
                swatch,
                min_width: 2.0,
                max_width: 4.0,
                points: [[-20.0 + dx, 0.0], [20.0 + dx, 0.0]]
                    .iter()
                    .map(|&[x, y]| Point {
                        x,
                        y,
                        pressure: 1.0,
                        width_offset: 0.0,
                        pen: Default::default(),
                    })
                    .collect(),
                tips: Tips::default(),
                texture: None,
                shape: Vec::new(),
            });
            let id = d.id;
            s.doc.drawings.insert(id, d);
            id
        };
        let a = key(&mut s, 0.0);
        let b = key(&mut s, 40.0);
        let col = s.doc.xsheet.column_mut(layer.column).unwrap();
        for f in 1..=8 {
            col.set(f, Some(a));
        }
        col.set(9, Some(b));
        s.selected = 0;
        s.frame = 1;
        s
    }

    #[test]
    fn fragmented_key_survives_undo_redo_and_project_reopen() {
        let mut s = two_keys();
        let a = s.doc.exposed(0, 1).unwrap();
        let strokes = &mut s.doc.drawings.get_mut(&a).unwrap().strokes;
        let mut right = strokes[0].clone();
        right.id = s.doc.ids.fresh();
        strokes[0].points[1].x = -0.5;
        right.points[0].x = 0.5;
        right.points.reverse();
        strokes.push(right);
        let original = strokes.clone();
        s.make_inbetweens(2).unwrap();
        assert!(s.doc.tweens[0].pairs[0].is_chain());
        let mid = s.doc.exposed(0, 5).unwrap();
        assert_eq!(s.doc.drawings[&mid].strokes.len(), 1);
        s.undo();
        assert_eq!(s.doc.exposed(0, 5), Some(a));
        s.redo();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("marks.symphony");
        symphony_io::save(&s.doc, &path).unwrap();
        s.doc = symphony_io::open(&path).unwrap();
        assert!(s.doc.tweens[0].pairs[0].is_chain());
        s.frame = 5;
        assert_eq!(s.update_inbetweens(), Ok(0));
        assert_eq!(s.doc.drawings[&a].strokes, original);
        assert_eq!(s.doc.drawings[&mid].strokes.len(), 1);
    }

    #[test]
    fn in_betweens_on_twos_fill_the_gap_and_undo_in_one_step() {
        let mut s = two_keys();
        let a = s.doc.exposed(0, 1).unwrap();
        s.make_inbetweens(2).unwrap();
        let at = |s: &Session, f: u32| s.doc.exposed(0, f);
        // Frames 1-2 the key, then a new drawing every two frames.
        assert_eq!(at(&s, 2), Some(a));
        assert_ne!(at(&s, 3), Some(a));
        assert_eq!(at(&s, 3), at(&s, 4));
        assert_ne!(at(&s, 5), at(&s, 3));
        // Frame 5 is halfway: the line has moved 20.
        let middle = &s.doc.drawings[&at(&s, 5).unwrap()];
        assert!((middle.strokes[0].points[0].x - 0.0).abs() < 1e-3);
        assert_eq!(s.doc.tweens.len(), 1);
        s.history.undo(&mut s.doc);
        assert!(s.doc.tweens.is_empty());
        assert!((2..=8).all(|f| at(&s, f) == Some(a)));
    }

    /// Keys with empty frames between them: frame 1 and frame 9, then a
    /// third key on frame 17 (B moved on another 40).
    fn sparse_keys() -> (Session, [Id; 3]) {
        let mut s = two_keys();
        let (a, b) = (s.doc.exposed(0, 1).unwrap(), s.doc.exposed(0, 9).unwrap());
        let mut c = s.doc.drawings[&b].clone();
        c.id = s.doc.ids.fresh();
        for p in &mut c.strokes[0].points {
            p.x += 40.0;
        }
        let c_id = c.id;
        s.doc.drawings.insert(c_id, c);
        let column = s.doc.layers[0].column;
        let col = s.doc.xsheet.column_mut(column).unwrap();
        for f in 2..=8 {
            col.set(f, None);
        }
        col.set(17, Some(c_id));
        (s, [a, b, c_id])
    }

    /// The first key needn't be held up to the next: from an empty frame
    /// between them, the in-betweens fill the gap, and undo empties it.
    #[test]
    fn in_betweens_fill_empty_frames_between_keys() {
        let (mut s, [a, b, _]) = sparse_keys();
        s.frame = 5;
        s.make_inbetweens(2).unwrap();
        let at = |s: &Session, f: u32| s.doc.exposed(0, f);
        assert_eq!(at(&s, 2), Some(a));
        assert!((3..=8).all(|f| at(&s, f).is_some_and(|d| d != a && d != b)));
        assert_eq!(at(&s, 3), at(&s, 4));
        assert_eq!(at(&s, 9), Some(b));
        s.undo();
        assert!((2..=8).all(|f| at(&s, f).is_none()));
    }

    /// Chosen cells over three keys: both gaps get in-betweens, in one
    /// undo step; a single chosen frame in a gap does just that gap.
    #[test]
    fn chosen_cells_get_in_betweens_in_every_gap() {
        let (mut s, [_, b, c]) = sparse_keys();
        assert_eq!(s.make_inbetweens_in(&[0], (1, 17), 2), Ok(2));
        assert_eq!(s.doc.tweens.len(), 2);
        // On twos the key holds its second frame, then the in-betweens.
        assert_eq!(s.doc.exposed(0, 10), Some(b));
        assert!((11..=16).all(|f| s.doc.exposed(0, f).is_some_and(|d| d != b && d != c)));
        assert!(
            s.make_inbetweens_in(&[0], (1, 17), 2).is_err(),
            "already made"
        );
        s.undo();
        assert!(s.doc.tweens.is_empty());
        assert_eq!(s.make_inbetweens_in(&[0], (12, 12), 1), Ok(1));
        assert_eq!(s.doc.tweens[0].from_frame, 9);
    }

    #[test]
    fn update_redraws_in_betweens_but_leaves_ones_changed_by_hand() {
        let mut s = two_keys();
        s.make_inbetweens(2).unwrap();
        let (third, fifth) = (s.doc.exposed(0, 3).unwrap(), s.doc.exposed(0, 5).unwrap());
        // Hand-change frame 5; then move key B further.
        s.doc.drawings.get_mut(&fifth).unwrap().strokes[0].points[0].y = 99.0;
        let b = s.doc.exposed(0, 9).unwrap();
        for p in &mut s.doc.drawings.get_mut(&b).unwrap().strokes[0].points {
            p.x += 40.0;
        }
        s.frame = 4;
        assert_eq!(s.update_inbetweens(), Ok(1));
        // Frame 3 (a quarter of the way) follows the new key: 20 instead of 10.
        let x = s.doc.drawings[&third].strokes[0].points[0].x;
        assert!((x - 0.0).abs() < 1e-3, "{x}");
        assert_eq!(s.doc.drawings[&fifth].strokes[0].points[0].y, 99.0);
    }

    /// Flipping a pair in the match editor redraws the in-betweens in
    /// the same undo step; with changes waiting for Apply, only the pair
    /// changes until Update.
    #[test]
    fn a_fixed_match_redraws_the_in_betweens_in_one_undo_step() {
        let mut s = two_keys();
        s.make_inbetweens(2).unwrap();
        s.frame = 4;
        s.open_matches().unwrap();
        let fifth = s.doc.exposed(0, 5).unwrap();
        let start = |s: &Session| s.doc.drawings[&fifth].strokes[0].points[0].x;
        assert!(start(&s).abs() < 1e-3);
        let flip = |a: &_, b: &_, p: &[_]| symphony_core::tween::flip(a, b, p, 0);
        s.retween(0, "Flip line direction", true, flip).unwrap();
        // Halfway from A's start (-20) to B's far end (60).
        assert!((start(&s) - 20.0).abs() < 1e-3, "{}", start(&s));
        s.undo();
        assert!(start(&s).abs() < 1e-3);
        assert!(!s.doc.tweens[0].pairs[0].reversed);
        // Waiting for Apply: the pair turns, the drawing waits for Update.
        s.retween(0, "Flip line direction", false, flip).unwrap();
        assert!(s.doc.tweens[0].pairs[0].reversed && start(&s).abs() < 1e-3);
        s.update_inbetweens().unwrap();
        assert!((start(&s) - 20.0).abs() < 1e-3, "pinned flip kept");
    }

    #[test]
    fn removing_frames_inside_in_betweens_keeps_them_in_step() {
        let mut s = two_keys();
        s.make_inbetweens(2).unwrap();
        s.frame = 3;
        s.remove_frames(2);
        let tween = &s.doc.tweens[0];
        assert_eq!((tween.from_frame, tween.to_frame), (1, 7));
        let frames: Vec<u32> = tween.made.iter().map(|m| m.frame).collect();
        assert_eq!(frames, [3, 5]);
    }

    #[test]
    fn assist_keeps_hand_adjusted_width_and_exposure_after_reopen() {
        let mut s = two_keys();
        s.make_inbetweens(2).unwrap();
        let id = s.doc.exposed(0, 5).unwrap();
        s.doc.drawings.get_mut(&id).unwrap().strokes[0].points[0].width_offset = 4.;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("motion.symphony");
        symphony_io::save(&s.doc, &path).unwrap();
        s.doc = symphony_io::open(&path).unwrap();
        s.frame = 4;
        assert_eq!(s.update_inbetweens(), Ok(1));
        let seventh = s.doc.exposed(0, 7);
        s.remove_inbetweens().unwrap();
        assert_eq!(s.doc.exposed(0, 3), s.doc.exposed(0, 1));
        assert!((5..=8).all(|f| s.doc.exposed(0, f) == Some(id)));
        s.undo();
        assert_eq!(s.doc.exposed(0, 7), seventh);
        s.redo();
        assert_eq!(s.doc.exposed(0, 7), Some(id));
        assert_eq!(s.make_inbetweens_in(&[0], (1, 9), 2), Ok(2));
        assert_eq!(s.doc.exposed(0, 5), Some(id));
        assert_eq!(s.doc.drawings[&id].strokes[0].points[0].width_offset, 4.);
    }

    #[test]
    fn legacy_assist_updates_and_adds_style_protection() {
        let mut s = two_keys();
        s.make_inbetweens(2).unwrap();
        for m in &mut s.doc.tweens[0].made {
            m.style_print = None;
        }
        let old = serde_json::to_string(&s.doc.tweens).unwrap();
        assert!(!old.contains("style_print"));
        s.doc.tweens = serde_json::from_str(&old).unwrap();
        s.frame = 3;
        assert_eq!(s.update_inbetweens(), Ok(0));
        assert!(s.doc.tweens[0].made.iter().all(|m| m.style_print.is_some()));
    }

    #[test]
    fn removing_in_betweens_holds_the_key_again() {
        let mut s = two_keys();
        let a = s.doc.exposed(0, 1).unwrap();
        s.make_inbetweens(1).unwrap();
        assert!(s.make_inbetweens(1).is_err(), "already made");
        s.frame = 6;
        s.remove_inbetweens().unwrap();
        assert!((1..=8).all(|f| s.doc.exposed(0, f) == Some(a)));
        assert!(s.doc.tweens.is_empty());
    }

    #[test]
    fn inserted_inbetweens_hold_exposures_and_move_keys_at_any_rate() {
        let mut s = Session::new_scene();
        let first = line(&mut s, 0.0, 10.0);
        let second = line(&mut s, 10.0, 20.0);
        s.commit_stroke(0, 1, first);
        s.commit_stroke(0, 2, second);
        let a = s.doc.exposed(0, 1).unwrap();
        let b = s.doc.exposed(0, 2).unwrap();
        let mut peg = s.doc.peg(0).unwrap().clone();
        peg.x.set_key(1, 0.0);
        peg.x.set_key(2, 20.0);
        s.set_peg(0, peg);
        s.set_frame_rate(12.0);
        s.insert_inbetweens(3);
        assert_eq!(s.doc.settings.fps, 12.0);
        assert_eq!(s.length(), 51);
        assert_eq!(s.frame, 2);
        assert_eq!(s.doc.exposed(0, 4), Some(a));
        assert_eq!(s.doc.exposed(0, 5), Some(b));
        assert_eq!(s.doc.peg(0).unwrap().x.at(3), 10.0);
        s.undo();
        assert_eq!(s.length(), 48);
        assert_eq!(s.doc.exposed(0, 2), Some(b));
        assert_eq!(s.doc.peg(0).unwrap().x.at(2), 20.0);
        s.undo();
        assert_eq!(s.doc.settings.fps, 24.0);
    }

    /// Remove Frame From Scene is Insert In-between Frame backwards: an
    /// empty gap closes on every layer, and keys, bookmarks and the scene
    /// length follow, in one undo step.
    #[test]
    fn removed_frames_close_a_gap_on_every_layer() {
        let mut s = Session::new_scene();
        let first = line(&mut s, 0.0, 10.0);
        let second = line(&mut s, 10.0, 20.0);
        s.commit_stroke(0, 1, first);
        s.commit_stroke(0, 2, second);
        let (a, b) = (s.doc.exposed(0, 1).unwrap(), s.doc.exposed(0, 2).unwrap());
        let mut peg = s.doc.peg(0).unwrap().clone();
        peg.x.set_key(1, 0.0);
        peg.x.set_key(2, 20.0);
        s.set_peg(0, peg);
        s.save_bookmark(symphony_core::doc::Bookmark {
            id: Id(0),
            name: "Hit".into(),
            start: 2,
            end: 2,
            colour: None,
            notes: String::new(),
        });
        s.frame = 1;
        s.insert_inbetweens(3);
        s.clear_cells(&[0], (2, 4));
        assert_eq!(s.doc.exposed(0, 5), Some(b));
        s.frame = 2;
        s.remove_frames(3);
        assert_eq!(s.length(), 48);
        assert_eq!(s.doc.exposed(0, 1), Some(a));
        assert_eq!(s.doc.exposed(0, 2), Some(b));
        assert_eq!(s.doc.peg(0).unwrap().x.at(2), 20.0);
        assert_eq!(s.doc.bookmarks[0].start, 2);
        s.undo();
        assert_eq!(s.length(), 51);
        assert_eq!(s.doc.exposed(0, 5), Some(b));
        assert_eq!(s.doc.peg(0).unwrap().x.at(5), 20.0);
    }

    /// A Smart Chart retimes with the drawings: in-betweens inserted
    /// inside it push its later points out, in the same undo step.
    #[test]
    fn inserted_inbetweens_retime_smart_charts() {
        let mut s = Session::new_scene();
        let mut nodes = crate::views::node::NodeViewState::default();
        crate::views::node::add_from_search(&mut s, &mut nodes, crate::views::node::smart_chart());
        let id = s.selected_node.unwrap();
        s.frame = 1;
        crate::views::chart_edit::place(&mut s, id, [0.0, 0.0]);
        s.frame = 9;
        crate::views::chart_edit::place(&mut s, id, [90.0, 0.0]);
        let frames = |s: &Session| match &s.doc.graph.node(id).unwrap().kind {
            NodeKind::Chart(c) => c.points.iter().map(|p| p.frame).collect::<Vec<_>>(),
            _ => unreachable!(),
        };
        s.frame = 4;
        s.insert_inbetweens(2);
        assert_eq!(frames(&s), vec![1, 11]);
        s.undo();
        assert_eq!(frames(&s), vec![1, 9]);
    }

    /// Search's "Follow Smart Chart" hooks the selected chart to the
    /// layer's peg: the layer then moves along it, and one undo unhooks it.
    #[test]
    fn a_layer_follows_a_smart_chart_from_search() {
        let mut s = Session::new_scene();
        let mut nodes = crate::views::node::NodeViewState::default();
        crate::views::node::add_from_search(&mut s, &mut nodes, crate::views::node::smart_chart());
        let id = s.selected_node.unwrap();
        s.frame = 1;
        crate::views::chart_edit::place(&mut s, id, [0.0, 0.0]);
        s.frame = 9;
        crate::views::chart_edit::place(&mut s, id, [80.0, 0.0]);
        let node = s.doc.layers[s.selected].node;
        let at = |s: &Session, frame| s.doc.graph.world_transform(node, frame).unwrap().tx;
        assert_eq!(at(&s, 9), 0.0);
        s.follow_chart();
        assert_eq!(s.layer_chart(s.selected), Some(id));
        assert_eq!(at(&s, 1), 0.0);
        assert!((at(&s, 9) - 80.0).abs() < 1e-3);
        s.undo();
        assert_eq!(s.layer_chart(s.selected), None);
        assert_eq!(at(&s, 9), 0.0);
    }

    /// Copy and paste repeat a pose: the point on frame 1 pasted on
    /// frame 17 closes a cycle; with no point on the frame, Copy takes
    /// where the chart is. Delete removes the frame's point.
    #[test]
    fn chart_points_copy_paste_and_delete() {
        let mut s = Session::new_scene();
        let mut nodes = crate::views::node::NodeViewState::default();
        crate::views::node::add_from_search(&mut s, &mut nodes, crate::views::node::smart_chart());
        let id = s.selected_node.unwrap();
        assert_eq!(s.edited_chart(), Some(id));
        s.frame = 1;
        crate::views::chart_edit::place(&mut s, id, [10.0, 20.0]);
        s.frame = 9;
        crate::views::chart_edit::place(&mut s, id, [90.0, 20.0]);
        let points = |s: &Session| match &s.doc.graph.node(id).unwrap().kind {
            NodeKind::Chart(c) => c
                .points
                .iter()
                .map(|p| (p.frame, p.pos))
                .collect::<Vec<_>>(),
            _ => unreachable!(),
        };
        s.frame = 1;
        assert!(s.copy_chart_point());
        s.frame = 17;
        assert!(s.paste_chart_point());
        assert_eq!(points(&s)[2], (17, [10.0, 20.0]));
        // Between points: Copy takes where the chart is now.
        s.frame = 5;
        s.copy_chart_point();
        let copied = s
            .chart_clipboard
            .as_ref()
            .map(|p| (p.frame, p.pos))
            .unwrap();
        assert_eq!(copied.0, 5);
        assert!((copied.1[1] - 20.0).abs() < 1.0 && (copied.1[0] - 50.0).abs() < 5.0);
        s.frame = 9;
        assert!(s.delete_chart_point());
        assert_eq!(points(&s).len(), 2);
        s.undo();
        assert_eq!(points(&s).len(), 3);
        // Not editing a chart: the usual Copy.
        s.tool = Tool::Brush;
        assert!(!s.copy_chart_point());
    }

    /// The chart keys: Shift+B makes a breakdown and back, Shift+H holds,
    /// [ and ] move the chart in time, arrows nudge (one undo step for a
    /// run of nudges), and charts hide and show together.
    #[test]
    fn chart_shortcuts_act_on_the_edited_chart() {
        use symphony_core::chart::Role;
        let mut s = Session::new_scene();
        let mut nodes = crate::views::node::NodeViewState::default();
        crate::views::node::add_from_search(&mut s, &mut nodes, crate::views::node::smart_chart());
        let id = s.selected_node.unwrap();
        for (f, x) in [(1, 0.0), (5, 40.0), (9, 80.0)] {
            s.frame = f;
            crate::views::chart_edit::place(&mut s, id, [x, 0.0]);
        }
        let chart = |s: &Session| match &s.doc.graph.node(id).unwrap().kind {
            NodeKind::Chart(c) => (**c).clone(),
            _ => unreachable!(),
        };
        s.frame = 5;
        // Placed past the end at the time, frame 5 started as a key.
        s.chart_toggle_role();
        assert_eq!(chart(&s).point_on(5).unwrap().role, Role::Breakdown);
        s.chart_toggle_role();
        assert_eq!(chart(&s).point_on(5).unwrap().role, Role::Key);
        s.chart_toggle_hold();
        assert!(chart(&s).point_on(5).unwrap().timing.hold);
        let before = s.history.undo_len();
        for _ in 0..3 {
            s.chart_nudge([0.0, 10.0]);
        }
        assert_eq!(chart(&s).point_on(5).unwrap().pos, [40.0, 30.0]);
        assert_eq!(
            s.history.undo_len(),
            before + 1,
            "a run of nudges is one step"
        );
        s.end_gesture();
        s.chart_shift(2);
        assert_eq!(
            chart(&s).points.iter().map(|p| p.frame).collect::<Vec<_>>(),
            vec![3, 7, 11]
        );
        s.toggle_charts_visible();
        assert!(!chart(&s).visible);
        s.toggle_charts_visible();
        assert!(chart(&s).visible);
    }

    /// Under a parent that moves and turns, the chart is drawn where its
    /// follower's artwork really goes: on every frame, the chart's position
    /// in its drawn space is where the artwork drawn at the chart's start is.
    #[test]
    fn a_chart_under_a_moving_parent_lines_up_with_its_artwork() {
        use symphony_core::graph::{Node, PegParams};
        let mut s = Session::new_scene();
        let layer = s.doc.layers[0];
        let mut x = Value::Constant(0.0);
        x.set_key(1, 0.0);
        x.set_key(9, 120.0);
        let parent = s.doc.graph.add(
            "Parent",
            NodeKind::Peg(PegParams {
                x,
                rotation: Value::Constant(30.0),
                ..Default::default()
            }),
        );
        s.doc.graph.connect(parent, layer.peg, 0);
        let mut nodes = crate::views::node::NodeViewState::default();
        crate::views::node::add_from_search(&mut s, &mut nodes, crate::views::node::smart_chart());
        let id = s.selected_node.unwrap();
        for (f, p) in [(1, [10.0, 20.0]), (5, [60.0, -40.0]), (9, [140.0, 10.0])] {
            s.frame = f;
            crate::views::chart_edit::place(&mut s, id, p);
        }
        assert!(s.set_layer_chart(0, Some(id)));
        assert_eq!(s.chart_follower(id), Some(layer.peg));
        let chart = match &s.doc.graph.node(id).map(|n: &Node| &n.kind) {
            Some(NodeKind::Chart(c)) => (**c).clone(),
            _ => unreachable!(),
        };
        let curve = symphony_core::chart::ChartCurve::new(&chart);
        let start = curve.position(1.0).unwrap();
        for f in 1..=9 {
            let pos = curve.position(f as f32).unwrap();
            let drawn = s
                .doc
                .chart_camera_transform(Some(layer.peg), f)
                .unwrap()
                .apply(pos[0], pos[1]);
            let art = s
                .doc
                .camera_transform(layer.node, f)
                .unwrap()
                .apply(start[0], start[1]);
            assert!(
                (drawn.0 - art.0).abs() < 1e-2 && (drawn.1 - art.1).abs() < 1e-2,
                "frame {f}: chart at {drawn:?}, artwork at {art:?}"
            );
        }
    }

    fn line(s: &mut Session, x0: f32, x1: f32) -> Stroke {
        let swatch = s.swatch;
        Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: 2.0,
            points: vec![
                Point {
                    x: x0,
                    y: 0.0,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                },
                Point {
                    x: x1,
                    y: 0.0,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                },
            ],
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        }
    }

    #[test]
    fn flip_selection_undoes_in_one_step() {
        let mut s = Session::new_scene();
        let st = line(&mut s, 0.0, 10.0);
        s.commit_stroke(0, 1, st);
        s.select_all();
        assert_eq!(s.selection.strokes.len(), 1);
        s.flip_selection(true);
        let d = s.doc.exposed(0, 1).unwrap();
        assert_eq!(s.doc.drawings[&d].strokes[0].points[0].x, 10.0);
        s.undo();
        assert_eq!(s.doc.drawings[&d].strokes[0].points[0].x, 0.0);
    }

    #[test]
    fn copy_paste_into_empty_cell_creates_a_drawing() {
        let mut s = Session::new_scene();
        let st = line(&mut s, 0.0, 10.0);
        s.commit_stroke(0, 1, st);
        s.select_all();
        s.copy_selection();
        s.frame = 2;
        s.paste();
        let d2 = s.doc.exposed(0, 2).expect("paste created a drawing");
        assert_ne!(Some(d2), s.doc.exposed(0, 1));
        assert_eq!(s.doc.drawings[&d2].strokes.len(), 1);
        // Pasted strokes get fresh IDs and are selected.
        assert_eq!(s.selection.strokes, vec![s.doc.drawings[&d2].strokes[0].id]);
        assert_ne!(s.doc.drawings[&d2].strokes[0].id, s.clipboard[0].id);
    }

    #[test]
    fn delete_selection_restores_order_on_undo() {
        let mut s = Session::new_scene();
        for x in [0.0, 20.0, 40.0] {
            let st = line(&mut s, x, x + 5.0);
            s.commit_stroke(0, 1, st);
        }
        let d = s.doc.exposed(0, 1).unwrap();
        let before: Vec<Id> = s.doc.drawings[&d].strokes.iter().map(|st| st.id).collect();
        s.validate_selection();
        s.selection.strokes = vec![before[0], before[2]];
        s.delete_selection();
        assert_eq!(s.doc.drawings[&d].strokes.len(), 1);
        s.undo();
        let after: Vec<Id> = s.doc.drawings[&d].strokes.iter().map(|st| st.id).collect();
        assert_eq!(after, before);
    }

    fn square_drawing(s: &mut Session) {
        let pts = [
            (10.0, 10.0),
            (90.0, 10.0),
            (90.0, 90.0),
            (10.0, 90.0),
            (10.0, 10.0),
        ];
        let swatch = s.swatch;
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: 2.0,
            points: pts
                .iter()
                .map(|&(x, y)| Point {
                    x,
                    y,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                })
                .collect(),
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        s.commit_stroke(0, 1, st);
    }

    #[test]
    fn colour_bucket_borrows_line_art_without_copying_or_recolouring() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let id = s.doc.exposed(0, 1).unwrap();
        let original = s.doc.drawings[&id].strokes.clone();
        s.set_art(ArtLayer::ColourArt);
        s.paint_at(0, 1, 50., 50., 1.);
        assert_eq!(fills(&s)[0].art, ArtLayer::ColourArt);
        assert_eq!(
            fills(&s)[0].linked.as_ref().unwrap().strokes,
            vec![original[0].id]
        );
        assert_eq!(s.doc.drawings[&id].strokes, original);
        s.undo();
        assert!(fills(&s).is_empty());
        s.redo();
        assert!(fills(&s)[0].contains(50., 50.));
    }

    #[test]
    fn colour_clip_survives_undo_and_reopen_and_linked_fill_follows_ink() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let id = s.doc.exposed(0, 1).unwrap();
        s.set_art(ArtLayer::ColourArt);
        s.paint_at(0, 1, 50., 50., 1.);
        let mut stroke = s.new_demo_stroke(12.);
        stroke.art = ArtLayer::ColourArt;
        stroke.points = vec![
            Point {
                x: 50.,
                y: 50.,
                pressure: 1.,
                ..Default::default()
            },
            Point {
                x: 140.,
                y: 50.,
                pressure: 1.,
                ..Default::default()
            },
        ];
        stroke.shape = symphony_vector::shape::ColourWalls::default()
            .clip(&stroke, &s.doc.drawings[&id].strokes)
            .unwrap();
        s.commit_stroke(0, 1, stroke);
        s.undo();
        assert_eq!(s.doc.drawings[&id].strokes.len(), 1);
        s.redo();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("colour.symphony");
        symphony_io::save(&s.doc, &path).unwrap();
        s.doc = symphony_io::open(&path).unwrap();
        let strokes = &s.doc.drawings[&id].strokes;
        assert!(symphony_vector::hits(&strokes[1], 60., 50., 0.));
        assert!(!symphony_vector::hits(&strokes[1], 120., 50., 0.));
        s.set_art(ArtLayer::LineArt);
        s.selection = Selection {
            drawing: Some(id),
            strokes: vec![s.doc.drawings[&id].strokes[0].id],
            ..Selection::default()
        };
        s.transform_selection(Affine::translate(100., 0.), "Move ink");
        assert!(fills(&s)[0].contains(150., 50.));
    }

    fn fills(s: &Session) -> Vec<symphony_core::stroke::Fill> {
        let d = s.doc.exposed(0, 1).unwrap();
        s.doc.drawings[&d].fills.clone()
    }

    #[test]
    fn palette_edits_preserve_and_restore_art_references() {
        let mut s = Session::new_scene();
        let original = s.swatch;
        square_drawing(&mut s);
        s.paint_mode = PaintMode::Paint;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        s.add_swatch();
        let replacement = s.swatch;
        s.rename_swatch(replacement, "Shadow ink");
        s.move_swatch(replacement, -1);
        let before = s.doc.palette.clone();
        s.delete_swatch(original, replacement);
        let d = s.doc.exposed(0, 1).unwrap();
        assert_eq!(s.doc.drawings[&d].strokes[0].swatch, replacement);
        assert_eq!(fills(&s)[0].swatch, replacement);
        assert!(s.doc.palette.get(original).is_none());
        s.undo();
        assert_eq!(s.doc.palette, before);
        assert_eq!(s.doc.drawings[&d].strokes[0].swatch, original);
        assert_eq!(fills(&s)[0].swatch, original);
        s.redo();
        assert_eq!(fills(&s)[0].swatch, replacement);
    }

    /// The first layer as cells: drawing names, "." for empty, frames 1-12.
    fn row(s: &Session) -> String {
        (1..=12)
            .map(|f| match s.doc.exposed(0, f) {
                Some(d) => s.doc.drawings[&d].name.chars().next().unwrap_or('?'),
                None => '.',
            })
            .collect()
    }

    /// Drawings A (frames 1-3), B (4-5) and C (6), then nothing.
    fn abc() -> Session {
        let mut s = Session::new_scene();
        let column = s.doc.layers[0].column;
        let mut ids = Vec::new();
        for name in ["A", "B", "C"] {
            let mut d = s.doc.make_drawing(column);
            d.name = name.into();
            ids.push(d.id);
            s.doc.drawings.insert(d.id, d);
        }
        let col = s.doc.xsheet.column_mut(column).unwrap();
        for f in 1..=col.len() {
            col.set(f, None);
        }
        for (f, k) in [(1, 0), (2, 0), (3, 0), (4, 1), (5, 1), (6, 2)] {
            col.set(f, Some(ids[k]));
        }
        s
    }

    #[test]
    fn timeline_cell_edits_move_extend_and_clean_up() {
        let mut s = abc();
        assert_eq!(row(&s), "AAABBC......");
        // Drag B two frames later: it lands over C's cell and past it.
        s.move_cells(0, 4, 5, 6, false);
        assert_eq!(row(&s), "AAA..BB.....");
        s.undo();
        // Alt-drag copies instead.
        s.move_cells(0, 1, 3, 8, true);
        assert_eq!(row(&s), "AAABBC.AAA..");
        s.undo();
        // Drag A's end out two frames: everything after moves along.
        s.set_exposure_end(0, 1, 3, 5);
        assert_eq!(row(&s), "AAAAABBC....");
        // And back in, shorter than it was.
        s.set_exposure_end(0, 1, 5, 1);
        assert_eq!(row(&s), "ABBC........");
        s.undo();
        s.undo();
        s.clear_cells(&[0], (2, 4));
        assert_eq!(row(&s), "A...BC......");
        s.undo();
        s.hold_cells(&[0], (3, 6));
        assert_eq!(row(&s), "AAAAAA......");
        s.undo();
        s.reverse_cells(&[0], (1, 6));
        assert_eq!(row(&s), "CBBAAA......");
        s.undo();
        s.remove_cells(&[0], (2, 3));
        assert_eq!(row(&s), "ABBC........");
    }

    #[test]
    fn a_key_moves_to_another_frame() {
        let mut s = Session::new_scene();
        let peg = s.doc.layers[0].peg;
        s.select_graph_node(peg, false);
        s.frame = 5;
        crate::views::node::set_selected_key(&mut s, false);
        let first = 5;
        assert!(s.doc.graph.keys(peg).unwrap().contains_key(&first));
        s.move_node_key(peg, first, 30, false);
        let keys = s.doc.graph.keys(peg).unwrap();
        assert!(!keys.contains_key(&first) && keys.contains_key(&30));
        s.undo();
        assert!(s.doc.graph.keys(peg).unwrap().contains_key(&first));
    }

    #[test]
    fn paint_inside_paint_goes_on_top_of_it() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let (skin, shadow) = (s.doc.palette.swatches[1].id, s.doc.palette.swatches[2].id);
        s.paint_mode = PaintMode::Paint;
        s.swatch = skin;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        // A shadow shape drawn inside the painted square, then painted.
        let swatch = s.swatch;
        let shadow_line = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: 2.0,
            points: [
                (30.0, 30.0),
                (60.0, 30.0),
                (60.0, 60.0),
                (30.0, 60.0),
                (30.0, 30.0),
            ]
            .iter()
            .map(|&(x, y)| Point {
                x,
                y,
                pressure: 1.0,
                width_offset: 0.0,
                pen: Default::default(),
            })
            .collect(),
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        s.commit_stroke(0, 1, shadow_line);
        s.swatch = shadow;
        s.paint_at(0, 1, 45.0, 45.0, 1.0);
        let painted = fills(&s);
        assert_eq!(painted.len(), 2, "a new zone, not the square recoloured");
        assert_eq!(painted[0].swatch, skin);
        assert_eq!(painted[1].swatch, shadow, "drawn after, so on top");
        // Painting the shadow again recolours it, and only it.
        s.swatch = skin;
        s.paint_at(0, 1, 45.0, 45.0, 1.0);
        let painted = fills(&s);
        assert_eq!(painted.len(), 2);
        assert_eq!(painted[1].swatch, skin);
    }

    #[test]
    fn paint_modes_follow_harmony() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let (a, b) = (s.doc.palette.swatches[1].id, s.doc.palette.swatches[2].id);

        s.paint_mode = PaintMode::Repaint;
        s.swatch = a;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert!(fills(&s).is_empty(), "Repaint leaves empty zones alone");

        s.paint_mode = PaintMode::Paint;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s).len(), 1);
        assert_eq!(fills(&s)[0].swatch, a);

        s.paint_mode = PaintMode::PaintUnpainted;
        s.swatch = b;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(
            fills(&s)[0].swatch,
            a,
            "Paint Unpainted leaves painted zones alone"
        );

        s.paint_mode = PaintMode::Repaint;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s)[0].swatch, b);
        s.undo();
        assert_eq!(fills(&s)[0].swatch, a, "repaint undoes");

        s.paint_mode = PaintMode::Unpaint;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert!(fills(&s).is_empty());
    }

    #[test]
    fn thickness_stencils_ignore_pressure_and_round_trip() {
        let line = |pressure: fn(f32) -> f32| Stroke {
            id: Id(1),
            kind: StrokeKind::Pencil,
            art: Default::default(),
            swatch: Id(0),
            min_width: 1.0,
            max_width: 5.0,
            points: (0..=20)
                .map(|i| {
                    let t = i as f32 / 20.0;
                    Point {
                        x: t * 100.0,
                        y: 0.0,
                        pressure: pressure(t),
                        width_offset: 0.0,
                        pen: Default::default(),
                    }
                })
                .collect(),
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        // A line thick in the middle gives a stencil thick in the middle.
        let swell = stencil_from(&line(|t| (t * std::f32::consts::PI).sin())).unwrap();
        assert!(swell[0] < 0.05 && swell[STENCIL_SAMPLES - 1] < 0.05);
        assert!(swell[STENCIL_SAMPLES / 2] > 0.9);
        // Applying it to a flat-pressure line copies the profile.
        let mut flat = line(|_| 1.0);
        apply_stencil(&mut flat.points, &swell);
        assert!(flat.points[0].pressure < 0.05);
        assert!(flat.points[10].pressure > 0.9);
        assert!(stencil_from(&Stroke {
            points: vec![],
            ..line(|_| 1.0)
        })
        .is_none());
    }

    #[test]
    fn substitution_swaps_to_the_end_of_the_exposure() {
        let mut s = Session::new_scene();
        square_drawing(&mut s); // drawing 1 on frame 1
        let one = s.doc.exposed(0, 1).unwrap();
        // Hold drawing 1 for frames 1-4, then add drawings 2 and 10 to the element.
        for _ in 0..3 {
            s.change_exposure(1);
        }
        let col = s.doc.layers[0].column;
        let two = s.doc.make_drawing(col);
        let mut ten = s.doc.make_drawing(col);
        ten.name = "10".into();
        let (two_id, ten_id) = (two.id, ten.id);
        s.history.apply(
            &mut s.doc,
            "Add",
            vec![
                Edit::AddDrawing { drawing: two },
                Edit::AddDrawing { drawing: ten },
            ],
        );
        let names: Vec<String> = s.element_drawings(0).into_iter().map(|d| d.1).collect();
        assert_eq!(names, ["1", "2", "10"], "numbers sort as numbers");

        // ] on frame 3 swaps frames 3-4 only, splitting the exposure.
        s.frame = 3;
        s.substitute(1);
        let cells: Vec<_> = (1..=4).map(|f| s.doc.exposed(0, f)).collect();
        assert_eq!(cells, [Some(one), Some(one), Some(two_id), Some(two_id)]);
        s.substitute(1);
        assert_eq!(s.doc.exposed(0, 4), Some(ten_id));
        s.substitute(1);
        assert_eq!(
            s.doc.exposed(0, 4),
            Some(ten_id),
            "stops at the last drawing"
        );
        s.undo();
        assert_eq!(s.doc.exposed(0, 3), Some(two_id));

        // G and F jump between exposures.
        s.frame = 1;
        s.go_to_drawing(true);
        assert_eq!(s.frame, 3);
        s.go_to_drawing(false);
        assert_eq!(s.frame, 1);
    }

    #[test]
    fn line_editor_pushes_softly_and_moves_picked_points() {
        let mut s = Session::new_scene();
        let swatch = s.swatch;
        let line = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Pencil,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: 2.0,
            points: vec![
                Point {
                    x: 0.0,
                    y: 0.0,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                },
                Point {
                    x: 200.0,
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
        let id = line.id;
        s.commit_stroke(0, 1, line);
        let d = s.doc.exposed(0, 1).unwrap();
        let pts = |s: &Session| s.doc.drawings[&d].strokes[0].points.clone();

        // A push in the middle bends the line most there, less at the
        // sides, and not at all past the radius.
        s.line_push(d, [100.0, 0.0], 40.0, [0.0, 20.0]);
        let p = pts(&s);
        let y_at = |x: f32| {
            p.iter()
                .find(|q| (q.x - x).abs() < 0.01)
                .map(|q| q.y)
                .unwrap()
        };
        assert!((y_at(100.0) - 20.0).abs() < 1e-3, "centre moves fully");
        let side = y_at(80.0);
        assert!(side > 0.0 && side < 20.0, "sides move less: {side}");
        assert_eq!(y_at(0.0), 0.0, "far points stay");
        s.line_edit_finish(d, 0.5);
        s.undo();
        assert_eq!(pts(&s).len(), 2, "one drag, one undo");

        // Shift-paint selects points; moving moves only those.
        s.line_select(d, [200.0, 0.0], 5.0);
        assert_eq!(s.line_points, vec![(id, 1)]);
        s.line_move_selected(d, [0.0, 30.0]);
        let p = pts(&s);
        assert_eq!((p[0].y, p[1].y), (0.0, 30.0));
    }

    #[test]
    fn eraser_cuts_lines_and_one_drag_undoes_at_once() {
        let mut s = Session::new_scene();
        square_drawing(&mut s); // one closed brush stroke: a ring
        let d = s.doc.exposed(0, 1).unwrap();
        let original = s.doc.drawings[&d].strokes.clone();
        let strokes = |s: &Session| s.doc.drawings[&d].strokes.clone();
        // Through the top edge: the ring opens into one C-shaped outline.
        s.erase(d, &[([50.0, 10.0], 5.0)]);
        assert_eq!(strokes(&s).len(), 1);
        assert!(!strokes(&s)[0].shape.is_empty(), "now an outline");
        assert!(!symphony_vector::hits(&strokes(&s)[0], 50.0, 10.0, 0.0));
        assert!(symphony_vector::hits(&strokes(&s)[0], 30.0, 10.0, 0.0));
        // Through the bottom edge too: two separate pieces.
        s.erase(d, &[([50.0, 90.0], 5.0)]);
        assert_eq!(strokes(&s).len(), 2);
        s.end_gesture();
        // Other art layers are untouched by the eraser.
        s.art = ArtLayer::ColourArt;
        s.erase(d, &[([10.0, 50.0], 5.0)]);
        assert_eq!(strokes(&s).len(), 2);
        s.undo();
        assert_eq!(strokes(&s), original, "one drag, one undo");
    }

    #[test]
    fn pencil_lines_are_cut_along_their_centreline() {
        let mut s = Session::new_scene();
        let swatch = s.swatch;
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Pencil,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: 2.0,
            points: [(0.0, 0.0), (100.0, 0.0)]
                .iter()
                .map(|&(x, y)| Point {
                    x,
                    y,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                })
                .collect(),
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        s.commit_stroke(0, 1, st);
        let d = s.doc.exposed(0, 1).unwrap();
        s.eraser_tip = symphony_core::stroke::Tip::Flat;
        s.erase(d, &[([50.0, 0.0], 10.0)]);
        let pieces = &s.doc.drawings[&d].strokes;
        assert_eq!(pieces.len(), 2);
        assert!(
            pieces.iter().all(|p| p.shape.is_empty()),
            "still centrelines"
        );
        assert_eq!(pieces[0].tips.end, symphony_core::stroke::Tip::Flat);
    }

    #[test]
    fn eraser_removes_paint_and_can_reach_every_art_layer() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        s.paint_mode = PaintMode::Paint;
        s.swatch = s.doc.palette.swatches[1].id;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        let d = s.doc.exposed(0, 1).unwrap();
        let area = |s: &Session| -> f32 {
            s.doc.drawings[&d]
                .fills
                .iter()
                .map(|f| symphony_vector::shape::shape_area(&f.contours))
                .sum()
        };
        let before = area(&s);
        s.erase(d, &[([50.0, 50.0], 10.0)]);
        let after = area(&s);
        let hole = std::f32::consts::PI * 100.0;
        assert!(
            (before - after - hole).abs() < hole * 0.05,
            "{before} -> {after}"
        );
        assert!(!s.doc.drawings[&d].fills[0].contains(50.0, 50.0));
        s.end_gesture();

        // Paint on Colour Art isn't touched from Line Art...
        s.undo();
        s.doc.drawings.get_mut(&d).unwrap().fills[0].art = ArtLayer::ColourArt;
        s.erase(d, &[([50.0, 50.0], 10.0)]);
        assert!(s.doc.drawings[&d].fills[0].contains(50.0, 50.0));
        // ...unless the eraser applies to all art layers.
        s.erase_all_art = true;
        s.erase(d, &[([50.0, 50.0], 10.0)]);
        assert!(!s.doc.drawings[&d].fills[0].contains(50.0, 50.0));
    }

    #[test]
    fn art_layers_keep_line_and_colour_apart() {
        let mut s = Session::new_scene();
        square_drawing(&mut s);
        let fill_swatch = s.doc.palette.swatches[1].id;
        s.swatch = fill_swatch;
        s.paint_mode = PaintMode::Paint;

        // Colour Art borrows the ink, even without invisible copies.
        s.switch_line_colour_art();
        assert_eq!(s.art, ArtLayer::ColourArt);
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s).len(), 1);
        s.undo();

        // Create Colour Art from Line Art, then paint: the fill is Colour Art.
        s.create_colour_art(0, 1);
        let d = s.doc.exposed(0, 1).unwrap();
        let colour_lines: Vec<_> = s.doc.drawings[&d]
            .strokes
            .iter()
            .filter(|st| st.art == ArtLayer::ColourArt)
            .collect();
        assert_eq!(colour_lines.len(), 1);
        assert_eq!(colour_lines[0].kind, StrokeKind::Invisible);
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s).len(), 1);
        assert_eq!(fills(&s)[0].art, ArtLayer::ColourArt);

        // Tools only see the current art layer: select all takes its
        // line and its zone.
        s.select_all();
        assert_eq!(s.selection.strokes.len(), 2);
        s.switch_line_colour_art();
        assert_eq!(s.art, ArtLayer::LineArt);
        assert!(
            s.selection.strokes.is_empty(),
            "switching drops the selection"
        );
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s).len(), 2, "Line Art gets its own zone");

        // One undo removes the whole Create Colour Art step.
        s.undo();
        s.undo();
        s.undo();
        assert!(s.doc.drawings[&d]
            .strokes
            .iter()
            .all(|st| st.art == ArtLayer::LineArt));

        // Overlay and Underlay need the preference.
        s.switch_overlay_underlay();
        assert_eq!(s.art, ArtLayer::LineArt);
        s.overlay_underlay = true;
        s.switch_overlay_underlay();
        assert_eq!(s.art, ArtLayer::Overlay);
    }

    #[test]
    fn protected_colours_are_left_alone_while_respected() {
        let mut s = Session::new_scene();
        let ink = s.swatch;
        square_drawing(&mut s);
        let (a, b) = (s.doc.palette.swatches[1].id, s.doc.palette.swatches[2].id);
        s.paint_mode = PaintMode::Paint;
        s.swatch = a;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        s.toggle_protect_swatch(a);
        s.toggle_protect_swatch(ink);
        assert!(s.doc.palette.get(a).unwrap().protected);

        s.swatch = b;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s)[0].swatch, a, "Paint skips a protected zone");
        s.paint_mode = PaintMode::Unpaint;
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s).len(), 1, "Unpaint skips a protected zone");
        s.paint_mode = PaintMode::Paint;
        s.paint_at(0, 1, 10.0, 50.0, 1.0);
        let d = s.doc.exposed(0, 1).unwrap();
        assert_eq!(s.doc.drawings[&d].strokes[0].swatch, ink, "protected line");

        s.toggle_respect_protected();
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s)[0].swatch, b, "not respected: repaints");

        s.undo();
        s.undo();
        assert!(!s.doc.palette.get(ink).unwrap().protected, "protect undoes");
    }

    #[test]
    fn close_gap_makes_an_open_shape_paintable() {
        let mut s = Session::new_scene();
        let swatch = s.swatch;
        let open = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: 2.0,
            points: [(10.0, 10.0), (90.0, 10.0), (90.0, 90.0), (10.0, 90.0)]
                .iter()
                .map(|&(x, y)| Point {
                    x,
                    y,
                    pressure: 1.0,
                    width_offset: 0.0,
                    pen: Default::default(),
                })
                .collect(),
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        s.commit_stroke(0, 1, open);
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert!(fills(&s).is_empty(), "an open shape can't be painted");
        // A rough stroke near the gap on the left side.
        let rough = [
            Point {
                x: 14.0,
                y: 20.0,
                pressure: 1.0,
                width_offset: 0.0,
                pen: Default::default(),
            },
            Point {
                x: 14.0,
                y: 80.0,
                pressure: 1.0,
                width_offset: 0.0,
                pen: Default::default(),
            },
        ];
        s.close_gap(0, 1, &rough, 40.0);
        s.paint_at(0, 1, 50.0, 50.0, 1.0);
        assert_eq!(fills(&s).len(), 1, "after Close Gap it can");
    }

    #[test]
    fn moving_a_tilted_peg_pivot_preserves_artwork_and_undoes() {
        let mut s = Session::new_scene();
        s.adjust_peg(0, |peg| peg.rotation = 32.0);
        s.set_selected_peg_tilt(true, [24.0, -43.0]);
        s.end_gesture();
        let before = s.transform_peg(0).unwrap().clone();
        s.relocate_peg_pivot(0, (12.0, 23.0));
        s.end_gesture();
        let after = s.transform_peg(0).unwrap();
        assert_eq!(after.pivot, (12.0, 23.0));
        let a = before.transform_at(s.frame).apply(8.0, -15.0);
        let b = after.transform_at(s.frame).apply(8.0, -15.0);
        assert!((a.0 - b.0).hypot(a.1 - b.1) < 1e-4);
        s.undo();
        assert_eq!(s.transform_peg(0), Some(&before));
    }

    #[test]
    fn transform_tool_move_keys_the_peg_in_animate_mode() {
        let mut s = Session::new_scene();
        s.animate = true;
        s.frame = 5;
        s.adjust_peg(0, |v| v.x += 30.0);
        s.end_gesture();
        let p = s.doc.peg(0).unwrap();
        assert!(p.has_key(5));
        assert_eq!(p.x.at(5), 30.0);
        s.undo();
        assert_eq!(s.doc.peg(0).unwrap().x.at(5), 0.0);
    }

    /// The showcase rig's feet stay planted by its Locked anchors: on
    /// every frame each shin's tip (the ankle) is where it started, the
    /// knees bend the same way (forward), and the hips really move.
    #[test]
    fn the_showcase_rig_keeps_its_feet_planted() {
        use symphony_core::rig::AnchorKind;
        let s = Session::showcase_rig();
        let g = &s.doc.graph;
        let shins: Vec<NodeId> = g
            .nodes()
            .filter(|(_, n)| n.name.ends_with("shin"))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(shins.len(), 2);
        for &shin in &shins {
            let bone = g.bone(shin).unwrap();
            assert!(
                bone.smart.is_none(),
                "planted by anchors, not keyed targets"
            );
            assert_eq!(
                bone.anchor.as_ref().map(|a| a.kind),
                Some(AnchorKind::Locked)
            );
        }
        let mut ankles: Vec<Option<(f32, f32)>> = vec![None; 2];
        let mut hip_xs = Vec::new();
        let mut hip_ys = Vec::new();
        for f in 1..=s.length() {
            for (i, &shin) in shins.iter().enumerate() {
                let stage = g.rig_stage_pose(shin, f).unwrap().transform;
                let pose = g.bone_pose(shin, f).unwrap();
                let (x, y) = pose.tip();
                let ankle = stage.apply(x, y);
                let first = *ankles[i].get_or_insert(ankle);
                assert!(
                    (ankle.0 - first.0).abs() < 1.0 && (ankle.1 - first.1).abs() < 1.0,
                    "frame {f}: ankle {i} moved from {first:?} to {ankle:?}"
                );
                let knee = stage.apply(pose.posed.tx, pose.posed.ty);
                let hip = g.bone_pose(g.parent_bone(shin).unwrap(), f).unwrap();
                let hip = stage.apply(hip.posed.tx, hip.posed.ty);
                hip_xs.push(hip.0);
                hip_ys.push(hip.1);
                let side =
                    (ankle.0 - hip.0) * (knee.1 - hip.1) - (ankle.1 - hip.1) * (knee.0 - hip.0);
                assert!(side < 0.0, "frame {f}: knee {i} bends backward ({side})");
            }
        }
        let range = |v: &[f32]| {
            v.iter().fold(f32::MIN, |a, &b| a.max(b)) - v.iter().fold(f32::MAX, |a, &b| a.min(b))
        };
        assert!(range(&hip_ys) > 40.0, "the hips bob: {}", range(&hip_ys));
        assert!(range(&hip_xs) > 60.0, "the hips sway: {}", range(&hip_xs));
    }
}
