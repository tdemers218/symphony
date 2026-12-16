//! Symphony desktop app. Window anatomy follows docs/DESIGN.md §3: one top
//! bar (the title bar on macOS), the Tools toolbar card, the dock of view
//! cards, and the status bar. Shortcuts come only from the keymap
//! (ENGINEERING E4.3). Saving and autosave run off the main thread (E5.2).

mod adjust;
mod app_icon;
mod audio;
mod backdrop;
mod brush_import;
mod code_cli;
mod codec;
mod crash;
mod display_preferences;
mod dock_motion;
mod extras;
mod guide_search;
mod import;
mod keymap;
mod layered;
#[cfg(target_os = "macos")]
mod mac_menu;
#[cfg(test)]
mod manual_shortcuts;
mod menu;
mod paint_links;
mod perf;
mod presets;
mod remote;
mod save_dialog;
#[cfg(target_os = "macos")]
mod screen_colour;
mod search;
mod session;
mod shot;
mod timelapse;
mod tool_hold;
#[cfg(test)]
mod ui_tests;
mod update;
mod vector_import;
mod versions;
mod video;
mod views;
mod wallpaper;
mod welcome;
mod workspace;

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

use eframe::egui;
use egui_dock::{DockArea, DockState};
use serde::{Deserialize, Serialize};
use symphony_core::doc::Scene;
use symphony_io::Recovery;
use symphony_pen::{DeviceInfo, PenInput, PenSample};
use symphony_ui::feedback;
use symphony_ui::icons::{self, Icon};
use symphony_ui::theme;
use symphony_ui::widgets;

use keymap::{Action, Profile};
use session::{Session, Tool};
use views::{camera, export, function, node, panels, timing};
use workspace::{View, Workspace};

/// Pages of the Preferences window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PrefsPage {
    Interface,
    Drawing,
    Canvas,
    Workflow,
    Video,
    Devices,
    Ai,
}

impl PrefsPage {
    const ALL: [PrefsPage; 7] = [
        PrefsPage::Interface,
        PrefsPage::Drawing,
        PrefsPage::Canvas,
        PrefsPage::Workflow,
        PrefsPage::Video,
        PrefsPage::Devices,
        PrefsPage::Ai,
    ];

    fn title(self) -> &'static str {
        match self {
            PrefsPage::Interface => "Interface",
            PrefsPage::Drawing => "Drawing",
            PrefsPage::Canvas => "Canvas",
            PrefsPage::Workflow => "Workflow and shortcuts",
            PrefsPage::Video => "Video",
            PrefsPage::Devices => "Devices",
            // Additions you choose: other people's, and Symphony's own AI
            // models (docs/plans/extra-tools.md).
            PrefsPage::Ai => "Extra tools",
        }
    }
}

/// Autosave interval, seconds (E7.5).
const AUTOSAVE_EVERY: f64 = 120.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum ToolDock {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Default)]
struct ToolFlyout {
    hovered: Option<(Tool, f64)>,
    open: Option<Tool>,
    dragging: bool,
    keep_until: f64,
}

struct ToolFlyoutResponse {
    rect: egui::Rect,
    chosen: bool,
}

impl ToolDock {
    const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
        }
    }

    fn horizontal(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    fn preview(self, workspace: egui::Rect) -> egui::Rect {
        let mut rect = workspace.shrink(theme::GUTTER);
        match self {
            Self::Left => rect.max.x = rect.min.x + theme::TOOLS_STRIP,
            Self::Right => rect.min.x = rect.max.x - theme::TOOLS_STRIP,
            Self::Top => rect.max.y = rect.min.y + theme::TOOLS_STRIP,
            Self::Bottom => rect.min.y = rect.max.y - theme::TOOLS_STRIP,
        }
        rect.intersect(workspace)
    }

    fn nearest(rect: egui::Rect, pos: egui::Pos2) -> Self {
        let centre = rect.center();
        let local = pos - centre;
        let x = local.x / rect.width().max(1.0);
        let y = local.y / rect.height().max(1.0);
        if x.abs() > y.abs() {
            if x < 0.0 {
                Self::Left
            } else {
                Self::Right
            }
        } else if y < 0.0 {
            Self::Top
        } else {
            Self::Bottom
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    /// How pictures were last imported (Picture or Vector drawing).
    #[serde(default)]
    import_options: Option<import::ImportOptions>,
    #[serde(default)]
    tool_dock: ToolDock,
    /// The Tools toolbar's order, by tool id ("tool.brush"); empty is the
    /// default order.
    #[serde(default)]
    tool_order: Vec<String>,
    #[serde(default)]
    recent_projects: Vec<PathBuf>,
    #[serde(default)]
    wallpaper: wallpaper::Choice,
    #[serde(default)]
    wallpaper_blur: u8,
    #[serde(default = "yes")]
    interface_animations: bool,
    /// Blur, glass and shadows (off on slower computers).
    #[serde(default = "yes")]
    interface_effects: bool,
    #[serde(default = "yes")]
    follow_display: bool,
    /// On a Mac, the menus show in the window as well as the menu bar.
    #[serde(default)]
    window_menus: bool,
    workspace: Workspace,
    #[serde(default)]
    layers_view: bool,
    layouts: Vec<(Workspace, DockState<View>)>,
    #[serde(default)]
    profile: Profile,
    /// Shortcuts remapped from search, per profile.
    #[serde(default)]
    remaps: Vec<keymap::Remap>,
    /// DESIGN D16.2: on by default.
    #[serde(default = "yes")]
    use_no_ai: bool,
    /// The depth model Height Map's Estimate uses, by file name.
    #[serde(default)]
    depth_model: Option<String>,
    /// Phones and tablets paired for the remote workspace.
    #[serde(default)]
    devices: Vec<remote::TrustedDevice>,
    /// Stopped in Preferences → Devices: don't listen for them at launch.
    #[serde(default)]
    devices_stopped: bool,
    #[serde(default)]
    pressure_gamma: Option<f32>,
    /// Brush size cursor, on by default (Tristan: the size preview is
    /// the cursor). A new key, so earlier "off" defaults don't carry over.
    #[serde(default = "yes", rename = "brush_size_cursor_on")]
    brush_size_cursor: bool,
    #[serde(default)]
    apply_mode: session::ApplyMode,
    /// Harmony's Support Overlay and Underlay Arts preference.
    #[serde(default)]
    overlay_underlay: bool,
    #[serde(default)]
    size_follows_zoom: bool,
    #[serde(default)]
    stroke_detail: Option<f32>,
    #[serde(default)]
    colours: Option<session::CanvasColours>,
    /// Use Cisco's OpenH264 for movies (Cisco requires the user can turn it off).
    #[serde(default = "yes")]
    use_openh264: bool,
    /// Record each scene's time-lapse (on by default, like Procreate).
    #[serde(default = "yes")]
    record_timelapse: bool,
    #[serde(default)]
    presets: Option<presets::Presets>,
    /// How often each search result was chosen, to rank favourites first.
    #[serde(default)]
    search_uses: std::collections::HashMap<String, u32>,
}

/// Dim the app behind the window `window` by `dim` (0..=1), and keep the
/// window above the dimming. egui sorts the layers that ask to be on top
/// by their old order, and the window's layer is first when it opens (the
/// fade starts at 0), so a plain move to the top left the dimming over the
/// window. As a sublayer the window is always directly above it.
fn dim_behind(ctx: &egui::Context, window: egui::Id, dim: f32) {
    if dim <= 0.0 {
        return;
    }
    let scrim = egui::LayerId::new(egui::Order::Middle, window.with("scrim"));
    ctx.layer_painter(scrim).rect_filled(
        ctx.content_rect(),
        0.0,
        egui::Color32::from_black_alpha((90.0 * dim) as u8),
    );
    ctx.move_to_top(scrim);
    ctx.set_sublayer(scrim, egui::LayerId::new(egui::Order::Middle, window));
}

fn floating_window_bounds(ctx: &egui::Context) -> egui::Rect {
    let mut bounds = ctx.content_rect();
    let top = ctx
        .data(|data| data.get_temp::<f32>(egui::Id::unique("floating-window-top")))
        .unwrap_or(bounds.top() + theme::TOP_BAR);
    bounds.min.y = top.clamp(bounds.top(), bounds.bottom());
    bounds
}

fn preferences_viewport() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("symphony-preferences-window")
}

fn preferences_close_requested(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().close_requested())
        || (!egui::Popup::is_any_open(ctx)
            && (ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::W))
                || (!ctx.text_edit_focused() && widgets::dialog_cancel(ctx))))
}

fn preferences_window(ctx: &egui::Context, id: egui::Id) -> egui::Window<'static> {
    let bounds = floating_window_bounds(ctx);
    let centre = bounds.center();
    let recenter = ctx
        .data_mut(|d| {
            let key = id.with("last-available-centre");
            let previous = d.get_temp::<egui::Pos2>(key);
            d.insert_temp(key, centre);
            previous
        })
        .is_some_and(|old| {
            old != centre
                && ctx
                    .memory(|m| m.area_rect(id))
                    .is_some_and(|r| r.center().distance(old) < 2.)
        });
    let mut window = egui::Window::new("Preferences")
        .constrain_to(bounds)
        .id(id)
        .resizable(false)
        .collapsible(false)
        .movable(true)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(centre)
        .frame(
            egui::Frame::window(&ctx.global_style())
                // The glass (live blur and tint) is painted underneath.
                .fill(egui::Color32::TRANSPARENT)
                .stroke(egui::Stroke::NONE)
                .corner_radius(theme::WINDOW_RADIUS),
        );
    if recenter {
        // egui's title-bar drag restores the old pivot over current_pos.
        // Suspend dragging only for the frame that follows a workspace resize.
        window = window.movable(false).current_pos(centre);
    }
    window
}

fn yes() -> bool {
    true
}

/// Something waiting on "Save changes?".
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    Update,
    Quit,
    New,
    Open,
    Versions,
}

enum CodecMsg {
    Progress(u64, Option<u64>),
    Done(Result<PathBuf, String>),
}

/// Downloading Cisco's codec in the background (D17.5).
struct CodecDownload {
    rx: Receiver<CodecMsg>,
    done: u64,
    total: Option<u64>,
}

/// A project being read in the background (DESIGN D17.1).
struct Opening {
    previous: bool,
    harmony: bool,
    path: PathBuf,
    started: f64,
    rx: Receiver<Result<Scene, String>>,
}

/// Confirmations clear after this many seconds (D17.6).
const NOTICE_SECONDS: f64 = 4.0;

/// At most one disk writer and one coalesced, explicit Save snapshot.
/// A second Save during Save As follows the new path only after success.
struct Saving {
    version: u64,
    path: PathBuf,
    result: Receiver<Result<(), String>>,
    queued: Option<Box<Scene>>,
    next: Option<Pending>,
    save_as: bool,
}

impl Saving {
    fn start(
        ctx: &egui::Context,
        doc: Scene,
        path: PathBuf,
        create: bool,
        next: Option<Pending>,
    ) -> Self {
        let (tx, result) = channel();
        let version = doc.version;
        let dest = path.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(save_project(&doc, &dest, create));
            ctx.request_repaint();
        });
        Self {
            version,
            path,
            result,
            queued: None,
            save_as: false,
            next,
        }
    }

    fn queue(&mut self, doc: &Scene) {
        if self.queued.as_ref().map_or(self.version, |d| d.version) != doc.version {
            self.queued = Some(Box::new(doc.clone()));
        }
    }
}

struct Autosave {
    key: String,
    version: u64,
    result: Receiver<Result<(), String>>,
}

type RecoveredScene = (String, Option<PathBuf>, Scene, u64);

fn recovery_age(stamp: u64) -> String {
    if stamp == 0 {
        return "Time unknown".into();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mins = now.saturating_sub(stamp) / 60;
    match mins {
        0 => "Just now".into(),
        1..=59 => format!("{mins} min ago"),
        60..=1439 => format!("{} h {} min ago", mins / 60, mins % 60),
        _ => format!("{} d {} h ago", mins / 1440, mins % 1440 / 60),
    }
}

struct SymphonyApp {
    /// SYMPHONY_PERF_SECONDS: a timed performance run.
    perf_run: Option<perf::Run>,
    /// SYMPHONY_PERF_OPEN: a project to open on the first frame.
    perf_open: Option<PathBuf>,
    tool_dock: ToolDock,
    /// The Tools toolbar's order (rearranged with Cmd-drag or a tool's
    /// right-click menu).
    tool_order: Vec<Tool>,
    tool_options_open: bool,
    save_dialog: Option<(save_dialog::SaveDialog, Option<Pending>)>,
    inbetween_count: u32,
    welcome: Option<welcome::Welcome>,
    /// The status notice on show and when it appeared, so notices fade in,
    /// hold a moment and fade out instead of staying forever.
    notice_shown: Option<(String, f64)>,
    /// Last frame's tool and size, and the hint shown beside the cursor
    /// when either changes over the canvas: text and when it appeared.
    last_tool_state: (Tool, f32),
    cursor_hint: Option<(String, f64)>,
    recent_projects: Vec<PathBuf>,
    recovery_scan: Option<Receiver<Vec<RecoveredScene>>>,
    wallpaper: wallpaper::Wallpaper,
    interface_animations: bool,
    /// Blur, glass and shadows; off also turns animations off.
    interface_effects: bool,
    follow_display: bool,
    /// On a Mac, menus in the window too (the menu bar has them all).
    window_menus: bool,
    display: display_preferences::Display,
    next_display_check: std::time::Instant,
    s: Session,
    /// Brush and Pencil presets, kept in preferences like Harmony's.
    presets: presets::Presets,
    workspace: Workspace,
    layouts: Vec<(Workspace, DockState<View>)>,
    profile: Profile,
    use_no_ai: bool,
    /// Assisted-tool model downloads (Preferences → Extra tools).
    models: panels::Models,
    /// Installed extras (Preferences → Extra tools), read at start and
    /// after each install or removal.
    extras: Vec<extras::Installed>,
    extras_browser: extras::Browser,
    /// Phones and tablets as extra panels (Preferences → Devices).
    remote: remote::Remote,
    /// Devices were stopped in Preferences: don't listen at launch.
    devices_stopped: bool,
    /// The pairing link the Devices page shows as a QR code.
    pairing: Option<(String, egui::TextureHandle)>,
    pen: Option<PenInput>,
    /// Pen samples taken early by `raw_input_hook`, for this frame's canvas.
    pen_backlog: Vec<PenSample>,
    camera: camera::CanvasState,
    drawing: camera::CanvasState,
    function: function::FunctionState,
    /// The search box (Tab), when open.
    palette: Option<views::palette::PaletteState>,
    /// The view under the mouse last frame, for search ranking.
    hovered_view: Option<View>,
    /// Screenshot mode opened the search box already.
    shot_search_opened: bool,
    search_uses: std::collections::HashMap<String, u32>,
    node_view: node::NodeViewState,
    manual: views::manual::ManualState,
    colour_lab: views::colour_lab::LabState,
    reference: views::reference::BoardState,
    quick_colour: views::colour_picker::Quick,
    tool_holds: tool_hold::Holds<(Tool, session::PaintMode)>,
    /// A shortcut whose key is also an adjust key (adjust.rs): it runs when
    /// the key comes up, unless the key was used to adjust something.
    deferred_tap: Option<crate::adjust::Tap<Action>>,
    timing: timing::TimingState,
    export: export::ExportDialog,
    maximised: Option<View>,
    show_preferences: bool,
    focus_preferences: bool,
    prefs_page: PrefsPage,
    show_icon_sheet: bool,
    last_time: Option<f64>,
    frame_clock: f64,
    shot: Option<shot::Shot>,
    recovery: Option<Recovery>,
    recovered: Vec<RecoveredScene>,
    pending: Option<Pending>,
    allow_close: bool,
    error: Option<String>,
    saving: Option<Saving>,
    autosave_at: f64,
    autosaved_version: u64,
    autosaving: Option<Autosave>,
    title: String,
    use_openh264: bool,
    codec_download: Option<CodecDownload>,
    /// Records the artwork after each change (File > Time-lapse).
    recorder: timelapse::Recorder,
    timelapse: timelapse::Window,
    /// Brush files dropped on the window, being read in the background.
    brush_import: Option<brush_import::BrushImport>,
    /// Images being read and copied in the background.
    image_import: Option<import::ImageImport>,
    /// Pictures waiting for the Import Images question.
    image_import_asking: Option<Vec<PathBuf>>,
    /// How pictures were last imported (remembered).
    import_options: import::ImportOptions,
    sound_import: Option<import::SoundImport>,
    video_import: Option<video::VideoImport>,
    /// The scene's sound, in step with the playhead.
    player: audio::Player,
    /// Screenshot runs import their file once.
    shot_imported: bool,
    show_licences: bool,
    /// A crash report from last time, offered once (path, text).
    crash_report: Option<(PathBuf, String)>,
    versions: Option<versions::Versions>,
    opening: Option<Opening>,
    notice_seen: Option<(String, f64)>,
}

/// The bar between two views, while you point at it: a slim rounded pill
/// along the gap, replacing the dock's own hard-edged bar. Blue while
/// dragging.
fn resize_grip(ui: &egui::Ui, leaves: &[egui::Rect]) {
    use symphony_ui::motion;
    // What's being dragged: which kinds of gap (vertical, horizontal), and
    // where the grip was. While dragging, the grip stays on the nearest gap
    // of that kind even when a fast pointer runs ahead of the divider, so it
    // never blinks off mid-drag.
    #[derive(Clone, Copy, Default)]
    struct Grip {
        held: Option<(bool, bool)>,
        shapes: [Option<egui::Rect>; 2],
    }
    let id = egui::Id::unique("symphony-resize-grip-state");
    let mut grip: Grip = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let (down, pressed) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed()));
    if !down {
        grip.held = None;
    }
    let pointer = ui.ctx().pointer_hover_pos();
    let covered = pointer.is_some_and(|p| {
        ui.ctx()
            .layer_id_at(p)
            .is_some_and(|layer| layer != ui.layer_id())
    });
    let gap = theme::GUTTER * 2.0 + 2.0;
    // While held, look much further along the drag axis.
    let reach = if grip.held.is_some() { 80.0 } else { 3.0 };
    let mut vertical: Option<(f32, egui::Rect)> = None;
    let mut horizontal: Option<(f32, egui::Rect)> = None;
    if let (Some(p), false) = (pointer, covered) {
        for a in leaves {
            for b in leaves {
                let dx = b.left() - a.right();
                let (top, bottom) = (a.top().max(b.top()), a.bottom().min(b.bottom()));
                if dx > 0.0 && dx <= gap && bottom > top {
                    let r = egui::Rect::from_x_y_ranges(a.right()..=b.left(), top..=bottom);
                    let d = (p.x - r.center().x).abs();
                    if r.expand2(egui::vec2(reach, gap)).contains(p)
                        && vertical.is_none_or(|(best, _)| d < best)
                    {
                        vertical = Some((d, r));
                    }
                }
                let dy = b.top() - a.bottom();
                let (left, right) = (a.left().max(b.left()), a.right().min(b.right()));
                if dy > 0.0 && dy <= gap && right > left {
                    let r = egui::Rect::from_x_y_ranges(left..=right, a.bottom()..=b.top());
                    let d = (p.y - r.center().y).abs();
                    if r.expand2(egui::vec2(gap, reach)).contains(p)
                        && horizontal.is_none_or(|(best, _)| d < best)
                    {
                        horizontal = Some((d, r));
                    }
                }
            }
        }
    }
    let (mut vertical, mut horizontal) = (vertical.map(|v| v.1), horizontal.map(|h| h.1));
    if let Some((v, h)) = grip.held {
        // Only the kinds being dragged.
        vertical = vertical.filter(|_| v);
        horizontal = horizontal.filter(|_| h);
    } else if let Some(p) = pointer {
        // Not dragging: a single bar shows only right at the gap.
        let near = |r: &egui::Rect| r.expand(3.0).contains(p);
        if vertical.is_some() != horizontal.is_some() {
            vertical = vertical.filter(near);
            horizontal = horizontal.filter(near);
        }
    }
    if pressed && grip.held.is_none() && (vertical.is_some() || horizontal.is_some()) {
        grip.held = Some((vertical.is_some(), horizontal.is_some()));
    }
    let shapes: [Option<egui::Rect>; 2] = match (vertical, horizontal) {
        // A crossing: a small cross, since dragging here moves both ways.
        (Some(v), Some(h)) => {
            let c = egui::pos2(v.center().x, h.center().y);
            [
                Some(egui::Rect::from_center_size(c, egui::vec2(3.0, 26.0))),
                Some(egui::Rect::from_center_size(c, egui::vec2(26.0, 3.0))),
            ]
        }
        (Some(v), None) => [
            Some(egui::Rect::from_center_size(
                v.center(),
                egui::vec2(3.0, (v.height() - 24.0).max(12.0)),
            )),
            None,
        ],
        (None, Some(h)) => [
            Some(egui::Rect::from_center_size(
                h.center(),
                egui::vec2((h.width() - 24.0).max(12.0), 3.0),
            )),
            None,
        ],
        (None, None) => [None, None],
    };
    let showing = shapes[0].is_some();
    if showing {
        grip.shapes = shapes;
    }
    ui.data_mut(|d| d.insert_temp(id, grip));
    // Fade in and out rather than popping (the last place fades out).
    let shown = motion::presence(ui.ctx(), id.with("shown"), showing);
    if shown <= 0.0 {
        return;
    }
    let colour = if grip.held.is_some() {
        theme::ACCENT_SELECT
    } else {
        theme::TEXT_SECONDARY.gamma_multiply(0.7)
    }
    .gamma_multiply(shown);
    for r in grip.shapes.into_iter().flatten() {
        ui.painter().rect_filled(r, 1.5, colour);
    }
}

fn tool_icon(t: Tool) -> Icon {
    match t {
        Tool::Select => Icon::Select,
        Tool::Transform => Icon::Transform,
        Tool::Brush => Icon::Brush,
        Tool::Line => Icon::Line,
        Tool::Text => Icon::Text,
        Tool::Pencil => Icon::Pencil,
        Tool::Eraser => Icon::Eraser,
        Tool::Paint => Icon::Paint,
        Tool::CloseGap => Icon::CloseGap,
        Tool::Dropper => Icon::Dropper,
        Tool::LineEditor => Icon::LineEdit,
        Tool::Hand => Icon::Hand,
        Tool::Guides => Icon::Guides,
        Tool::Zoom => Icon::Zoom,
    }
}

/// The Line button's icon for the shape it draws.
fn line_shape_icon(shape: session::LineShape) -> Icon {
    match shape {
        session::LineShape::Line => Icon::Line,
        session::LineShape::Ellipse => Icon::Ellipse,
        session::LineShape::Rectangle => Icon::Rectangle,
        session::LineShape::Triangle => Icon::Triangle,
    }
}

/// The Tools toolbar, the most used first (Tristan, 2026-12-16): drawing
/// and erasing, then selecting and colour, then the rest, with the view
/// tools last.
const DEFAULT_TOOLS: [Tool; 13] = [
    Tool::Brush,
    Tool::Eraser,
    Tool::Select,
    Tool::Transform,
    Tool::Paint,
    Tool::Line,
    Tool::Dropper,
    Tool::LineEditor,
    Tool::CloseGap,
    Tool::Text,
    Tool::Guides,
    Tool::Hand,
    Tool::Zoom,
];

/// A saved toolbar order (tool ids) as tools: unknown ids are dropped,
/// and tools added since go where the default order puts them.
fn tool_order_from(ids: &[String]) -> Vec<Tool> {
    let mut order: Vec<Tool> = ids
        .iter()
        .filter_map(|id| {
            DEFAULT_TOOLS
                .into_iter()
                .find(|&t| tool_action(t).id() == id.as_str())
        })
        .collect();
    order.dedup();
    for (i, t) in DEFAULT_TOOLS.into_iter().enumerate() {
        if !order.contains(&t) {
            order.insert(i.min(order.len()), t);
        }
    }
    order
}

/// Move `tool` to `to` in `order` (an index in the order without it).
fn move_tool(order: &mut Vec<Tool>, tool: Tool, to: usize) {
    if let Some(from) = order.iter().position(|&t| t == tool) {
        order.remove(from);
        order.insert(to.min(order.len()), tool);
    }
}

fn tool_action(t: Tool) -> Action {
    match t {
        Tool::Select => Action::ToolSelect,
        Tool::Transform => Action::ToolTransform,
        Tool::Brush => Action::ToolBrush,
        Tool::Line => Action::ToolLine,
        Tool::Text => Action::ToolText,
        Tool::Pencil => Action::ToolPencil,
        Tool::Eraser => Action::ToolEraser,
        Tool::Paint => Action::ToolPaint,
        Tool::CloseGap => Action::ToolCloseGap,
        Tool::Dropper => Action::ToolDropper,
        Tool::LineEditor => Action::ToolLineEditor,
        Tool::Hand => Action::ToolHand,
        Tool::Guides => Action::ToolGuides,
        Tool::Zoom => Action::ToolZoom,
    }
}

fn save_project(scene: &Scene, path: &std::path::Path, create: bool) -> Result<(), String> {
    // Pixel paint tiles still being written would be missing from the
    // project's media: wait for them (they take milliseconds).
    symphony_render::paint::flush();
    if create {
        std::fs::create_dir(path)
            .map_err(|e| format!("Couldn’t create the project folder ({e})."))?;
    }
    symphony_io::save(scene, path).map_err(|e| e.0)
}

/// A QR code for `text`, dark on white with a quiet margin, as a texture.
fn qr_texture(ctx: &egui::Context, text: &str) -> egui::TextureHandle {
    // Nearest: modules stay crisp when scaled up.
    ctx.load_texture("pairing-qr", qr_image(text), egui::TextureOptions::NEAREST)
}

/// The pairing QR code as a PNG, 8 pixels a module, for the phone test's
/// "scan the code" step (`SYMPHONY_SHOT_QR`, scripts/remote-browser.sh).
fn save_qr(text: &str, path: &std::path::Path) -> Result<(), String> {
    const SCALE: u32 = 8;
    let qr = qr_image(text);
    let [w, h] = qr.size.map(|v| v as u32);
    let png = image::GrayImage::from_fn(w * SCALE, h * SCALE, |x, y| {
        let c = qr.pixels[(y / SCALE * w + x / SCALE) as usize];
        image::Luma([c.r()])
    });
    png.save(path).map_err(|e| e.to_string())
}

/// A QR code for `text`, dark on white with a quiet margin.
fn qr_image(text: &str) -> egui::ColorImage {
    let code = qrcode::QrCode::new(text.as_bytes())
        .unwrap_or_else(|_| qrcode::QrCode::new(b"symphony").expect("a short text fits"));
    let width = code.width();
    let colours = code.to_colors();
    const MARGIN: usize = 4;
    let side = width + 2 * MARGIN;
    let mut pixels = vec![egui::Color32::WHITE; side * side];
    for (i, c) in colours.iter().enumerate() {
        if *c == qrcode::Color::Dark {
            let (x, y) = (i % width + MARGIN, i / width + MARGIN);
            pixels[y * side + x] = egui::Color32::BLACK;
        }
    }
    egui::ColorImage {
        size: [side, side],
        pixels,
        ..Default::default()
    }
}

/// Record a made-up time-lapse of `s` being drawn, for screenshots.
fn shot_timelapse(s: &mut Session, store: &std::path::Path) {
    let link = symphony_core::doc::TimelapseLink {
        id: "5c0e5c0e5c0e5c0e".into(),
        paused: false,
    };
    let Some(folder) = timelapse::folder(Some(store), None, &link) else {
        return;
    };
    let _ = std::fs::remove_dir_all(&folder);
    let Ok(mut w) =
        symphony_render::timelapse::Writer::open(&folder.join(symphony_render::timelapse::FILE))
    else {
        return;
    };
    const STEPS: usize = 40;
    let (width, height) = (960, 540);
    for k in 1..=STEPS {
        let mut scene = s.doc.clone();
        for d in scene.drawings.values_mut() {
            let keep = (d.strokes.len() * k).div_ceil(STEPS);
            d.strokes.truncate(keep);
        }
        if let Some(p) = symphony_render::render_frame(&scene, s.frame, width, height) {
            let _ = w.add(&p);
        }
    }
    s.doc.timelapse = Some(link);
}

/// The time-lapse recorder. Screenshot runs never record into the
/// artist's own folder: only with SYMPHONY_SHOT_TIMELAPSE=<folder>, there.
fn timelapse_recorder(on: bool) -> timelapse::Recorder {
    if std::env::var_os("SYMPHONY_SCREENSHOT").is_some() {
        let dir = std::env::var_os("SYMPHONY_SHOT_TIMELAPSE").map(PathBuf::from);
        return timelapse::Recorder::new(dir.is_some(), dir);
    }
    timelapse::Recorder::new(on, timelapse::default_store())
}

/// Where downloaded assisted-tool models live (docs/AI-POLICY.md).
fn models_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Symphony").join("models"))
}

fn recovery_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Symphony").join("recovery"))
}

impl SymphonyApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        #[cfg(target_os = "macos")]
        app_icon::set_dock_icon();
        theme::apply(&cc.egui_ctx);
        if let Some(dir) = models_dir() {
            symphony_assist::set_dir(dir);
        }
        // Search looks in the guide once this is built (off the UI thread).
        guide_search::warm();
        // Dark window frame on every OS (DESIGN D12.3).
        cc.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
        let pen = match PenInput::attach(cc) {
            Ok(p) => {
                let ctx = cc.egui_ctx.clone();
                p.set_waker(move || ctx.request_repaint());
                Some(p)
            }
            Err(e) => {
                eprintln!("Pen input: {e}. Falling back to mouse.");
                None
            }
        };
        let saved: Option<Saved> = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY));
        let layers_view = saved.as_ref().is_some_and(|saved| saved.layers_view);
        let wallpaper_blur = saved.as_ref().map_or(0, |saved| saved.wallpaper_blur);
        let mut wallpaper_choice = saved
            .as_ref()
            .map(|s| s.wallpaper.clone())
            .unwrap_or_default();
        if std::env::var_os("SYMPHONY_SCREENSHOT").is_some() {
            wallpaper_choice = match std::env::var("SYMPHONY_SHOT_WALLPAPER").as_deref() {
                Ok("Plain") => wallpaper::Choice::Plain,
                Ok("Studio") => wallpaper::Choice::Studio,
                Ok("Dusk") => wallpaper::Choice::Dusk,
                Ok("Camera") => wallpaper::Choice::Camera,
                Ok("Custom") => std::env::var_os("SYMPHONY_SHOT_WALLPAPER_FILE")
                    .map_or(wallpaper::Choice::Plain, |path| {
                        wallpaper::Choice::Custom(path.into())
                    }),
                _ => wallpaper::Choice::Black,
            };
        }
        let recent_projects = if std::env::var_os("SYMPHONY_SCREENSHOT").is_some()
            && std::env::var("SYMPHONY_SHOT_WELCOME").as_deref() == Ok("recent")
        {
            [
                "Episode 2/Scene 03/Walk",
                "Episode 1/Scene 03/Walk",
                "Tests/Ink",
                "Scene 04/Closeup",
                "Scene 01/Opening",
            ]
            .into_iter()
            .map(|path| PathBuf::from(format!("{path}.symphony")))
            .collect()
        } else {
            saved
                .as_ref()
                .map(|s| s.recent_projects.clone())
                .unwrap_or_default()
        };
        let interface_animations = saved.as_ref().is_none_or(|s| s.interface_animations);
        let interface_effects = saved.as_ref().is_none_or(|s| s.interface_effects);
        let follow_display = saved.as_ref().is_none_or(|s| s.follow_display);
        let window_menus = saved.as_ref().is_some_and(|s| s.window_menus);
        let display = display_preferences::Display::system(follow_display);
        display.apply(&cc.egui_ctx, interface_effects, interface_animations);
        let brush_size_cursor = saved.as_ref().is_none_or(|s| s.brush_size_cursor);
        let apply_mode = saved.as_ref().map(|s| s.apply_mode).unwrap_or_default();
        let overlay_underlay = saved.as_ref().is_some_and(|s| s.overlay_underlay);
        let size_follows_zoom = saved.as_ref().is_some_and(|s| s.size_follows_zoom);
        let stroke_detail = saved.as_ref().and_then(|s| s.stroke_detail);
        let colours = saved.as_ref().and_then(|s| s.colours);
        let use_openh264 = saved.as_ref().is_none_or(|s| s.use_openh264);
        let record_timelapse = saved.as_ref().is_none_or(|s| s.record_timelapse);
        let mut presets = saved
            .as_ref()
            .and_then(|s| s.presets.clone())
            .unwrap_or_default();
        presets.upgrade_builtin_brushes();
        let search_uses = saved
            .as_ref()
            .map(|s| s.search_uses.clone())
            .unwrap_or_default();
        let tool_dock = saved
            .as_ref()
            .map_or(ToolDock::Left, |saved| saved.tool_dock);
        let tool_order = saved.as_ref().map_or_else(
            || DEFAULT_TOOLS.to_vec(),
            |saved| tool_order_from(&saved.tool_order),
        );
        let import_options = saved
            .as_ref()
            .and_then(|s| s.import_options)
            .unwrap_or_default();
        keymap::set_remaps(saved.as_ref().map(|s| s.remaps.clone()).unwrap_or_default());
        let saved_devices = saved
            .as_ref()
            .map(|s| s.devices.clone())
            .unwrap_or_default();
        let devices_stopped = saved.as_ref().is_some_and(|s| s.devices_stopped);
        let mut remote = remote::Remote::with_devices(saved_devices);
        // Paired devices reconnect by themselves: listen from the start,
        // unless the artist stopped it. Never in screenshot or test runs.
        if !devices_stopped
            && !remote.devices.is_empty()
            && std::env::var_os("SYMPHONY_SCREENSHOT").is_none()
        {
            let waker = cc.egui_ctx.clone();
            if let Err(e) =
                remote.start_at_launch(std::sync::Arc::new(move || waker.request_repaint()))
            {
                remote.notice = Some((e, std::time::Instant::now()));
            }
        }
        if let Some(file) = saved.as_ref().and_then(|s| s.depth_model.clone()) {
            symphony_assist::choose_depth(&file);
        }
        let (mut workspace, mut layouts, profile, use_no_ai, gamma) = match saved {
            Some(s) => (
                s.workspace,
                s.layouts,
                s.profile,
                s.use_no_ai,
                s.pressure_gamma,
            ),
            None => (
                Workspace::Default,
                Vec::new(),
                Profile::Symphony,
                true,
                None,
            ),
        };
        // Screenshot runs can pick a profile: SYMPHONY_SHOT_PROFILE=Symphony.
        let profile = match std::env::var("SYMPHONY_SHOT_PROFILE").as_deref() {
            Ok("Symphony") => Profile::Symphony,
            Ok("Harmony") => Profile::Harmony,
            _ => profile,
        };
        for ws in Workspace::ALL {
            if !layouts.iter().any(|(w, _)| *w == ws) {
                layouts.push((ws, ws.preset()));
            }
        }
        let shot = shot::Shot::from_env();
        let layers_view = if shot.is_some() {
            std::env::var("SYMPHONY_SHOT_PANELS").map_or(layers_view, |v| v == "Layers")
        } else {
            layers_view
        };
        // Screenshot runs never show a crash prompt.
        let crash_offer = shot.is_none().then(crash::pending).flatten();
        let shot_recover = shot.is_some() && std::env::var_os("SYMPHONY_SHOT_RECOVER").is_some();
        let demo = shot.is_some() && std::env::var_os("SYMPHONY_SHOT_EMPTY").is_none();
        let perf_scene = std::env::var_os("SYMPHONY_PERF_SCENE").is_some();
        let mut s = if perf_scene {
            perf::heavy_scene()
        } else if shot.is_some() && std::env::var_os("SYMPHONY_SHOT_BALL").is_some() {
            Session::showcase_ball()
        } else if shot.is_some() && std::env::var_os("SYMPHONY_SHOT_RIG").is_some() {
            // SYMPHONY_SHOT_RIG: the website's smart-rig demo (planted feet).
            Session::showcase_rig()
        } else if demo || std::env::var_os("SYMPHONY_DEMO_ART").is_some() {
            Session::demo()
        } else {
            Session::new_scene()
        };
        if std::env::var_os("SYMPHONY_PERF_PLAY").is_some() {
            s.playing = true;
        }
        if let Some(art) = workspace.preferred_art() {
            s.set_art(art);
        }
        if let Some(g) = gamma {
            s.pressure_gamma = g;
        }
        s.brush_size_cursor = brush_size_cursor;
        s.apply_mode = apply_mode;
        s.overlay_underlay = overlay_underlay;
        s.size_follows_zoom = size_follows_zoom;
        if let Some(d) = stroke_detail {
            s.stroke_detail = d.clamp(0.1, 1.0);
        }
        if let Some(c) = colours {
            s.colours = c;
        }
        // Screenshots use fresh presets, so design reviews are repeatable.
        if shot.is_some() {
            layouts = Workspace::ALL.iter().map(|w| (*w, w.preset())).collect();
            if let Ok(name) = std::env::var("SYMPHONY_WORKSPACE") {
                if let Some(w) = Workspace::ALL
                    .into_iter()
                    .find(|w| format!("{w:?}") == name)
                {
                    workspace = w;
                }
            }
            // Compare every dockable view in a short split and a wide one.
            if let Ok(review) = std::env::var("SYMPHONY_SHOT_REVIEW") {
                use View::*;
                let (views, split) = match review.as_str() {
                    "art" => ([Drawing, Timeline, ToolProperties, Colour], 0.76),
                    "curves" => ([Function, Xsheet, LayerProperties, UndoHistory], 0.65),
                    "resources" => ([Manual, Reference, Library, NodeLibrary], 0.7),
                    "stage" => ([Camera, Node, Multiplane, ColourLab], 0.5),
                    _ => panic!("unknown review layout"),
                };
                workspace = Workspace::Default;
                let mut dock = DockState::new(vec![views[0]]);
                let tree = dock.main_surface_mut();
                let [left, right] =
                    tree.split_right(egui_dock::NodeIndex::root(), split, vec![views[2]]);
                tree.split_below(left, 0.5, vec![views[1]]);
                tree.split_below(right, 0.5, vec![views[3]]);
                if let Some((_, layout)) = layouts.iter_mut().find(|(w, _)| *w == workspace) {
                    *layout = dock;
                }
            }
            // SYMPHONY_SHOT_PAINT: the Paint tool with a protected colour,
            // to review the paint options and the protection marker.
            // Bring a named tab to the front for design review.
            if let Ok(name) = std::env::var("SYMPHONY_SHOT_VIEW") {
                if let Some(view) = View::ALL.into_iter().find(|view| view.title() == name) {
                    for (_, dock) in layouts.iter_mut() {
                        if let Some(found) = dock.find_tab(&view) {
                            let _ = dock.set_active_tab(found);
                            if std::env::var_os("SYMPHONY_SHOT_PANELS").is_some() {
                                if let Some(props) = dock.find_tab(&View::LayerProperties) {
                                    let _ = dock.set_active_tab(props);
                                }
                            }
                        }
                    }
                }
            }
            // SYMPHONY_SHOT_BARS=<aspect>,<radius>: black bars, for review.
            if let Ok(v) = std::env::var("SYMPHONY_SHOT_BARS") {
                let mut it = v.split(',').map(|x| x.trim().parse::<f32>().unwrap_or(0.0));
                s.doc.settings.bars = symphony_core::doc::Bars {
                    on: true,
                    aspect: it.next().unwrap_or(0.0),
                    radius: it.next().unwrap_or(0.0),
                };
            }
            // SYMPHONY_SHOT_RANGE: a playback range (frames 10 to 30).
            if std::env::var_os("SYMPHONY_SHOT_RANGE").is_some() {
                s.play_range = Some((10, 30));
            }
            // SYMPHONY_SHOT_LIGHT: onion skin and light table on, for review.
            if std::env::var_os("SYMPHONY_SHOT_LIGHT").is_some() {
                s.onion.on = true;
                s.light_table = true;
            }
            // SYMPHONY_SHOT_TOOL=Brush|Pencil: review that tool's properties.
            match std::env::var("SYMPHONY_SHOT_TOOL").as_deref() {
                Ok("Brush") => s.tool = Tool::Brush,
                Ok("Pencil") => s.tool = Tool::Pencil,
                Ok("Eraser") => s.tool = Tool::Eraser,
                Ok("Text") => s.tool = Tool::Text,
                // Pixel art: the Pixel brush on a size-8 grid, with a ring
                // and a cross painted (zoom in to see the grid).
                Ok("PixelArt") => {
                    s.tool = Tool::Brush;
                    s.pixel_brush = true;
                    let texture = symphony_core::stroke::StrokeTexture {
                        spacing: 0.1,
                        ..Default::default()
                    };
                    s.brush.texture = Some(texture);
                    s.doc.settings.pixel_art.on = true;
                    s.doc.settings.pixel_art.size = 8;
                    let point = |x: f32, y: f32| symphony_core::stroke::Point {
                        x,
                        y,
                        pressure: 1.0,
                        width_offset: 0.0,
                        pen: Default::default(),
                    };
                    let ring: Vec<_> = (0..=48)
                        .map(|i| {
                            let a = i as f32 / 48.0 * std::f32::consts::TAU;
                            point(90.0 * a.cos(), 90.0 * a.sin())
                        })
                        .collect();
                    for points in [
                        ring,
                        vec![point(-150.0, 120.0), point(150.0, -40.0)],
                        vec![point(-40.0, -150.0), point(10.0, 150.0)],
                    ] {
                        let mut st = s.new_demo_stroke(1.0);
                        st.texture = Some(texture);
                        st.points = points;
                        s.paint_stroke(s.selected, s.frame, st);
                    }
                }
                // A two-point guide with its handles; GuidesNew: none yet,
                // so the types show.
                Ok(name @ ("Guides" | "GuidesNew")) => {
                    use symphony_core::guide::{Guide, GuideKind};
                    s.tool = Tool::Guides;
                    if name == "Guides" {
                        let (w, h) = (s.doc.settings.width as f32, s.doc.settings.height as f32);
                        let f = s.guide_focal();
                        // SYMPHONY_SHOT_GUIDE: which kind, by its title.
                        let kind = std::env::var("SYMPHONY_SHOT_GUIDE")
                            .ok()
                            .and_then(|t| GuideKind::ALL.into_iter().find(|k| k.title() == t))
                            .unwrap_or(GuideKind::TwoPoint);
                        let mut g = Guide::new(kind, w, h, f);
                        if kind == GuideKind::Symmetry {
                            g.mirror = symphony_core::guide::Mirror::Radial;
                            g.mirrored = true;
                        }
                        s.doc.guides.list = vec![g];
                    }
                }
                // The Line tool's shapes, with one of each drawn.
                Ok(name @ ("Ellipse" | "Rectangle" | "Triangle")) => {
                    use session::LineShape;
                    s.tool = Tool::Line;
                    s.line_shape = LineShape::ALL
                        .into_iter()
                        .find(|shape| shape.title() == name)
                        .unwrap_or_default();
                    s.add_layer();
                    let layer = s.selected;
                    for (shape, a, b) in [
                        (LineShape::Ellipse, [-560.0, -170.0], [-260.0, 130.0]),
                        (LineShape::Rectangle, [-170.0, -150.0], [170.0, 110.0]),
                        (LineShape::Triangle, [260.0, -170.0], [560.0, 0.0]),
                    ] {
                        let even = shape != LineShape::Rectangle;
                        let mut stroke = s.new_demo_stroke(14.0);
                        stroke.points = views::camera::shape_points(shape, a, b, even, 6.0);
                        s.commit_stroke(layer, 1, stroke);
                    }
                    s.history.clear();
                }
                // A pixel brush, with a few soft strokes painted.
                Ok("Pixel") => {
                    s.tool = Tool::Brush;
                    s.pixel_brush = true;
                    s.brush.texture = Some(symphony_core::stroke::StrokeTexture {
                        spacing: 0.08,
                        ..Default::default()
                    });
                    s.add_layer();
                    let layer = s.selected;
                    let swatches: Vec<_> = s.doc.palette.swatches.iter().map(|w| w.id).collect();
                    for (row, width) in [(0usize, 60.0f32), (1, 34.0), (2, 18.0)] {
                        let mut stroke = s.new_demo_stroke(width);
                        stroke.min_width = width * 0.25;
                        stroke.swatch = swatches[(row * 2 + 1) % swatches.len()];
                        stroke.texture = s.brush.texture;
                        stroke.points = (0..=60)
                            .map(|i| {
                                let t = i as f32 / 60.0;
                                symphony_core::stroke::Point {
                                    x: -600.0 + 1200.0 * t,
                                    y: -220.0 + row as f32 * 200.0 + (t * 9.0).sin() * 60.0,
                                    pressure: (t * std::f32::consts::PI).sin(),
                                    width_offset: 0.0,
                                    pen: Default::default(),
                                }
                            })
                            .collect();
                        s.paint_stroke(layer, 1, stroke);
                    }
                    s.history.clear();
                }
                _ => {}
            }
            // SYMPHONY_SHOT_TEXT=<words>: type them with the Text tool.
            if let Ok(words) = std::env::var("SYMPHONY_SHOT_TEXT") {
                s.text_style.size = 140.0;
                s.text_style.bold = true;
                let (layer, frame) = (s.selected, s.frame);
                s.add_text(layer, frame, [-520.0, -380.0], &words);
            }
            // SYMPHONY_SHOT_CODE: a code node (the Vignette example) after
            // the selected layer, selected, with its code editor open.
            // =mistake misspells a call in it.
            if std::env::var_os("SYMPHONY_SHOT_CODE").is_some() {
                if let Some(node) = s.doc.layers.get(s.selected).map(|l| l.node) {
                    // =spotlight: the example with a point, sections and a menu.
                    // =spotlight-editor: the same, with its code open too.
                    let mode = std::env::var("SYMPHONY_SHOT_CODE").unwrap_or_default();
                    let spotlight = mode.starts_with("spotlight");
                    // The spotlight lights the whole frame: after the Composite.
                    let node = if spotlight { s.doc.composite } else { node };
                    // =invert: Invert on the layer, to see code in the Camera view.
                    let example = match mode.as_str() {
                        _ if spotlight => 7,
                        "invert" => 1,
                        _ => 2,
                    };
                    let mut source = symphony_code::EXAMPLES[example].1.to_owned();
                    // =mistake: a misspelt call, to show how errors look.
                    if std::env::var("SYMPHONY_SHOT_CODE").is_ok_and(|v| v == "mistake") {
                        source = source.replacen("smoothstep", "smothstep", 1);
                    }
                    let name = if spotlight { "Spotlight" } else { "Vignette" };
                    let code = s.doc.graph.add(name, views::node::code_node(&source));
                    let out = s.doc.graph.links().iter().find(|l| l.from == node).copied();
                    if let Some(out) = out {
                        s.doc.graph.connect(code, out.to, out.port);
                    }
                    s.doc.graph.connect(node, code, 0);
                    s.select_graph_node(code, false);
                    if spotlight {
                        // Its centre is a handle on the picture.
                        s.fit_tool_to_context();
                    }
                    if mode != "spotlight" {
                        s.code_editor = Some(session::CodeTarget::Node(code));
                    }
                }
            }
            // SYMPHONY_SHOT_BOOKMARKS: three bookmarks, one a range, in the
            // Timeline's ruler.
            if std::env::var_os("SYMPHONY_SHOT_BOOKMARKS").is_some() {
                for (name, start, end, colour) in [
                    ("Anticipation", 4, 9, None),
                    ("Hit", 14, 14, Some([232, 106, 98])),
                    ("Settle", 22, 34, Some([98, 196, 132])),
                ] {
                    let id = s.doc.ids.fresh();
                    s.doc.bookmarks.push(symphony_core::doc::Bookmark {
                        id,
                        name: name.into(),
                        start,
                        end,
                        colour,
                        notes: String::new(),
                    });
                }
            }
            // SYMPHONY_SHOT_TWEEN: the first layer's drawing as a key, a
            // second key at frame 9 (turned, moved, squashed), in-betweens on
            // twos, onion skin on, at frame 5. =match opens the match editor.
            if std::env::var_os("SYMPHONY_SHOT_TWEEN").is_some() {
                if let Some(a) = s.doc.exposed(0, 1) {
                    let column = s.doc.layers[0].column;
                    let mut b = s.doc.make_drawing(column);
                    if let Some(key) = s.doc.drawings.get(&a) {
                        b.strokes = key.strokes.clone();
                        b.fills = key.fills.clone();
                    }
                    let (sin, cos) = 0.5f32.sin_cos();
                    let turn = |[x, y]: [f32; 2]| {
                        [x * cos - y * sin + 260.0, (x * sin + y * cos) * 0.8 + 40.0]
                    };
                    for st in &mut b.strokes {
                        st.id = s.doc.ids.fresh();
                        for p in &mut st.points {
                            [p.x, p.y] = turn([p.x, p.y]);
                        }
                    }
                    for f in &mut b.fills {
                        f.id = s.doc.ids.fresh();
                        f.linked = None;
                        for c in &mut f.contours {
                            for p in c.iter_mut() {
                                *p = turn(*p);
                            }
                        }
                    }
                    let id = b.id;
                    s.doc.drawings.insert(id, b);
                    if let Some(col) = s.doc.xsheet.column_mut(column) {
                        for f in 1..=8 {
                            col.set(f, Some(a));
                        }
                        col.set(9, Some(id));
                        col.set(10, Some(id));
                    }
                    s.selected = 0;
                    s.frame = 1;
                    if let Err(e) = s.make_inbetweens(2) {
                        eprintln!("{e}");
                    }
                    s.frame = 5;
                    s.onion.on = true;
                    // =match: with the match editor open.
                    if std::env::var("SYMPHONY_SHOT_TWEEN").is_ok_and(|v| v == "match") {
                        if let Err(e) = s.open_matches() {
                            eprintln!("{e}");
                        }
                    }
                }
            }
            // SYMPHONY_SHOT_MOTION: a Bounce and a Pendulum on a peg over
            // the selected layer, selected, on a frame mid-hop.
            if std::env::var_os("SYMPHONY_SHOT_MOTION").is_some() {
                if let Some(node) = s.doc.layers.get(s.selected).map(|l| l.node) {
                    let mut kind = views::node::motion_pegs().nth(2).expect("Bounce");
                    // =linked: a Spring and a Look at instead.
                    let linked = std::env::var("SYMPHONY_SHOT_MOTION").is_ok_and(|v| v == "linked");
                    if let symphony_core::graph::NodeKind::Peg(p) = &mut kind {
                        use symphony_core::motion::Motion;
                        let mode = std::env::var("SYMPHONY_SHOT_MOTION").unwrap_or_default();
                        // =code: the Float example as a Code motion, its code open.
                        if mode == "code" {
                            let mut m = Motion::code();
                            if let symphony_core::motion::MotionKind::Code(c) = &mut m.kind {
                                c.source = symphony_code::MOTION_EXAMPLES[1].1.to_owned();
                            }
                            p.motions = vec![m];
                        // =shake: a Shake and a Bounce.
                        } else if mode == "shake" {
                            p.motions.insert(0, Motion::defaults()[0].clone());
                        } else if linked {
                            let [spring, _, look] = Motion::linked_defaults();
                            p.motions = vec![spring, look];
                        } else {
                            p.motions.push(Motion::defaults()[3].clone());
                        }
                    }
                    views::node::insert_near(&mut s, node, kind);
                    if let Some(peg) = s.doc.graph.input(node, 0) {
                        s.select_graph_node(peg, false);
                        if std::env::var("SYMPHONY_SHOT_MOTION").is_ok_and(|v| v == "code") {
                            s.code_editor = Some(session::CodeTarget::Motion(peg, 0));
                        }
                    }
                    s.frame = 5;
                }
            }
            // SYMPHONY_SHOT_WARP: a Mesh Warp on the selected layer with
            // its middle pulled, selected for editing.
            if std::env::var_os("SYMPHONY_SHOT_WARP").is_some() {
                if let Some(node) = s.doc.layers.get(s.selected).map(|l| l.node) {
                    let (w, h) = (s.doc.settings.width, s.doc.settings.height);
                    views::node::insert_near(&mut s, node, views::node::mesh_warp(w, h));
                    let points = std::env::var("SYMPHONY_SHOT_WARP").is_ok_and(|v| v == "points");
                    // The artwork's box, for placing points on it.
                    let bounds = s
                        .doc
                        .exposed(s.selected, s.frame)
                        .and_then(|d| s.doc.drawings.get(&d))
                        .and_then(|d| symphony_vector::bounds_of(&d.strokes));
                    if let Some(id) = s.doc.graph.input(node, 0) {
                        if let Some(n) = s.doc.graph.node_mut(id) {
                            if let symphony_core::graph::NodeKind::MeshWarp(m) = &mut n.kind {
                                if let (true, Some((lo, hi))) = (points, bounds) {
                                    let cx = (lo[0] + hi[0]) / 2.0;
                                    m.kind = symphony_core::warp::WarpKind::Points;
                                    m.lines = symphony_core::warp::WarpLines::Shape;
                                    m.pins = vec![[cx, hi[1] - 4.0], [cx, lo[1] + 4.0]];
                                    m.pin_moves = vec![
                                        [
                                            symphony_core::anim::Value::Constant(0.0),
                                            symphony_core::anim::Value::Constant(0.0),
                                        ];
                                        2
                                    ];
                                } else {
                                    m.points[12] = [
                                        symphony_core::anim::Value::Constant(90.0),
                                        symphony_core::anim::Value::Constant(-120.0),
                                    ];
                                }
                            }
                        }
                        s.select_graph_node(id, false);
                        s.fit_tool_to_context();
                        if points && views::warp_edit::build_mesh(&mut s, id).is_ok() {
                            if let Some(n) = s.doc.graph.node_mut(id) {
                                if let symphony_core::graph::NodeKind::MeshWarp(m) = &mut n.kind {
                                    m.pin_moves[1] = [
                                        symphony_core::anim::Value::Constant(140.0),
                                        symphony_core::anim::Value::Constant(30.0),
                                    ];
                                }
                            }
                        }
                    }
                }
            }
            // SYMPHONY_SHOT_CHART: two Smart Charts, one selected on an
            // in-between frame, for reviewing the overlay.
            if std::env::var_os("SYMPHONY_SHOT_CHART").is_some() {
                use symphony_core::chart::{Chart, Role};
                let mut nodes = views::node::NodeViewState::default();
                let mut add = |s: &mut Session, pts: &[(u32, [f32; 2])], ease: bool| {
                    let mut c = Chart::default();
                    for &(f, p) in pts {
                        c.set_point(f, p, Role::Key);
                    }
                    if ease {
                        for p in &mut c.points {
                            p.timing.ease_out = 0.8;
                            p.timing.ease_in = 0.8;
                        }
                    }
                    views::node::add_from_search(
                        s,
                        &mut nodes,
                        symphony_core::graph::NodeKind::Chart(Box::new(c)),
                    );
                    s.selected_node
                };
                add(
                    &mut s,
                    &[
                        (1, [-520.0, 260.0]),
                        (9, [-80.0, 40.0]),
                        (17, [480.0, 220.0]),
                    ],
                    false,
                );
                let main = add(
                    &mut s,
                    &[
                        (1, [-620.0, 120.0]),
                        (7, [-240.0, -300.0]),
                        (13, [220.0, -180.0]),
                        (19, [600.0, 160.0]),
                    ],
                    true,
                );
                // =follow: the layer rides a third chart that starts on it.
                let follow = std::env::var("SYMPHONY_SHOT_CHART").is_ok_and(|v| v == "follow");
                let main = if follow {
                    let id = add(
                        &mut s,
                        &[(1, [0.0, 0.0]), (8, [300.0, -200.0]), (15, [560.0, 40.0])],
                        true,
                    );
                    if let Some(id) = id {
                        s.set_layer_chart(s.selected, Some(id));
                    }
                    id
                } else {
                    main
                };
                // =drawn: the main chart's first stretch drawn by hand.
                let drawn = std::env::var("SYMPHONY_SHOT_CHART").is_ok_and(|v| v == "drawn");
                if let (Some(id), true) = (main, drawn) {
                    let stroke: Vec<[f32; 2]> = (0..=60)
                        .map(|i| {
                            let t = i as f32 / 60.0;
                            [
                                -620.0 + t * 380.0 + (t * std::f32::consts::TAU).sin() * 90.0,
                                120.0 - t * 420.0 + (t * 3.0 * std::f32::consts::PI).sin() * 60.0,
                            ]
                        })
                        .collect();
                    views::chart_edit::edit(&mut s, id, "Draw chart path", None, |c| {
                        if let Some(first) = c.points.first().map(|p| p.id) {
                            c.set_drawn(first, &stroke);
                        }
                    });
                }
                if let Some(id) = main {
                    s.select_graph_node(id, false);
                }
                // =point: on a point's frame, to review its card and handles.
                s.frame = if std::env::var("SYMPHONY_SHOT_CHART")
                    .is_ok_and(|v| v == "point" || v == "pose")
                {
                    7
                } else if follow {
                    11
                } else if drawn {
                    4
                } else {
                    10
                };
            }
            // SYMPHONY_SHOT_BALL[=edit]: the showcase scene's ball follows a
            // bounce chart (slow at the top, sharp at each contact). =edit
            // selects the chart, as while editing it.
            if let Ok(mode) = std::env::var("SYMPHONY_SHOT_BALL") {
                use symphony_core::chart::{Chart, Role, Tangent};
                let mut c = Chart::default();
                let keys = [
                    (1, [-720.0, -200.0], false),
                    (8, [-470.0, 250.0], true),
                    (15, [-190.0, -40.0], false),
                    (21, [70.0, 250.0], true),
                    (27, [300.0, 70.0], false),
                    (32, [500.0, 250.0], true),
                    (36, [640.0, 140.0], false),
                ];
                for (f, p, _) in keys {
                    c.set_point(f, p, Role::Key);
                }
                for p in &mut c.points {
                    let contact = keys.iter().any(|k| k.0 == p.frame && k.2);
                    if contact {
                        p.tangent = Tangent::Corner;
                        p.timing.ease_in = 1.0;
                    } else {
                        // Level at the top of each bounce.
                        p.tangent = Tangent::Manual {
                            before: [-90.0, 0.0],
                            after: [90.0, 0.0],
                        };
                        p.timing.ease_out = 1.0;
                    }
                }
                let mut nodes = views::node::NodeViewState::default();
                views::node::add_from_search(
                    &mut s,
                    &mut nodes,
                    symphony_core::graph::NodeKind::Chart(Box::new(c)),
                );
                if let Some(id) = s.selected_node {
                    s.set_layer_chart(0, Some(id));
                    // =drawn: the first stretch drawn by hand, as a loop.
                    if mode == "drawn" {
                        let stroke: Vec<[f32; 2]> = (0..=80)
                            .map(|i| {
                                let t = i as f32 / 80.0;
                                let a = t * std::f32::consts::TAU;
                                [
                                    -720.0 + t * 250.0 + 150.0 * a.sin(),
                                    -200.0 + t * 450.0 - 150.0 * (1.0 - a.cos()),
                                ]
                            })
                            .collect();
                        views::chart_edit::edit(&mut s, id, "Draw chart path", None, |c| {
                            if let Some(first) = c.points.first().map(|p| p.id) {
                                c.set_drawn(first, &stroke);
                            }
                        });
                    }
                    if mode == "edit" || mode == "drawn" {
                        s.select_graph_node(id, false);
                    } else {
                        s.selected_node = None;
                        s.reveal_node_track = None;
                        s.selected = 0;
                    }
                }
                s.history.clear();
                s.saved_version = s.doc.version;
            }
            // SYMPHONY_SHOT_FRAME=<n>: the playhead's frame.
            if let Some(f) = std::env::var("SYMPHONY_SHOT_FRAME")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
            {
                s.frame = f.max(1);
            }
            if std::env::var_os("SYMPHONY_SHOT_PAINT").is_some() {
                s.tool = Tool::Paint;
                if let Some(id) = s.doc.palette.swatches.get(1).map(|sw| sw.id) {
                    s.toggle_protect_swatch(id);
                }
            }
            // SYMPHONY_SHOT_TIMELAPSE=<folder>: a time-lapse of the scene
            // being drawn (its strokes appearing a few at a time), kept in
            // that folder, with File > Time-lapse open.
            if let Some(dir) = std::env::var_os("SYMPHONY_SHOT_TIMELAPSE") {
                shot_timelapse(&mut s, std::path::Path::new(&dir));
            }
        }
        // SYMPHONY_PERF_VIEW: bring a view to the front (for measuring it,
        // or a screenshot of it).
        if let Ok(name) = std::env::var("SYMPHONY_PERF_VIEW") {
            if let Some(view) = View::ALL.into_iter().find(|view| view.title() == name) {
                for (_, dock) in layouts.iter_mut() {
                    if let Some(found) = dock.find_tab(&view) {
                        let _ = dock.set_active_tab(found);
                    }
                }
            }
        }
        let recovery = recovery_dir().map(Recovery::new);
        // SYMPHONY_PERF_EDITOR: straight into the editor, for measuring it.
        let welcome = ((shot.is_none() && std::env::var_os("SYMPHONY_PERF_EDITOR").is_none())
            || std::env::var_os("SYMPHONY_SHOT_WELCOME").is_some())
        .then(|| welcome::Welcome::new(false));
        let recovery_scan = recovery_dir().filter(|_| shot.is_none()).map(|dir| {
            let (tx, rx) = channel();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Recovery::new(dir).pending_with_times());
                ctx.request_repaint();
            });
            rx
        });
        let mut node_view = node::NodeViewState::default();
        node_view.layers_view = layers_view;
        if shot.is_some()
            && std::env::var_os("SYMPHONY_SHOT_BRANCHES").is_some()
            && s.layer_count() >= 3
        {
            shot::branch_scene(&mut s, &mut node_view);
        }
        let version = s.doc.version;
        // SYMPHONY_SHOT_FOLD=<node name>: that Timeline row folded.
        let mut timing = timing::TimingState::default();
        if let Ok(name) = std::env::var("SYMPHONY_SHOT_FOLD") {
            if let Some((id, _)) = s.doc.graph.nodes().find(|(_, n)| n.name == name) {
                timing.fold(id);
            }
        }
        let review_dialog = shot
            .as_ref()
            .and_then(|_| std::env::var("SYMPHONY_SHOT_DIALOG").ok());
        let mut export = export::ExportDialog::default();
        match review_dialog.as_deref() {
            Some("export") => export.open(symphony_render::Format::Mp4Movie, &s),
            Some("bookmark") => timing.new_bookmark(&s),
            Some("preview") => node::show_render_preview(&mut node_view),
            Some("properties") => node::show_camera_properties(&mut s, &mut node_view),
            _ => {}
        }
        SymphonyApp {
            perf_run: perf::Run::from_env(),
            perf_open: std::env::var_os("SYMPHONY_PERF_OPEN").map(PathBuf::from),
            tool_dock,
            tool_order,
            tool_options_open: review_dialog.as_deref() == Some("tools"),
            save_dialog: std::env::var_os("SYMPHONY_SHOT_SAVE").map(|_| {
                (
                    save_dialog::SaveDialog::new("Untitled scene".into(), None),
                    None,
                )
            }),
            inbetween_count: 1,
            welcome,
            recent_projects,
            recovery_scan,
            wallpaper: wallpaper::Wallpaper::new(&cc.egui_ctx, wallpaper_choice, wallpaper_blur),
            interface_animations,
            interface_effects,
            follow_display,
            window_menus,
            display,
            next_display_check: std::time::Instant::now(),
            s,
            workspace,
            layouts,
            profile,
            use_no_ai,
            models: panels::Models::default(),
            extras: extras::installed(),
            extras_browser: extras::Browser::default(),
            remote,
            devices_stopped,
            pairing: None,
            pen,
            pen_backlog: Vec::new(),
            camera: {
                // SYMPHONY_SHOT_MIRROR: the Camera view mirrored, for review.
                let mut c = camera::CanvasState::default();
                c.mirrored = std::env::var_os("SYMPHONY_SHOT_MIRROR").is_some();
                // SYMPHONY_SHOT_CHART=pose: a chart point with its rotate
                // and scale needle showing.
                c.chart_edit.show_pose =
                    std::env::var("SYMPHONY_SHOT_CHART").is_ok_and(|v| v == "pose");
                // =drawn: the pencil on, with timing recording.
                let drawn = std::env::var("SYMPHONY_SHOT_CHART").is_ok_and(|v| v == "drawn");
                c.chart_edit.draw_path = drawn;
                c.chart_edit.record_timing = drawn;
                c
            },
            drawing: Default::default(),
            function: Default::default(),
            palette: None,
            hovered_view: None,
            shot_search_opened: false,
            search_uses,
            node_view,
            manual: Default::default(),
            colour_lab: Default::default(),
            reference: Default::default(),
            quick_colour: Default::default(),
            tool_holds: Default::default(),
            deferred_tap: None,
            timing,
            export,
            timelapse: timelapse::Window::opened(
                std::env::var_os("SYMPHONY_SHOT_TIMELAPSE").is_some(),
            ),
            maximised: None,
            focus_preferences: false,
            show_preferences: std::env::var_os("SYMPHONY_SHOT_PREFS").is_some(),
            // SYMPHONY_SHOT_PREFS=Canvas opens that page in screenshot runs.
            prefs_page: std::env::var("SYMPHONY_SHOT_PREFS")
                .ok()
                .and_then(|v| PrefsPage::ALL.into_iter().find(|p| format!("{p:?}") == v))
                .unwrap_or(PrefsPage::Interface),
            show_icon_sheet: std::env::var_os("SYMPHONY_SHOT_ICONS").is_some(),
            last_time: None,
            frame_clock: 0.0,
            notice_shown: None,
            last_tool_state: (Tool::Brush, 0.0),
            cursor_hint: None,
            shot,
            recovery,
            // SYMPHONY_SHOT_RECOVER: show the recovery dialog, for review.
            recovered: if shot_recover {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let mut entries = vec![(
                    "review-1".into(),
                    None,
                    Session::new_scene().doc,
                    now.saturating_sub(240),
                )];
                if std::env::var_os("SYMPHONY_SHOT_RECOVER").as_deref()
                    == Some(std::ffi::OsStr::new("multiple"))
                {
                    entries.push((
                        "review-2".into(),
                        Some(PathBuf::from("Episode 2/Scene 03.symphony")),
                        Session::new_scene().doc,
                        now.saturating_sub(1800),
                    ));
                }
                entries
            } else {
                Vec::new()
            },
            pending: (std::env::var_os("SYMPHONY_SCREENSHOT").is_some()
                && std::env::var_os("SYMPHONY_SHOT_UNSAVED").is_some())
            .then_some(Pending::Quit),
            allow_close: false,
            error: None,
            saving: None,
            autosave_at: 0.0,
            autosaved_version: version,
            autosaving: None,
            title: String::new(),
            use_openh264,
            presets,
            codec_download: None,
            recorder: timelapse_recorder(record_timelapse),
            brush_import: None,
            image_import: None,
            image_import_asking: None,
            import_options,
            sound_import: None,
            video_import: None,
            player: Default::default(),
            shot_imported: false,
            show_licences: review_dialog.as_deref() == Some("licences"),
            crash_report: crash_offer,
            versions: if shot_recover {
                None
            } else {
                std::env::var_os("SYMPHONY_SHOT_VERSIONS")
                    .filter(|_| std::env::var_os("SYMPHONY_SCREENSHOT").is_some())
                    .map(|path| versions::Versions::new(&cc.egui_ctx, path.into()))
            },
            opening: None,
            notice_seen: None,
        }
    }

    fn layout_mut(&mut self) -> &mut DockState<View> {
        let ws = self.workspace;
        &mut self
            .layouts
            .iter_mut()
            .find(|(w, _)| *w == ws)
            .expect("every workspace has a layout")
            .1
    }

    /// The Manual opens as a floating window big enough to read, unless
    /// it's already open somewhere; dock it like any view.
    fn show_manual(&mut self, ctx: &egui::Context) {
        self.show_floating(ctx, View::Manual);
    }

    /// Views that aren't in any workspace preset (the Manual, the Colour
    /// Lab) open as a floating window of a useful size; others join the
    /// focused section. A view that's already open comes to the front.
    fn show_floating(&mut self, ctx: &egui::Context, view: View) {
        let size = match view {
            View::Manual => egui::vec2(780.0, 640.0),
            View::ColourLab => egui::vec2(760.0, 560.0),
            View::Reference => egui::vec2(720.0, 520.0),
            _ => {
                self.show_view(view);
                return;
            }
        };
        self.maximised = None;
        let screen = ctx.content_rect();
        let layout = self.layout_mut();
        if let Some(path) = layout.find_tab(&view) {
            let _ = layout.set_active_tab(path);
            return;
        }
        let size = size.min(screen.size() - egui::vec2(80.0, 80.0));
        let surface = layout.add_window(vec![view]);
        if let Some(window) = layout.get_window_state_mut(surface) {
            window
                .set_position(screen.center() - size / 2.0)
                .set_size(size);
        }
    }

    fn show_view(&mut self, view: View) {
        let layout = self.layout_mut();
        match layout.find_tab(&view) {
            Some(path) => {
                let _ = layout.set_active_tab(path);
            }
            None => layout.push_to_focused_leaf(view),
        }
    }

    // ---- Files -------------------------------------------------------------

    /// Run `p` now, or ask to save unsaved work first. Losing work can't be
    /// undone, so this is one of the few confirmations (D8.4).
    fn guard(&mut self, ctx: &egui::Context, p: Pending) {
        if let Some(job) = &mut self.saving {
            job.next = Some(p);
        } else if self.s.dirty() {
            self.pending = Some(p);
        } else {
            self.proceed(ctx, p);
        }
    }

    fn proceed(&mut self, ctx: &egui::Context, p: Pending) {
        match p {
            Pending::Update => match update::start() {
                Ok(_) => self.proceed(ctx, Pending::Quit),
                Err(e) => self.error = Some(format!("Couldn’t start the updater ({e}).")),
            },
            Pending::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Pending::New => self.welcome = Some(welcome::Welcome::new(true)),
            Pending::Open => self.open_dialog(ctx),
            Pending::Versions => {
                if let Some(path) = self.s.path.clone() {
                    self.versions = Some(versions::Versions::new(ctx, path));
                }
            }
        }
    }

    fn replace_session(&mut self, next: Session) {
        if let Some(r) = &self.recovery {
            r.clear(&self.s.key);
        }
        let (gamma, cursor) = (self.s.pressure_gamma, self.s.brush_size_cursor);
        let apply_mode = self.s.apply_mode;
        let layers = self.s.overlay_underlay;
        let follows = self.s.size_follows_zoom;
        let detail = self.s.stroke_detail;
        let colours = self.s.colours;
        let (brush, pencil, eraser) = (self.s.brush, self.s.pencil, self.s.eraser);
        let eraser_tip = self.s.eraser_tip;
        self.s = next;
        if let Some(art) = self.workspace.preferred_art() {
            self.s.set_art(art);
        }
        self.s.pressure_gamma = gamma;
        self.s.brush_size_cursor = cursor;
        self.s.apply_mode = apply_mode;
        self.s.overlay_underlay = layers;
        self.s.size_follows_zoom = follows;
        self.s.stroke_detail = detail;
        self.s.colours = colours;
        // Tool settings belong to the artist, not the scene.
        self.s.brush = brush;
        self.s.pencil = pencil;
        self.s.eraser = eraser;
        self.s.eraser_tip = eraser_tip;
        self.autosaved_version = self.s.doc.version;
        self.camera.reset_view();
        self.drawing.reset_view();
    }

    /// File → Open…: a Symphony project. Harmony scenes come in through
    /// File → Import…, which takes every kind of file (D3.24).
    fn open_dialog(&mut self, ctx: &egui::Context) {
        let path = rfd::FileDialog::new()
            .set_title("Open a Symphony project (.symphony folder)")
            .pick_folder();
        let Some(path) = path else { return };
        self.open_path(path, false, ctx);
    }

    fn open_path(&mut self, path: PathBuf, harmony: bool, ctx: &egui::Context) {
        self.read_project(path, harmony, None, ctx);
    }

    fn read_project(
        &mut self,
        path: PathBuf,
        harmony: bool,
        version: Option<symphony_io::PreviousVersion>,
        ctx: &egui::Context,
    ) {
        let previous = version.is_some();
        // Read in the background; a loading dialog shows meanwhile (D17.1).
        let (tx, rx) = channel();
        let p = path.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = if let Some(v) = version {
                symphony_io::open_previous(&p, &v).map_err(|e| e.0)
            } else if harmony {
                symphony_io::harmony::import(&p)
            } else {
                symphony_io::open(&p).map_err(|e| e.0)
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.opening = Some(Opening {
            previous,
            harmony,
            path,
            started: self.last_time.unwrap_or(0.0),
            rx,
        });
    }

    fn remember_project(&mut self, path: &std::path::Path) {
        self.recent_projects.retain(|project| project != path);
        self.recent_projects.insert(0, path.to_owned());
        self.recent_projects.truncate(5);
    }

    fn poll_startup(&mut self) {
        let Some(rx) = &self.recovery_scan else {
            return;
        };
        match rx.try_recv() {
            Ok(scenes) => {
                self.recovered = scenes;
                self.recovery_scan = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.recovery_scan = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    fn poll_open(&mut self) {
        let Some(o) = &self.opening else { return };
        match o.rx.try_recv() {
            Ok(Ok(doc)) => {
                let harmony = o.harmony;
                let previous = o.previous;
                let path = (!harmony && !previous).then(|| o.path.clone());
                self.opening = None;
                if let Some(path) = &path {
                    self.remember_project(path);
                }
                self.welcome = None;
                self.replace_session(Session::from_doc(doc, path));
                if previous {
                    self.s.saved_version = self.s.doc.version.wrapping_sub(1);
                    self.autosaved_version = self.s.saved_version;
                    self.s
                        .note("Opened a previous version. Save to keep a separate copy.");
                    return;
                }
                if harmony {
                    self.s.doc.version += 1;
                    self.show_view(View::NodeLibrary);
                    self.s.notice =
                        Some("Imported scene structure. See Node Library for coverage.".into());
                    return;
                }
                self.s.notice = Some(format!("Opened {}", self.s.name()));
            }
            Ok(Err(e)) => {
                self.opening = None;
                self.error = Some(e);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.opening = None;
                self.error =
                    Some("Opening stopped unexpectedly. Your current scene is still open.".into());
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    fn show_save_dialog(&mut self, next: Option<Pending>) {
        self.save_dialog = Some((
            save_dialog::SaveDialog::new(self.s.name(), self.s.path.as_deref()),
            next,
        ));
    }

    fn save(&mut self, ctx: &egui::Context, save_as: bool) {
        if let Some(job) = &mut self.saving {
            if save_as {
                job.save_as = true;
            } else {
                job.queue(&self.s.doc);
            }
        } else if let Some(path) = self.s.path.clone().filter(|_| !save_as) {
            self.save_to(ctx, path, false, None);
        } else {
            self.show_save_dialog(None);
        }
    }

    fn save_to(&mut self, ctx: &egui::Context, path: PathBuf, create: bool, next: Option<Pending>) {
        self.recorder.fork(&mut self.s, &path);
        self.saving = Some(Saving::start(ctx, self.s.doc.clone(), path, create, next));
    }

    fn poll_saves(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        let Some(job) = &self.saving else { return };
        let result = match job.result.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("Saving stopped unexpectedly. Please save again.".into())
            }
        };
        let Some(job) = self.saving.take() else {
            return;
        };
        if let Err(e) = result {
            self.error = Some(e);
            return;
        }
        self.s.saved_version = job.version;
        self.remember_project(&job.path);
        if self.s.path.as_ref() != Some(&job.path) {
            let media = job.path.join("media");
            self.s.doc.media_dirs.retain(|dir| dir != &media);
            self.s.doc.media_dirs.insert(0, media);
        }
        self.s.path = Some(job.path.clone());
        if let Some(doc) = job.queued {
            let mut following = Saving::start(ctx, *doc, job.path, false, job.next);
            following.save_as = job.save_as;
            self.saving = Some(following);
            return;
        }
        self.s.notice = Some(format!("Saved {}", self.s.name()));
        if !self.s.dirty() {
            if let Some(r) = &self.recovery {
                r.clear(&self.s.key);
            }
        }
        // The artist may have kept drawing while the snapshot was written.
        if job.save_as {
            self.show_save_dialog(job.next);
        } else if let Some(p) = job.next {
            self.guard(ctx, p);
        }
    }

    /// The codec to hand to movie export: downloaded and turned on.
    fn codec(&self) -> Option<PathBuf> {
        self.use_openh264.then(codec::installed).flatten()
    }

    /// Fetch Cisco's OpenH264 in the background, at the user's request.
    fn start_codec_download(&mut self, ctx: &egui::Context) {
        if self.codec_download.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let t2 = tx.clone();
            let c2 = ctx.clone();
            let r = codec::download(&move |d, t| {
                let _ = t2.send(CodecMsg::Progress(d, t));
                c2.request_repaint();
            });
            let _ = tx.send(CodecMsg::Done(r));
            ctx.request_repaint();
        });
        self.use_openh264 = true;
        self.codec_download = Some(CodecDownload {
            rx,
            done: 0,
            total: None,
        });
    }

    fn poll_codec(&mut self) {
        let Some(d) = self.codec_download.as_mut() else {
            return;
        };
        while let Ok(m) = d.rx.try_recv() {
            match m {
                CodecMsg::Progress(done, total) => (d.done, d.total) = (done, total),
                CodecMsg::Done(r) => {
                    match r {
                        Ok(_) => self.s.notice = Some("OpenH264 is ready for movie export".into()),
                        Err(e) => self.error = Some(e),
                    }
                    self.codec_download = None;
                    return;
                }
            }
        }
    }

    /// Preferences > Video: Cisco's codec, with the notice and controls its
    /// licence requires (docs/CODECS.md).
    fn video_preferences(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.heading("Video");
        ui.label(egui::RichText::new(codec::NOTICE).color(theme::TEXT_PRIMARY));
        symphony_ui::widgets::checkbox(ui, &mut self.use_openh264, "Use OpenH264 for movie export");
        symphony_ui::widgets::checkbox(ui, &mut self.recorder.on, "Record time-lapses")
            .on_hover_text(
                "Record the artwork after each change, to replay in File > Time-lapse. \
                 Recordings stay in Symphony's own folder, not in your projects.",
            );
        let dense = |ui: &mut egui::Ui, t: String| {
            ui.label(
                egui::RichText::new(t)
                    .font(theme::dense())
                    .color(theme::TEXT_SECONDARY),
            );
        };
        if let Some(d) = &self.codec_download {
            ui.horizontal(|ui| {
                feedback::spinner(ui, 14.0);
                ui.label("Downloading from Cisco");
            });
            feedback::progress_bar(
                ui,
                d.total.map(|t| d.done as f32 / t.max(1) as f32),
                ui.available_width(),
            );
        } else if let Some(p) = codec::installed() {
            dense(
                ui,
                format!(
                    "Version {} is installed at {}.",
                    codec::VERSION,
                    p.display()
                ),
            );
            if ui.button("Remove OpenH264").clicked() {
                codec::remove();
            }
        } else if codec::file_name().is_some() {
            dense(
                ui,
                "Not downloaded. Movie export downloads it from Cisco when you ask.".into(),
            );
            if ui.button("Download OpenH264 from Cisco").clicked() {
                let ctx = ui.ctx().clone();
                self.start_codec_download(&ctx);
            }
        } else {
            dense(
                ui,
                "Cisco doesn't publish OpenH264 for this kind of computer.".into(),
            );
        }
        dense(ui, "Cisco's licence covers personal and other unpaid use. Commercial work may need its own H.264 licence.".into());
        if ui.link("Show licence").clicked() {
            self.show_licences = true;
        }
    }

    /// Confirmations show briefly, then clear (D17.6).
    fn expire_notice(&mut self, now: f64) {
        match (&self.s.notice, &self.notice_seen) {
            (Some(n), Some((seen, at))) if n == seen => {
                if now - at > NOTICE_SECONDS {
                    self.s.notice = None;
                    self.notice_seen = None;
                }
            }
            (Some(n), _) => self.notice_seen = Some((n.clone(), now)),
            (None, _) => self.notice_seen = None,
        }
    }

    fn autosave(&mut self, now: f64) {
        if let Some(job) = &self.autosaving {
            use std::sync::mpsc::TryRecvError;
            let result = match job.result.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("Worker stopped".into()),
            };
            if job.key != self.s.key || !self.s.dirty() {
                if let Some(r) = &self.recovery {
                    r.clear(&job.key);
                }
            } else {
                match result {
                    Ok(()) => {
                        self.autosaved_version = job.version;
                        self.s.note("Autosaved");
                    }
                    Err(e) => self
                        .s
                        .note(format!("Autosave failed ({e}). Save manually. Will retry.")),
                }
            }
            self.autosaving = None;
        }
        if now - self.autosave_at < AUTOSAVE_EVERY {
            return;
        }
        self.autosave_at = now;
        let version = self.s.doc.version;
        if !self.s.dirty() || version == self.autosaved_version {
            return;
        }
        let Some(dir) = recovery_dir() else { return };
        let (doc, key, origin) = (self.s.doc.clone(), self.s.key.clone(), self.s.path.clone());
        let (tx, result) = channel();
        self.autosaving = Some(Autosave {
            key: key.clone(),
            version,
            result,
        });
        std::thread::spawn(move || {
            symphony_render::paint::flush();
            let _ = tx.send(
                Recovery::new(dir)
                    .write(&key, &doc, origin.as_deref())
                    .map_err(|e| e.0),
            );
        });
    }

    // ---- Actions -----------------------------------------------------------

    fn tick_playback(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dt = self.last_time.map_or(0.0, |t| now - t);
        self.last_time = Some(now);
        if !self.s.playing {
            self.frame_clock = 0.0;
            return;
        }
        self.frame_clock += dt;
        let step = 1.0 / self.s.doc.settings.fps.max(1.0) as f64;
        let len = self.s.length().max(1);
        while self.frame_clock >= step {
            self.frame_clock -= step;
            match next_play_frame(self.s.frame, self.s.play_range, len, self.s.loop_playback) {
                Some(f) => self.s.frame = f,
                None => {
                    self.s.playing = false;
                    self.frame_clock = 0.0;
                    break;
                }
            }
        }
        ctx.request_repaint();
    }

    fn run(&mut self, ctx: &egui::Context, action: Action) {
        if !self.workspace.allows_action(action) {
            return;
        }
        match action {
            Action::NewScene => self.guard(ctx, Pending::New),
            Action::Open => self.guard(ctx, Pending::Open),
            Action::PreviousVersion => {
                if self.s.path.is_some() {
                    self.guard(ctx, Pending::Versions);
                } else {
                    self.s
                        .note("Open a saved project to browse its previous versions.");
                }
            }
            Action::Save => self.save(ctx, false),
            Action::SaveAs => self.save(ctx, true),
            Action::Import => self.import_dialog(ctx),
            Action::ZoomIn
            | Action::ZoomOut
            | Action::RotateCw
            | Action::RotateCcw
            | Action::ResetZoom
            | Action::ResetRotation
            | Action::ResetPan
            | Action::ResetView
            | Action::MirrorView => {
                let pointer = ctx.pointer_hover_pos();
                self.camera.apply_at(action, pointer);
                self.drawing.apply_at(action, pointer);
            }
            Action::ColourPicker => {
                let key = keymap::binding(self.profile, action).map(|b| b.key);
                self.quick_colour.toggle(ctx, key);
            }
            Action::Search => {
                // Tab opens Search near the pointer. Text fields keep their focus handling.
                if !ctx.text_edit_focused() && self.palette.is_none() {
                    let at = ctx
                        .pointer_hover_pos()
                        .unwrap_or_else(|| ctx.content_rect().center());
                    let here = self.hovered_view.or_else(|| {
                        self.layout_mut()
                            .find_active_focused()
                            .map(|(_, view)| *view)
                    });
                    self.palette = Some(views::palette::PaletteState::new(at, here));
                }
            }
            Action::IncreaseBrushSize => self.set_tool_size(|size| size * 1.1),
            Action::DecreaseBrushSize => self.set_tool_size(|size| size / 1.1),
            Action::SelectCutter if Tool::Select.fits(self.s.tool_context()) => {
                self.s.tool = Tool::Select;
                self.s.cutter_mode = true;
            }
            Action::ToggleSelectedPoints if self.s.has_selected_points() => {
                self.s.show_selected_points = !self.s.show_selected_points;
                self.s.tool = Tool::Select;
            }
            Action::ArrangeNodes => views::node::arrange(&mut self.s, &mut self.node_view),
            Action::ShowNodeProperties => {
                views::node::show_selected_properties(&self.s, &mut self.node_view)
            }
            Action::RenderNodePreview => views::node::show_render_preview(&mut self.node_view),
            Action::ResetNodeView => views::node::reset_view(&mut self.node_view),
            Action::GroupNodes => views::node::group_selection(&mut self.s, &mut self.node_view),
            Action::UngroupNodes => views::node::ungroup_selected(&mut self.s, &mut self.node_view),
            Action::EnterGroup => views::node::enter_selected_group(&self.s, &mut self.node_view),
            Action::ExitGroup => views::node::exit_group(&self.s, &mut self.node_view),
            Action::ToggleCameraEffects => self.camera.render_effects = !self.camera.render_effects,
            Action::ToggleAutoKey => self.s.animate = !self.s.animate,
            Action::ToggleLayerVisible => self.s.toggle_visible(self.s.selected),
            Action::ChartRole => self.s.chart_toggle_role(),
            Action::ChartHold => self.s.chart_toggle_hold(),
            Action::ChartEarlier => self.s.chart_shift(-1),
            Action::ChartLater => self.s.chart_shift(1),
            Action::ChartEvenSpacing => self.s.chart_even_spacing(),
            Action::ChartUnfollow => {
                self.s.set_layer_chart(self.s.selected, None);
            }
            Action::ChartsVisible => self.s.toggle_charts_visible(),
            Action::ChartPose => {
                // Both views show the same needle state.
                let on = !self.camera.chart_edit.show_pose;
                self.camera.chart_edit.show_pose = on;
                self.drawing.chart_edit.show_pose = on;
            }
            Action::Timeline(action) => {
                if action.enabled(&self.s) {
                    action.run(&mut self.s);
                }
            }
            Action::MaximiseView => {
                self.maximised = match self.maximised {
                    Some(_) => None,
                    None => self.layout_mut().find_active_focused().map(|(_, v)| *v),
                };
            }
            other => {
                let s = &mut self.s;
                match other {
                    Action::Undo => s.undo(),
                    Action::SelectAll => {
                        s.tool = Tool::Select;
                        s.select_all();
                    }
                    Action::DeselectAll => s.deselect(),
                    // While a Smart Chart is edited, these act on its point.
                    Action::Delete => {
                        if !s.delete_chart_point() {
                            s.delete_selection()
                        }
                    }
                    Action::Cut => {
                        if s.copy_chart_point() {
                            s.delete_chart_point();
                        } else {
                            s.cut_selection()
                        }
                    }
                    Action::Copy => {
                        if !s.copy_chart_point() {
                            s.copy_selection()
                        }
                    }
                    Action::Paste => {
                        if !s.paste_chart_point() {
                            s.tool = Tool::Select;
                            s.paste();
                        }
                    }
                    Action::FlipHorizontal | Action::FlipVertical => {
                        let h = other == Action::FlipHorizontal;
                        if s.tool == Tool::Transform {
                            let layer = s.selected;
                            s.adjust_peg(layer, |v| {
                                if h {
                                    v.scale_x = -v.scale_x
                                } else {
                                    v.scale_y = -v.scale_y
                                }
                            });
                            s.end_gesture();
                        } else {
                            s.flip_selection(h);
                        }
                    }
                    Action::Redo => s.redo(),
                    Action::PrevFrame => s.frame = s.frame.saturating_sub(1).max(1),
                    Action::NextFrame => s.frame = (s.frame + 1).min(s.length()),
                    Action::FirstFrame => s.frame = 1,
                    Action::LastFrame => s.frame = s.length(),
                    Action::PlayPause => s.playing = !s.playing,
                    Action::SetPlayStart => {
                        let end = s.play_range.map_or(s.length(), |r| r.1);
                        s.play_range = Some((s.frame, end.max(s.frame)));
                        s.note(format!("Playback starts at frame {}", s.frame));
                    }
                    Action::SetPlayEnd => {
                        let start = s.play_range.map_or(1, |r| r.0);
                        s.play_range = Some((start.min(s.frame), s.frame));
                        s.note(format!("Playback ends at frame {}", s.frame));
                    }
                    Action::ClearPlayRange => {
                        s.play_range = None;
                        s.note("Playing the whole scene");
                    }
                    Action::ToggleLoop => {
                        s.loop_playback = !s.loop_playback;
                        s.note(if s.loop_playback {
                            "Loop on"
                        } else {
                            "Loop off"
                        });
                    }
                    Action::IncreaseExposure => s.change_exposure(1),
                    Action::DecreaseExposure => s.change_exposure(-1),
                    Action::CreateEmptyDrawing => s.new_drawing(),
                    Action::AddLayer => s.add_layer(),
                    Action::ToggleOnionSkin => s.toggle_onion(),
                    Action::ShowStrokes => s.show_strokes = !s.show_strokes,
                    Action::RespectProtectedColours => s.toggle_respect_protected(),
                    Action::SwitchLineColourArt => s.switch_line_colour_art(),
                    Action::SwitchOverlayUnderlay => s.switch_overlay_underlay(),
                    Action::PreviewArtLayers => s.art_preview = !s.art_preview,
                    Action::SubstituteNext => s.substitute(1),
                    Action::SubstitutePrevious => s.substitute(-1),
                    Action::GoToNextDrawing => s.go_to_drawing(true),
                    Action::GoToPreviousDrawing => s.go_to_drawing(false),
                    Action::CreateColourArt => {
                        let (layer, frame) = (s.selected, s.frame);
                        s.create_colour_art(layer, frame);
                    }
                    Action::ToolPaint
                    | Action::ToolPaintUnpainted
                    | Action::ToolRepaint
                    | Action::ToolUnpaint => {
                        use session::PaintMode;
                        s.tool = Tool::Paint;
                        s.paint_mode = match other {
                            Action::ToolPaintUnpainted => PaintMode::PaintUnpainted,
                            Action::ToolRepaint => PaintMode::Repaint,
                            Action::ToolUnpaint => PaintMode::Unpaint,
                            _ => PaintMode::Paint,
                        };
                    }
                    Action::OnionMorePrevious => s.onion_step(true, 1),
                    Action::OnionLessPrevious => s.onion_step(true, -1),
                    Action::OnionMoreNext => s.onion_step(false, 1),
                    Action::OnionLessNext => s.onion_step(false, -1),
                    Action::OnionPrevious1 => s.onion_set(true, 1),
                    Action::OnionPrevious2 => s.onion_set(true, 2),
                    Action::OnionPrevious3 => s.onion_set(true, 3),
                    Action::OnionNoPrevious => s.onion_set(true, 0),
                    Action::OnionNext1 => s.onion_set(false, 1),
                    Action::OnionNext2 => s.onion_set(false, 2),
                    Action::OnionNext3 => s.onion_set(false, 3),
                    Action::OnionNoNext => s.onion_set(false, 0),
                    _ => {
                        if let Some(t) = Tool::ALL.into_iter().find(|t| tool_action(*t) == other) {
                            if t.planned_for().is_none() {
                                s.tool = t;
                            }
                        }
                    }
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // A held adjust key came up: name the colour it made, and run its
        // own shortcut if it wasn't used to adjust.
        if crate::adjust::held(ctx).is_none() {
            if let Some(run) = crate::adjust::end_colour_run(ctx) {
                let [r, g, b, _] = self.s.doc.swatch_rgba(run.made);
                self.s
                    .rename_swatch(run.made, &format!("#{r:02X}{g:02X}{b:02X}"));
            }
        }
        let now = (self.s.tool, self.s.paint_mode);
        if let Some((tool, mode)) = self.tool_holds.update(ctx, now) {
            self.s.tool = tool;
            self.s.paint_mode = mode;
            ctx.request_repaint();
        }
        if let Some(action) = crate::adjust::settle(ctx, &mut self.deferred_tap) {
            self.run(ctx, action);
            ctx.request_repaint();
        }
        if self.palette.is_some() || ctx.text_edit_focused() || self.preferences_owns_input(ctx) {
            return;
        }
        let hovered = self.hovered_view;
        let symphony = self.profile == Profile::Symphony;
        let here = if symphony {
            hovered
        } else {
            hovered.or_else(|| {
                self.layout_mut()
                    .find_active_focused()
                    .map(|(_, view)| *view)
            })
        };
        let canvas = matches!(here, Some(View::Drawing | View::Camera));
        let timing = matches!(here, Some(View::Timeline | View::Xsheet));
        let control_focused = ctx.egui_wants_keyboard_input();
        if control_focused && !symphony {
            return;
        }
        if !symphony && here == Some(View::Node) {
            let zoom = ctx.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num1) {
                    Some(true)
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Num2) {
                    Some(false)
                } else {
                    None
                }
            });
            if let Some(zoom_in) = zoom {
                views::node::zoom_by_keyboard(&mut self.node_view, zoom_in);
                ctx.request_repaint();
            }
        }
        // Drawing along guides: Left and Right pick which guide direction
        // lines follow, as in Harmony; past the last, the closest again.
        let guiding = matches!(self.s.tool, Tool::Brush | Tool::Pencil | Tool::Line)
            && self.s.doc.guides.visible()
            && self.s.doc.guides.snap
            && self.s.edited_chart().is_none();
        if guiding && (!symphony || canvas) && !control_focused {
            use egui::{Key, Modifiers};
            let (left, right) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                    i.consume_key(Modifiers::NONE, Key::ArrowRight),
                )
            });
            if left || right {
                // How many directions a line has, away from the points.
                let (w, h) = (
                    self.s.doc.settings.width as f32,
                    self.s.doc.settings.height as f32,
                );
                let n = self
                    .s
                    .doc
                    .guides
                    .axes([0.31 * w, 0.23 * h], self.s.guide_focal())
                    .len();
                self.s.guide_axis = match (self.s.guide_axis, right) {
                    (None, true) => (n > 0).then_some(0),
                    (None, false) => n.checked_sub(1),
                    (Some(i), true) => Some(i + 1).filter(|&j| j < n),
                    (Some(i), false) => i.checked_sub(1),
                };
                ctx.request_repaint();
            }
        } else if self.s.guide_axis.is_some() && !guiding {
            self.s.guide_axis = None;
        }
        // Arrows nudge the edited Smart Chart's point on this frame (Shift:
        // 10), as they nudge a posed bone.
        if self.s.edited_chart().is_some() && (!symphony || canvas) && !control_focused {
            use egui::{Key, Modifiers};
            let d = ctx.input_mut(|i| {
                let step = if i.modifiers.shift { 10.0 } else { 1.0 };
                let mut d = [0.0f32; 2];
                for (key, v) in [
                    (Key::ArrowLeft, [-step, 0.0]),
                    (Key::ArrowRight, [step, 0.0]),
                    (Key::ArrowUp, [0.0, -step]),
                    (Key::ArrowDown, [0.0, step]),
                ] {
                    if i.consume_key(Modifiers::NONE, key) || i.consume_key(Modifiers::SHIFT, key) {
                        d[0] += v[0];
                        d[1] += v[1];
                    }
                }
                d
            });
            if d != [0.0, 0.0] && self.s.chart_nudge(d) {
                ctx.request_repaint();
            }
        }
        // Rig keys while posing a bone (Transform tool): A cycles the
        // anchor, F flips a smart joint's bend, arrows nudge (Shift: 10).
        let posing_bone = self.s.tool == Tool::Transform
            && self
                .s
                .selected_node
                .is_some_and(|id| self.s.doc.graph.bone(id).is_some());
        if posing_bone && (!symphony || canvas) {
            use egui::{Key, Modifiers};
            let (cycle, flip, nudge) = ctx.input_mut(|i| {
                let cycle = i.consume_key(Modifiers::NONE, Key::A);
                let flip = i.consume_key(Modifiers::NONE, Key::F);
                let step = if i.modifiers.shift { 10.0 } else { 1.0 };
                let mut d = [0.0f32; 2];
                for (key, v) in [
                    (Key::ArrowLeft, [-step, 0.0]),
                    (Key::ArrowRight, [step, 0.0]),
                    (Key::ArrowUp, [0.0, -step]),
                    (Key::ArrowDown, [0.0, step]),
                ] {
                    if !control_focused
                        && (i.consume_key(Modifiers::NONE, key)
                            || i.consume_key(Modifiers::SHIFT, key))
                    {
                        d[0] += v[0];
                        d[1] += v[1];
                    }
                }
                (cycle, flip, d)
            });
            if cycle {
                views::rig_edit::cycle_anchor(&mut self.s);
                ctx.request_repaint();
            }
            if flip {
                views::rig_edit::flip_bend(&mut self.s);
                ctx.request_repaint();
            }
            if nudge != [0.0, 0.0] {
                views::rig_edit::nudge(&mut self.s, nudge[0], nudge[1]);
                ctx.request_repaint();
            }
        }
        if self.s.tool == Tool::Select && (!symphony || canvas) {
            self.s.validate_selection();
            if !self.s.selection.strokes.is_empty() {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F)) {
                    self.s.fill_selection();
                    ctx.request_repaint();
                }
                if ctx.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                }) {
                    self.s.delete_selection();
                    ctx.request_repaint();
                }
            }
        }
        for action in Action::ALL {
            let allowed = match keymap::scope(self.profile, action) {
                keymap::Scope::Global => true,
                keymap::Scope::OutsideTiming => !timing,
                keymap::Scope::OutsideTimeline => here != Some(View::Timeline),
                keymap::Scope::Timeline => here == Some(View::Timeline),
                keymap::Scope::Node => here == Some(View::Node),
                keymap::Scope::Camera => here == Some(View::Camera),
                keymap::Scope::Timing => timing,
                keymap::Scope::Canvas => canvas,
                keymap::Scope::Viewport => canvas || hovered == Some(View::Node),
            };
            // Over the reference board, editing keys are the board's own.
            let board_keys = here == Some(View::Reference)
                && matches!(
                    action,
                    Action::Copy | Action::Cut | Action::Paste | Action::Delete
                );
            if !allowed
                || !self.workspace.allows_action(action)
                || board_keys
                || (action == Action::ArrangeNodes && self.node_view.setup.open.is_some())
                || (control_focused && matches!(action, Action::Delete | Action::PlayPause))
                || !keymap::pressed(ctx, self.profile, action)
            {
                continue;
            }
            let tool = symphony
                .then(|| match action {
                    Action::ToolRepaint | Action::ToolUnpaint | Action::ToolPaintUnpainted => {
                        Some(Tool::Paint)
                    }
                    _ => Tool::ALL
                        .into_iter()
                        .find(|&tool| tool_action(tool) == action),
                })
                .flatten();
            if tool.is_some_and(|tool| !tool.fits(self.s.tool_context())) {
                continue;
            }
            // Over the canvas, a plain adjust letter waits for its key to come
            // up: held, it adjusts instead (adjust.rs).
            if let Some(b) = keymap::binding(self.profile, action)
                .filter(|b| symphony && canvas && b.mods.is_none() && crate::adjust::is_key(b.key))
            {
                crate::adjust::defer(ctx, &mut self.deferred_tap, action, b.key);
                continue;
            }
            // A tool key picks its tool now; held, letting go goes back
            // (tool_hold.rs). Its key repeats change nothing.
            if let Some(b) = keymap::binding(self.profile, action).filter(|_| tool.is_some()) {
                if !self.tool_holds.holding(b.key) {
                    let before = (self.s.tool, self.s.paint_mode);
                    self.run(ctx, action);
                    let after = (self.s.tool, self.s.paint_mode);
                    if after != before {
                        self.tool_holds.begin(ctx, b.key, before, after);
                    }
                    ctx.request_repaint();
                }
                continue;
            }
            if symphony && matches!(action, Action::ZoomIn | Action::ZoomOut) {
                match hovered {
                    Some(View::Node) => {
                        views::node::zoom_by_keyboard(&mut self.node_view, action == Action::ZoomIn)
                    }
                    Some(View::Drawing) => self.drawing.apply_at(action, ctx.pointer_hover_pos()),
                    Some(View::Camera) => self.camera.apply_at(action, ctx.pointer_hover_pos()),
                    _ => {}
                }
                ctx.request_repaint();
            } else {
                self.run(ctx, action);
                ctx.request_repaint();
            }
        }
    }

    // ---- Chrome ------------------------------------------------------------

    /// Shared availability for the editor and Mac menu bar.
    fn menu_enabled(&self, a: Action) -> bool {
        self.workspace.allows_action(a)
            && match a {
                Action::Undo => self.s.history.undo_name().is_some(),
                Action::Redo => self.s.history.redo_name().is_some(),
                Action::PreviousVersion => self.s.path.is_some(),
                Action::Timeline(t) => t.enabled(&self.s),
                Action::SwitchOverlayUnderlay => self.s.overlay_underlay,
                _ => true,
            }
    }
    fn menu_item(&mut self, ui: &mut egui::Ui, action: Action, label: String) {
        let btn = egui::Button::new(label).shortcut_text(keymap::label(self.profile, action));
        if ui
            .add_enabled(self.menu_enabled(action), btn)
            .on_disabled_hover_text(match action {
                Action::Undo => "No edits to undo",
                Action::Redo => "No edits to redo",
                _ => "Open a saved project first",
            })
            .clicked()
        {
            let ctx = ui.ctx().clone();
            ui.close();
            self.run(&ctx, action);
        }
    }

    /// A menu item for an on/off setting, ticked while it's on.
    fn menu_toggle(&mut self, ui: &mut egui::Ui, action: Action, on: bool) {
        let btn = egui::Button::new(action.name())
            .selected(on)
            .shortcut_text(keymap::label(self.profile, action));
        if ui.add(btn).clicked() {
            let ctx = ui.ctx().clone();
            ui.close();
            self.run(&ctx, action);
        }
    }

    /// The menu bar, drawn from `menu::BAR` (docs/DESIGN.md §3.4).
    fn menus(&mut self, ui: &mut egui::Ui) {
        for (title, items) in menu::BAR {
            if self.workspace == Workspace::Drawing && matches!(*title, "Play" | "Scene") {
                continue;
            }
            ui.menu_button(*title, |ui| self.menu_items(ui, items));
        }
    }

    fn menu_items(&mut self, ui: &mut egui::Ui, items: &[menu::Item]) {
        for item in items {
            match *item {
                menu::Item::Sep => {
                    ui.separator();
                }
                menu::Item::Sub(title, inner) => {
                    ui.menu_button(title, |ui| self.menu_items(ui, inner));
                }
                menu::Item::Do(action) => self.menu_do(ui, action),
                menu::Item::Special(special) => self.menu_special(ui, special),
            }
        }
    }

    /// The tick a setting shows in its menu (D3.21), or `None` for a command.
    fn menu_tick(&self, action: Action) -> Option<bool> {
        Some(match action {
            Action::ToggleOnionSkin => self.s.onion.on,
            Action::ShowStrokes => self.s.show_strokes,
            Action::ToggleSelectedPoints => self.s.show_selected_points,
            Action::PreviewArtLayers => self.s.art_preview,
            Action::ToggleCameraEffects => self.camera.render_effects,
            Action::RespectProtectedColours => self.s.respect_protected,
            Action::ToggleAutoKey => self.s.animate,
            Action::ToggleLoop => self.s.loop_playback,
            _ => return None,
        })
    }

    fn menu_do(&mut self, ui: &mut egui::Ui, action: Action) {
        if !self.workspace.allows_action(action) {
            return;
        }
        match action {
            Action::Undo | Action::Redo => {
                let history = &self.s.history;
                let (word, name) = if action == Action::Undo {
                    ("Undo", history.undo_name())
                } else {
                    ("Redo", history.redo_name())
                };
                let label = name.map_or(word.into(), |n| format!("{word} {n}"));
                self.menu_item(ui, action, label);
            }
            // Hidden only while its feature is off in Preferences (D3.21).
            Action::SwitchOverlayUnderlay if !self.s.overlay_underlay => {}
            // Disabled when there's nothing for it to act on.
            Action::Timeline(t) => t.menu(ui, &mut self.s, self.profile),
            _ => match self.menu_tick(action) {
                Some(on) => self.menu_toggle(ui, action, on),
                None => self.menu_item(ui, action, menu::label(action)),
            },
        }
    }

    fn menu_special(&mut self, ui: &mut egui::Ui, special: menu::Special) {
        use menu::Special as M;
        match special {
            M::ExportGif | M::ExportPng | M::ExportMovie => {
                let (label, format) = match special {
                    M::ExportGif => ("Animated GIF…", symphony_render::Format::AnimatedGif),
                    M::ExportPng => (
                        "Image sequence (PNG)…",
                        symphony_render::Format::PngSequence,
                    ),
                    _ => ("Movie (H.264 MP4)…", symphony_render::Format::Mp4Movie),
                };
                if ui.button(label).clicked() {
                    self.export.open(format, &self.s);
                    ui.close();
                }
            }
            M::TimeLapse => {
                if ui
                    .button("Time-lapse…")
                    .on_hover_text("Replay how this scene was made, and export it as a movie")
                    .clicked()
                {
                    self.timelapse.open = true;
                    ui.close();
                }
            }
            M::Quit => {
                if ui.button("Quit Symphony").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            M::Preferences => {
                let mut button = egui::Button::new("Preferences…");
                if self.mac_settings_shortcut() {
                    button = button.shortcut_text("Cmd+,");
                }
                if ui.add(button).clicked() {
                    self.run_command(ui.ctx(), search::Command::OpenPreferences);
                    ui.close();
                }
            }
            M::NodeGroups => {
                for group in views::node::LIBRARY_GROUPS {
                    let kinds = views::node::insertable(group);
                    if kinds.is_empty() {
                        continue;
                    }
                    ui.menu_button(group, |ui| {
                        for kind in kinds {
                            if ui.button(views::node::kind_label(&kind)).clicked() {
                                let ctx = ui.ctx().clone();
                                ui.close();
                                self.run_command(&ctx, search::Command::AddNode(kind));
                            }
                        }
                    });
                }
            }
            M::ExtraGroups => {
                let groups: Vec<(String, PathBuf)> = self
                    .extras
                    .iter()
                    .filter(|e| {
                        matches!(e.manifest.kind.as_str(), extras::NODE_GROUP | extras::NODE)
                    })
                    .map(|e| (e.manifest.name.clone(), e.dir.clone()))
                    .collect();
                ui.menu_button("Extra tools", |ui| {
                    if groups.is_empty() {
                        ui.add_enabled(false, egui::Button::new("None installed"));
                    }
                    for (name, dir) in groups {
                        if ui.button(name).clicked() {
                            let ctx = ui.ctx().clone();
                            ui.close();
                            self.run_command(&ctx, search::Command::AddExtra(dir));
                        }
                    }
                    ui.separator();
                    if ui.button("Find more…").clicked() {
                        self.prefs_page = PrefsPage::Ai;
                        self.open_preferences();
                        ui.close();
                    }
                });
            }
            M::InsertFrames => {
                ui.menu_button("Insert in-betweens", |ui| {
                    let remaining = 100_000u32.saturating_sub(self.s.length());
                    ui.add_enabled(
                        remaining > 0,
                        egui::DragValue::new(&mut self.inbetween_count)
                            .range(1..=remaining.max(1))
                            .suffix(" frames"),
                    );
                    if symphony_ui::widgets::primary_button(
                        ui,
                        "Insert after playhead",
                        remaining > 0,
                    )
                    .clicked()
                    {
                        self.s
                            .insert_inbetweens(self.inbetween_count.min(remaining));
                        ui.close();
                    }
                });
            }
            M::RemoveFrames => {
                ui.menu_button("Remove frames", |ui| {
                    let removable = self.s.length().saturating_sub(self.s.frame.max(1)) + 1;
                    let removable = removable.min(self.s.length().saturating_sub(1));
                    ui.add_enabled(
                        removable > 0,
                        egui::DragValue::new(&mut self.inbetween_count)
                            .range(1..=removable.max(1))
                            .suffix(" frames"),
                    );
                    if symphony_ui::widgets::primary_button(
                        ui,
                        "Remove from playhead",
                        removable > 0,
                    )
                    .clicked()
                    {
                        self.s.remove_frames(self.inbetween_count.min(removable));
                        ui.close();
                    }
                });
            }
            M::SceneLength => {
                let mut length = self.s.length();
                ui.menu_button(format!("Scene length ({length} frames)"), |ui| {
                    let response = ui.add(
                        egui::DragValue::new(&mut length)
                            .range(1..=100_000)
                            .suffix(" frames"),
                    );
                    if response.changed() {
                        self.s.set_length(length);
                        self.s.frame = self.s.frame.min(length);
                    }
                    if response.drag_stopped() || response.lost_focus() {
                        self.s.end_gesture();
                    }
                });
            }
            M::FrameRate => {
                // A submenu, not a combo box: a menu closes on any click
                // inside it, so a combo box in a menu never opens.
                let fps = self.s.doc.settings.fps;
                ui.menu_button(format!("Frame rate ({fps} fps)"), |ui| {
                    for rate in symphony_ui::widgets::FRAME_RATES {
                        let item =
                            egui::Button::new(format!("{rate:.0} fps")).selected(fps == rate);
                        if ui.add(item).clicked() {
                            self.s.set_frame_rate(rate);
                            ui.close();
                        }
                    }
                });
            }
            M::Views => {
                let workspace = self.workspace;
                for v in View::ALL.into_iter().filter(|v| workspace.allows_view(*v)) {
                    if ui.button(v.title()).clicked() {
                        self.show_floating(ui.ctx(), v);
                        ui.close();
                    }
                }
            }
            M::Manual => {
                if ui
                    .button("Manual")
                    .on_hover_text(
                        "How to use Symphony, also at tdemers218.github.io/symphony/manual",
                    )
                    .clicked()
                {
                    self.show_manual(ui.ctx());
                    ui.close();
                }
            }
            M::Shortcuts => {
                if ui.button("Keyboard shortcuts").clicked() {
                    self.manual.open("shortcuts", None);
                    self.show_manual(ui.ctx());
                    ui.close();
                }
            }
            M::Licences => {
                if ui.button("Licences").clicked() {
                    self.show_licences = true;
                    ui.close();
                }
            }
            M::IconSheet => {
                // A developer tool, only in debug builds.
                if cfg!(debug_assertions) && ui.button("Icon sheet").clicked() {
                    self.show_icon_sheet = true;
                    ui.close();
                }
            }
            M::Update => {
                if ui
                    .button("Update Symphony…")
                    .on_hover_text("Check for a newer Symphony and install it")
                    .clicked()
                {
                    ui.close();
                    self.guard(ui.ctx(), Pending::Update);
                }
            }
            M::Version => {
                ui.label(format!(
                    "v{} ({})",
                    env!("CARGO_PKG_VERSION"),
                    env!("SYMPHONY_BUILD")
                ));
            }
        }
    }

    /// D3.1: menus left, scene name centred, workspace right. On macOS this
    /// bar is the title bar, so its empty space drags the window.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let drag = ui.interact(
            rect,
            egui::Id::unique("symphony-top-bar-drag"),
            egui::Sense::click_and_drag(),
        );
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        }
        let title = self.s.name();
        let edited = self.s.dirty();
        ui.horizontal_centered(|ui| {
            // Room for the macOS window buttons (D12.2).
            if cfg!(target_os = "macos") {
                ui.add_space(72.0);
            }
            egui::MenuBar::new().ui(ui, |ui| {
                // On a Mac the menu bar at the top of the screen has every
                // menu; two sets would be one too many (D12).
                if !cfg!(target_os = "macos") || self.window_menus {
                    self.menus(ui);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut ws = self.workspace;
                    let room = ui.available_width();
                    egui::ComboBox::from_id_salt("workspace")
                        .width((room - 86.).clamp(70., 170.))
                        .truncate()
                        .selected_text(ws.title())
                        .show_ui(ui, |ui| {
                            for w in Workspace::ALL {
                                ui.selectable_value(&mut ws, w, w.title());
                            }
                            ui.separator();
                            if ui.button("Reset this workspace").clicked() {
                                *self.layout_mut() = self.workspace.preset();
                                self.maximised = None;
                            }
                        })
                        .response
                        .accessible_name("Workspace")
                        .on_hover_text(format!("Workspace · {}", ws.title()));
                    if ws != self.workspace {
                        self.switch_workspace(ws);
                    }
                    if symphony_ui::adaptive::past(
                        ui.ctx(),
                        egui::Id::unique("workspace-caption"),
                        ui.available_width(),
                        164.,
                    ) {
                        ui.colored_label(theme::TEXT_SECONDARY, "Workspace");
                    }
                    let space = ui
                        .available_rect_before_wrap()
                        .shrink2(egui::vec2(6.0, 0.0));
                    if space.is_positive() {
                        // Never clip the edited state off a long project title.
                        let painter = ui.painter().with_clip_rect(space);
                        let suffix = if edited { "  (edited)" } else { "" };
                        let measure = |text: &str| {
                            painter
                                .layout_no_wrap(text.into(), theme::body(), theme::TEXT_PRIMARY)
                                .size()
                                .x
                        };
                        let suffix_width = measure(suffix);
                        let name_width =
                            measure(&title).min((space.width() - suffix_width).max(0.));
                        let width = name_width + suffix_width;
                        let x = (rect.center().x - width * 0.5)
                            .clamp(space.left(), (space.right() - width).max(space.left()));
                        if name_width > 8. {
                            widgets::fitted_text(
                                ui,
                                &painter,
                                egui::pos2(x, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                &title,
                                theme::body(),
                                theme::TEXT_PRIMARY,
                                name_width,
                            );
                        }
                        if edited {
                            painter.text(
                                egui::pos2(x + name_width, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                suffix,
                                theme::body(),
                                theme::TEXT_SECONDARY,
                            );
                        }
                    }
                });
            });
        });
    }

    fn tools_panel(&mut self, ui: &mut egui::Ui) {
        let dock = self.tool_dock;
        let workspace = ui.available_rect_before_wrap();
        let panel = match dock {
            ToolDock::Left => egui::Panel::left("tools-left"),
            ToolDock::Right => egui::Panel::right("tools-right"),
            ToolDock::Top => egui::Panel::top("tools-top"),
            ToolDock::Bottom => egui::Panel::bottom("tools-bottom"),
        };
        let gap = theme::GUTTER as i8;
        let margins = match dock {
            ToolDock::Left => egui::Margin {
                left: gap,
                right: 0,
                top: gap,
                bottom: gap,
            },
            ToolDock::Right => egui::Margin {
                left: 0,
                right: gap,
                top: gap,
                bottom: gap,
            },
            ToolDock::Top => egui::Margin {
                left: gap,
                right: gap,
                top: gap,
                bottom: 0,
            },
            ToolDock::Bottom => egui::Margin {
                left: gap,
                right: gap,
                top: 0,
                bottom: gap,
            },
        };
        panel
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(margins))
            .exact_size(theme::TOOLS_STRIP + theme::GUTTER)
            .resizable(false)
            .show(ui, |ui| self.tools_strip(ui, dock.horizontal(), workspace));
    }

    /// A grip moves the toolbar between window edges. The context menu
    /// offers the same docking choices for keyboard and pen users.
    fn tools_strip(&mut self, ui: &mut egui::Ui, horizontal: bool, workspace: egui::Rect) {
        let frame = egui::Frame::new()
            .fill(theme::panel_surface())
            .corner_radius(theme::GLASS_RADIUS)
            .inner_margin(egui::Margin::same(theme::GLASS_TOOL_INSET))
            .show(ui, |ui| {
                let layout = if horizontal {
                    ui.set_min_width(ui.available_width());
                    egui::Layout::left_to_right(egui::Align::Center)
                } else {
                    ui.set_min_height(ui.available_height());
                    egui::Layout::top_down(egui::Align::Center)
                };
                ui.with_layout(layout, |ui| {
                    let size = if horizontal {
                        egui::vec2(16.0, 28.0)
                    } else {
                        egui::vec2(26.0, 15.0)
                    };
                    let (rect, grip) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
                    let grip = grip.on_hover_cursor(egui::CursorIcon::Grab);
                    for primary in [-3.0, 3.0] {
                        for cross in [-5.0, 0.0, 5.0] {
                            let offset = if horizontal {
                                egui::vec2(primary, cross)
                            } else {
                                egui::vec2(cross, primary)
                            };
                            ui.painter().circle_filled(
                                rect.center() + offset,
                                1.1,
                                theme::TEXT_SECONDARY,
                            );
                        }
                    }
                    let grip = grip.on_hover_text(
                        "Drag Tools to a window edge, or right-click to choose a side",
                    );
                    if let Some(pos) = grip
                        .interact_pointer_pos()
                        .or_else(|| ui.ctx().pointer_latest_pos())
                        .filter(|_| grip.dragged() || grip.drag_stopped())
                    {
                        let side = ToolDock::nearest(workspace, pos);
                        if grip.drag_stopped() {
                            self.tool_dock = side;
                            ui.ctx().request_repaint();
                        } else {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            let preview = side.preview(workspace);
                            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                                egui::Order::Foreground,
                                egui::Id::unique("tools-dock-preview"),
                            ));
                            painter.rect(
                                preview,
                                theme::GLASS_RADIUS,
                                theme::ACCENT_SELECT.gamma_multiply(0.18),
                                egui::Stroke::new(1.0, theme::ACCENT_SELECT),
                                egui::StrokeKind::Inside,
                            );
                            painter.text(
                                preview.center(),
                                egui::Align2::CENTER_CENTER,
                                "Tools",
                                theme::dense(),
                                theme::TEXT_PRIMARY,
                            );
                        }
                    }
                    grip.context_menu(|ui| {
                        for side in ToolDock::ALL {
                            if ui
                                .selectable_value(&mut self.tool_dock, side, side.label())
                                .clicked()
                            {
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                self.tool_order != DEFAULT_TOOLS,
                                egui::Button::new("Reset Tool Order"),
                            )
                            .clicked()
                        {
                            self.tool_order = DEFAULT_TOOLS.to_vec();
                            ui.close();
                        }
                    });
                    let scroll = if horizontal {
                        egui::ScrollArea::horizontal()
                    } else {
                        egui::ScrollArea::vertical()
                    };
                    scroll
                        .id_salt("tools-buttons")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.with_layout(layout, |ui| self.tool_buttons(ui));
                        });
                });
            });
        theme::glass_rim(ui.painter(), frame.response.rect);
    }

    /// The current tool and its size (0 for tools without one).
    fn tool_state(&self) -> (Tool, f32) {
        let size = match self.s.tool {
            Tool::Brush => self.s.brush.max_width,
            Tool::Pencil => self.s.pencil.max_width,
            Tool::Eraser => self.s.eraser.max_width,
            _ => 0.0,
        };
        (self.s.tool, size)
    }

    /// Switching tool or changing its size while over the canvas shows the
    /// tool's name or the new size beside the cursor for a moment: your
    /// eyes are on the drawing, not the toolbar.
    fn cursor_feedback(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let state = self.tool_state();
        let (old_tool, old_size) = self.last_tool_state;
        self.last_tool_state = state;
        // Nothing to compare with on the first frames.
        let over_canvas =
            now > 0.5 && matches!(self.hovered_view, Some(View::Camera | View::Drawing));
        if over_canvas && state.0 != old_tool {
            let name = keymap::Action::ALL
                .into_iter()
                .find(|a| tool_action(state.0) == *a)
                .map_or("Tool", |a| a.name());
            let name = if self.s.pen_modes && matches!(state.0, Tool::Brush | Tool::Pencil) {
                format!("Pen: {name}")
            } else {
                name.to_owned()
            };
            self.cursor_hint = Some((name, now));
        } else if over_canvas
            && state.0 == old_tool
            && state.1 > 0.0
            && (state.1 - old_size).abs() > 0.01
        {
            self.cursor_hint = Some((format!("Size {:.1}", state.1), now));
        }
        let Some((text, since)) = self.cursor_hint.as_ref() else {
            return;
        };
        const HOLD: f64 = 0.8;
        let remaining = HOLD - (now - since);
        let shown = remaining > 0.0;
        let opacity = symphony_ui::motion::presence(
            ctx,
            egui::Id::unique("symphony-cursor-hint").with("presence"),
            shown,
        );
        if shown {
            // The shared motion helper requests frames during a fade.
            // The steady part only needs a wake-up when the hint expires.
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
        } else if opacity <= 0.0 {
            self.cursor_hint = None;
            return;
        }
        let Some(p) = ctx.pointer_hover_pos() else {
            return;
        };
        egui::Area::new(egui::Id::unique("symphony-cursor-hint"))
            .order(egui::Order::Tooltip)
            .fixed_pos(p + egui::vec2(18.0, 14.0))
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(opacity);
                egui::Frame::new()
                    .fill(theme::GLASS_FLOATING)
                    .corner_radius(theme::RADIUS_CONTROL)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(text)
                                .font(theme::dense())
                                .color(theme::TEXT_PRIMARY),
                        );
                    });
            });
    }

    fn tool_buttons(&mut self, ui: &mut egui::Ui) {
        let order = self.tool_order.clone();
        let context = self.s.tool_context();
        // Cmd-drag (Ctrl elsewhere) a tool to move it, as Mac toolbars do.
        let moving_id = ui.scope_id().with("tool-moving");
        let mut moving: Option<Tool> = ui.data(|d| d.get_temp(moving_id));
        let mut rects: Vec<(Tool, egui::Rect)> = Vec::new();
        let mut reorder: Option<(Tool, usize)> = None;
        let command = ui.input(|i| i.modifiers.command);
        let id = ui.scope_id().with("tool-flyout");
        let mut flyout: ToolFlyout = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let (now, pointer, released, down, escape) = ui.input(|i| {
            (
                i.time,
                i.pointer.interact_pos(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if escape {
            flyout = ToolFlyout::default();
        }
        let mut hovered = None;
        let mut anchor = None;
        ui.spacing_mut().item_spacing = egui::Vec2::splat(2.0);
        for tool in order.into_iter().filter(|tool| tool.fits(context)) {
            let mut tip = keymap::tooltip(self.profile, tool_action(tool));
            // Select shows that it also transforms what it selected.
            let icon = match tool {
                Tool::Select if self.s.cutter_mode => {
                    tip.insert_str(0, "Cutter\n");
                    Icon::Cutter
                }
                Tool::Select if !self.s.selection.strokes.is_empty() => {
                    tip.push_str("\nDrag, scale or rotate the selection");
                    Icon::Transform
                }
                // Pen for vector brushes, Brush for textured ones,
                // Pencil while the Pencil (in the Brush flyout) is active.
                Tool::Brush if self.s.tool == Tool::Pencil => Icon::Pencil,
                Tool::Brush if panels::is_textured_vector(&self.s.brush) => Icon::Brush,
                Tool::Brush => Icon::Pen,
                Tool::Transform => {
                    tip = format!("Transform the peg\n{tip}");
                    Icon::Transform
                }
                // The Line button shows the shape it draws (its flyout).
                Tool::Line => {
                    if self.s.line_shape != session::LineShape::Line {
                        tip.insert_str(0, &format!("{}\n", self.s.line_shape.title()));
                    }
                    line_shape_icon(self.s.line_shape)
                }
                _ => tool_icon(tool),
            };
            if let Some(milestone) = tool.planned_for() {
                tip.push_str(&format!("\nComing in {milestone}"));
            }
            let response = icons::tool_button(
                ui,
                icon,
                self.s.tool == tool || tool == Tool::Brush && self.s.tool == Tool::Pencil,
                tool.planned_for().is_none(),
                &tip,
            );
            rects.push((tool, response.rect));
            if response.drag_started() && command {
                moving = Some(tool);
            }
            // Right-click: move it, or put every tool back.
            response.context_menu(|ui| {
                let at = self.tool_order.iter().position(|&t| t == tool).unwrap_or(0);
                let count = self.tool_order.len();
                let (earlier, later) = if self.tool_dock.horizontal() {
                    ("Move Left", "Move Right")
                } else {
                    ("Move Up", "Move Down")
                };
                if ui.add_enabled(at > 0, egui::Button::new(earlier)).clicked() {
                    reorder = Some((tool, at - 1));
                    ui.close();
                }
                if ui
                    .add_enabled(at + 1 < count, egui::Button::new(later))
                    .clicked()
                {
                    reorder = Some((tool, at + 1));
                    ui.close();
                }
                ui.separator();
                if ui
                    .add_enabled(
                        self.tool_order != DEFAULT_TOOLS,
                        egui::Button::new("Reset Tool Order"),
                    )
                    .on_hover_text("Most used first: Brush, Eraser, Select, and so on")
                    .clicked()
                {
                    reorder = None;
                    self.tool_order = DEFAULT_TOOLS.to_vec();
                    ui.close();
                }
                let key = if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Ctrl"
                };
                ui.label(
                    egui::RichText::new(format!("{key}-drag a tool to move it too."))
                        .font(theme::dense())
                        .color(theme::TEXT_SECONDARY),
                );
            });
            if moving.is_some() {
                continue;
            }
            if matches!(tool, Tool::Select | Tool::Brush | Tool::Line | Tool::Paint) {
                let marker = response.rect.right_bottom() - egui::vec2(4.0, 4.0);
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        marker,
                        marker - egui::vec2(5.0, 0.0),
                        marker - egui::vec2(0.0, 5.0),
                    ],
                    theme::TEXT_SECONDARY,
                    egui::Stroke::NONE,
                ));
                if response.hovered() {
                    hovered = Some(tool);
                }
                if response.is_pointer_button_down_on() && down && !escape {
                    flyout.open = Some(tool);
                    flyout.dragging = true;
                }
                if flyout.open == Some(tool) {
                    anchor = Some((tool, response.rect));
                }
            }
            // A click on Brush while the Pencil is active keeps the Pencil.
            if response.clicked() && (tool != Tool::Brush || self.s.tool != Tool::Pencil) {
                self.s.tool = tool;
            }
            if response.double_clicked() {
                self.open_tool_properties();
            }
        }
        if let Some((tool, to)) = reorder {
            move_tool(&mut self.tool_order, tool, to);
        }
        if let Some(tool) = moving {
            flyout = ToolFlyout::default();
            match self.moving_tool(ui, tool, &rects, pointer, down) {
                Some(to) => {
                    move_tool(&mut self.tool_order, tool, to);
                    moving = None;
                }
                None if escape => moving = None,
                None => {}
            }
        }
        ui.data_mut(|d| match moving {
            Some(t) => {
                d.insert_temp(moving_id, t);
            }
            None => d.remove::<Tool>(moving_id),
        });
        if flyout.hovered.map(|(tool, _)| tool) != hovered {
            flyout.hovered = hovered.map(|tool| (tool, now));
        }
        if let Some((tool, since)) = flyout.hovered.filter(|_| !flyout.dragging && !escape) {
            let remaining = 0.30 - (now - since);
            if remaining <= 0.0 {
                if flyout.open != Some(tool) {
                    flyout.open = Some(tool);
                    ui.ctx().request_repaint();
                }
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(remaining));
            }
        }
        if let Some((tool, rect)) = anchor.filter(|(tool, _)| flyout.open == Some(*tool)) {
            let menu = self.tool_flyout(ui.ctx(), id, tool, rect, flyout.dragging, released);
            let inside = pointer.is_some_and(|p| rect.contains(p) || menu.rect.contains(p));
            if inside || flyout.dragging && down {
                flyout.keep_until = now + 0.16;
            }
            if menu.chosen || (flyout.dragging && !down) || !inside && now >= flyout.keep_until {
                flyout.open = None;
                if flyout.dragging || menu.chosen {
                    flyout.hovered = None;
                }
                flyout.dragging = false;
            } else if !inside {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(
                        (flyout.keep_until - now).max(0.0),
                    ));
            }
        }
        ui.data_mut(|data| data.insert_temp(id, flyout));
    }

    /// A tool being moved: a bar shows where it lands. Returns its new
    /// place in the full order once the button comes up.
    fn moving_tool(
        &self,
        ui: &egui::Ui,
        tool: Tool,
        rects: &[(Tool, egui::Rect)],
        pointer: Option<egui::Pos2>,
        down: bool,
    ) -> Option<usize> {
        let horizontal = self.tool_dock.horizontal();
        let along = |p: egui::Pos2| if horizontal { p.x } else { p.y };
        let p = pointer.or(ui.ctx().pointer_latest_pos())?;
        // The first shown tool whose middle is past the pointer.
        let slot = rects
            .iter()
            .position(|(_, r)| along(p) < along(r.center()))
            .unwrap_or(rects.len());
        let edge = |r: egui::Rect, before: bool| {
            let (at, size) = match (horizontal, before) {
                (true, true) => (r.left_center(), egui::vec2(2.0, r.height())),
                (true, false) => (r.right_center(), egui::vec2(2.0, r.height())),
                (false, true) => (r.center_top(), egui::vec2(r.width(), 2.0)),
                (false, false) => (r.center_bottom(), egui::vec2(r.width(), 2.0)),
            };
            egui::Rect::from_center_size(at, size)
        };
        let bar = match (rects.get(slot), rects.last()) {
            (Some((_, r)), _) => edge(*r, true),
            (None, Some((_, r))) => edge(*r, false),
            _ => egui::Rect::NOTHING,
        };
        ui.painter().rect_filled(bar, 1.0, theme::ACCENT_SELECT);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if down {
            return None;
        }
        // Before the tool shown at `slot`, or after the last shown one.
        let mut rest = self.tool_order.clone();
        rest.retain(|&t| t != tool);
        Some(match rects.get(slot).map(|(t, _)| *t) {
            Some(t) if t == tool => self.tool_order.iter().position(|&x| x == tool).unwrap_or(0),
            Some(t) => rest.iter().position(|&x| x == t).unwrap_or(rest.len()),
            None => rects
                .iter()
                .rev()
                .find(|(t, _)| *t != tool)
                .and_then(|(t, _)| rest.iter().position(|x| x == t))
                .map_or(rest.len(), |i| i + 1),
        })
    }

    fn tool_flyout(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        tool: Tool,
        button: egui::Rect,
        dragging: bool,
        released: bool,
    ) -> ToolFlyoutResponse {
        use session::PaintMode;
        let (pivot, at) = match self.tool_dock {
            ToolDock::Left => (egui::Align2::LEFT_TOP, button.right_top()),
            ToolDock::Right => (egui::Align2::RIGHT_TOP, button.left_top()),
            ToolDock::Top => (egui::Align2::LEFT_TOP, button.left_bottom()),
            ToolDock::Bottom => (egui::Align2::LEFT_BOTTOM, button.left_top()),
        };
        let menu = egui::Area::new(id.with("menu"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(theme::GLASS_FLOATING)
                    .show(ui, |ui| {
                        ui.set_width(156.0);
                        let pointer = ui.input(|i| i.pointer.interact_pos());
                        let row = |ui: &mut egui::Ui, name: &str, selected: bool| {
                            let button = egui::Button::selectable(selected, name)
                                .min_size(egui::vec2(156.0, 24.0));
                            let response = ui.add(button);
                            let hit =
                                dragging && pointer.is_some_and(|p| response.rect.contains(p));
                            if hit && !released {
                                ui.painter().rect_filled(
                                    response.rect,
                                    theme::RADIUS_CONTROL,
                                    theme::ACCENT_SELECT.gamma_multiply(0.23),
                                );
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            response.clicked() || hit && released
                        };
                        match tool {
                            Tool::Select => {
                                let selected = if self.s.cutter_mode {
                                    2
                                } else {
                                    usize::from(self.s.marquee_mode)
                                };
                                for (index, name) in
                                    ["Lasso", "Marquee", "Cutter"].into_iter().enumerate()
                                {
                                    if row(ui, name, self.s.tool == tool && index == selected) {
                                        self.s.tool = tool;
                                        self.s.cutter_mode = index == 2;
                                        self.s.marquee_mode = index == 1;
                                        return true;
                                    }
                                }
                            }
                            Tool::Brush => {
                                let current = panels::brush_kind(&self.s);
                                for kind in panels::BrushKind::ALL {
                                    if row(
                                        ui,
                                        kind.title(),
                                        self.s.tool == tool
                                            && !self.s.lasso_fill
                                            && current == kind,
                                    ) {
                                        panels::select_kind(&mut self.s, &mut self.presets, kind);
                                        self.s.tool = tool;
                                        return true;
                                    }
                                }
                                if row(ui, "Lasso Fill", self.s.tool == tool && self.s.lasso_fill) {
                                    panels::select_lasso_fill(&mut self.s);
                                    return true;
                                }
                                if row(ui, "Pencil", self.s.tool == Tool::Pencil) {
                                    self.s.tool = Tool::Pencil;
                                    return true;
                                }
                            }
                            Tool::Line => {
                                for shape in session::LineShape::ALL {
                                    if row(
                                        ui,
                                        shape.title(),
                                        self.s.tool == tool && self.s.line_shape == shape,
                                    ) {
                                        self.s.tool = tool;
                                        self.s.line_shape = shape;
                                        return true;
                                    }
                                }
                            }
                            Tool::Paint => {
                                for mode in [
                                    PaintMode::Paint,
                                    PaintMode::PaintUnpainted,
                                    PaintMode::Repaint,
                                    PaintMode::Unpaint,
                                ] {
                                    if row(
                                        ui,
                                        mode.title(),
                                        self.s.tool == tool && self.s.paint_mode == mode,
                                    ) {
                                        self.s.tool = tool;
                                        self.s.paint_mode = mode;
                                        return true;
                                    }
                                }
                            }
                            _ => {}
                        }
                        false
                    })
                    .inner
            });
        ToolFlyoutResponse {
            rect: menu.response.rect,
            chosen: menu.inner,
        }
    }

    /// Show Tool Properties: its docked tab if there is one, or the
    /// floating window.
    fn open_tool_properties(&mut self) {
        if self.layout_mut().find_tab(&View::ToolProperties).is_some() {
            self.maximised = None;
            self.show_view(View::ToolProperties);
            self.tool_options_open = false;
        } else {
            self.tool_options_open = true;
        }
    }

    /// Do what a phone asked that only the app can: commands, and search.
    fn remote_request(&mut self, ctx: &egui::Context, request: remote::Request) {
        match request {
            remote::Request::Command(cmd) => self.run_command(ctx, cmd),
            remote::Request::Search { id, query } => {
                let hits: Vec<_> = self
                    .remote_search(&query)
                    .into_iter()
                    .map(|e| {
                        let confirm = remote::panels::needs_confirm(&e.command);
                        (e.title, e.kind.label(), e.key, e.shortcut, confirm)
                    })
                    .collect();
                self.remote.results(&id, &query, &hits);
            }
            remote::Request::Run {
                query,
                key,
                confirmed,
            } => {
                let found = self
                    .remote_search(&query)
                    .into_iter()
                    .find(|e| e.key == key);
                if let Some(e) = found {
                    if confirmed || !remote::panels::needs_confirm(&e.command) {
                        *self.search_uses.entry(e.key).or_insert(0) += 1;
                        self.run_command(ctx, e.command);
                    }
                }
            }
        }
    }

    /// Search as the search box does (phrases first, then ranked
    /// results), keeping what a phone can run.
    fn remote_search(&self, query: &str) -> Vec<search::Entry> {
        let entries = self.search_entries();
        let mut results = if query.trim().is_empty() {
            Vec::new()
        } else {
            search::phrase(query)
        };
        let uses = &self.search_uses;
        let hits = search::rank(&entries, query, None, &|k| {
            uses.get(k).copied().unwrap_or(0)
        });
        results.extend(hits.iter().map(|hit| entries[hit.index].clone()));
        results.retain(|e| remote::panels::phone_can_run(&e.command));
        results.truncate(12);
        results
    }

    /// Start the remote server if needed and show a fresh pairing code.
    fn start_pairing(&mut self, ctx: &egui::Context) {
        let waker = ctx.clone();
        if let Err(e) = self
            .remote
            .start(std::sync::Arc::new(move || waker.request_repaint()))
        {
            self.remote.notice = Some((e, std::time::Instant::now()));
            return;
        }
        if let Some(link) = self.remote.new_code() {
            // Screenshot runs print it, so a browser on this computer can
            // pair without a camera (the test in docs/plans/remote-workspace.md).
            if self.shot.is_some() {
                if let Some(path) = std::env::var_os("SYMPHONY_SHOT_QR") {
                    if let Err(e) = save_qr(&link, std::path::Path::new(&path)) {
                        eprintln!("Couldn't save the pairing code: {e}");
                    }
                }
                println!("Pairing link: {link}");
                if let Some(digits) = self.remote.digits() {
                    println!("Pairing digits: {digits}");
                }
            }
            let texture = qr_texture(ctx, &link);
            self.pairing = Some((link, texture));
        }
    }

    /// Preferences > Devices: start or stop, the QR code, trusted devices.
    fn prefs_devices(&mut self, ui: &mut egui::Ui) {
        let hint = |ui: &mut egui::Ui, text: &str| {
            ui.label(
                egui::RichText::new(text)
                    .font(theme::dense())
                    .color(theme::TEXT_SECONDARY),
            );
        };
        hint(
            ui,
            "Use a phone or tablet as an extra panel, through its web browser on the same \
             Wi-Fi. No app, no account, nothing leaves your network.",
        );
        ui.add_space(8.0);
        if let Some(address) = self.remote.address() {
            ui.horizontal(|ui| {
                ui.label(format!("Listening on {address}"));
                if ui.button("Stop").clicked() {
                    self.remote.stop();
                    self.pairing = None;
                    self.devices_stopped = true;
                }
            });
        } else if symphony_ui::widgets::primary_button(ui, "Start", true).clicked() {
            self.devices_stopped = false;
            self.start_pairing(ui.ctx());
        }
        if self.remote.running() && !self.remote.devices.is_empty() {
            hint(
                ui,
                &match self.remote.home() {
                    Some(home) => format!(
                        "Paired devices reconnect by themselves while Symphony is open: open \
                         {home} on them (or their Home Screen icon). No need to pair again."
                    ),
                    None => "Paired devices reconnect by themselves while Symphony is open. No need to pair \
                         again."
                        .to_owned(),
                },
            );
        }
        if self.remote.running() {
            ui.add_space(8.0);
            match (&self.pairing, self.remote.code_left()) {
                (Some((link, texture)), Some(left)) => {
                    // Type the code (the usual way), or scan it.
                    let page = self
                        .remote
                        .home()
                        .or_else(|| self.remote.address().map(|a| a.to_string()))
                        .unwrap_or_default();
                    let page = page.trim_start_matches("http://").to_owned();
                    ui.label("On the phone or tablet, open this in the browser:");
                    ui.add(
                        egui::Label::new(egui::RichText::new(&page).monospace().strong())
                            .selectable(true),
                    );
                    if let Some(digits) = self.remote.digits() {
                        ui.add_space(6.0);
                        ui.label("Then type this code:");
                        let (a, b) = digits.split_at(digits.len() / 2);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("{a} {b}"))
                                    .monospace()
                                    .size(28.0)
                                    .color(theme::TEXT_PRIMARY),
                            )
                            .selectable(true),
                        );
                    }
                    hint(
                        ui,
                        &format!(
                            "Works once, for {}:{:02} more. Only show it to your own devices.",
                            left.as_secs() / 60,
                            left.as_secs() % 60
                        ),
                    );
                    ui.add_space(8.0);
                    egui::CollapsingHeader::new("Or scan a QR code")
                        .id_salt("pairing-qr")
                        .show(ui, |ui| {
                            ui.add(
                                egui::Image::new(texture)
                                    .fit_to_exact_size(egui::vec2(180.0, 180.0)),
                            );
                            ui.add(
                                egui::Label::new(egui::RichText::new(link).monospace().small())
                                    .selectable(true),
                            );
                            hint(
                                ui,
                                "Scan with the phone's camera app. The link carries the key \
                                 that encrypts everything.",
                            );
                        });
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_secs(1));
                }
                _ => {
                    if ui.button("Show a pairing code").clicked() {
                        self.start_pairing(ui.ctx());
                    }
                }
            }
        }
        if let Some((notice, when)) = &self.remote.notice {
            if when.elapsed() < std::time::Duration::from_secs(30) {
                ui.colored_label(theme::STATE_DANGER, notice);
            }
        }
        ui.add_space(12.0);
        ui.label(egui::RichText::new("Paired devices").strong());
        if self.remote.devices.is_empty() {
            hint(ui, "None yet.");
        }
        let mut forget = None;
        for d in &self.remote.devices {
            ui.horizontal(|ui| {
                let on = self.remote.is_connected(&d.id);
                ui.label(&d.name);
                ui.label(
                    egui::RichText::new(if on { "Connected" } else { "Not connected" })
                        .font(theme::dense())
                        .color(theme::TEXT_SECONDARY),
                );
                if ui.button("Forget").clicked() {
                    forget = Some(d.id.clone());
                }
            });
        }
        if let Some(id) = forget {
            self.remote.forget(&id);
        }
        ui.add_space(12.0);
        hint(
            ui,
            "Messages are encrypted. A typed code agrees on a key that nobody listening can \
             work out; a QR code carries one. The page itself loads over plain HTTP, so \
             someone already attacking your network at that moment could change it: pair on \
             networks you trust. A device stays paired until you forget it.",
        );
    }

    /// Keep assisted tools in step with **Use no AI**, record on the scene
    /// when one is used (docs/AI-POLICY.md), and look again while a
    /// Height Map estimate is being worked out.
    fn assisted_tools(&mut self, ctx: &egui::Context) {
        symphony_assist::set_enabled(!self.use_no_ai);
        if !self.use_no_ai && self.s.doc.graph.uses_assisted() {
            let doc = &mut self.s.doc;
            doc.assisted = true;
            // A model for non-commercial work only touched this scene: say
            // so for good, so it's never sold by mistake.
            let model = symphony_assist::depth_model();
            if !model.commercial && symphony_assist::installed(model) {
                doc.non_commercial = true;
            }
        }
        if symphony_render::assist_pending() || self.models.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, device: Option<&DeviceInfo>) {
        let dense = |ui: &mut egui::Ui, text: String, colour: egui::Color32| {
            ui.label(egui::RichText::new(text).font(theme::dense()).color(colour));
        };
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let s = &self.s;
            dense(
                ui,
                format!(
                    "{} × {} · {} fps",
                    s.doc.settings.width, s.doc.settings.height, s.doc.settings.fps
                ),
                theme::TEXT_SECONDARY,
            );
            // The scene's AI record (docs/AI-POLICY.md).
            dense(
                ui,
                if s.doc.non_commercial {
                    "Assisted tools used · non-commercial model".into()
                } else if s.doc.assisted {
                    "Assisted tools used".into()
                } else {
                    "No AI used".into()
                },
                theme::TEXT_SECONDARY,
            );
            if s.doc.column(s.selected).is_some_and(|column| column.locked) {
                dense(ui, "Layer locked".into(), theme::TEXT_PRIMARY);
            }
            if s.tool == Tool::Select && !s.selection.strokes.is_empty() {
                dense(
                    ui,
                    format!("{} selected", s.selection.strokes.len()),
                    theme::TEXT_PRIMARY,
                );
            }
            if s.animate {
                dense(ui, "Auto-key".into(), theme::ACCENT_TIME);
            }
            let notice = s.notice.clone();
            // Notices fade in (Appear), hold, then fade out (Dismiss) and
            // clear, so the bar only ever shows something new.
            const HOLD: f64 = 3.5;
            let now = ui.input(|i| i.time);
            let notice = match (&notice, &self.notice_shown) {
                (Some(n), Some((shown, _))) if n == shown => notice,
                (Some(n), _) => {
                    self.notice_shown = Some((n.clone(), now));
                    notice
                }
                (None, _) => {
                    self.notice_shown = None;
                    None
                }
            };
            let notice_opacity = self.notice_shown.as_ref().map_or(1.0, |(_, since)| {
                use symphony_ui::motion::Motion;
                let age = now - since;
                let fade_in = Motion::Appear.ease((age / Motion::Appear.seconds()) as f32);
                let out = ((age - HOLD) / (Motion::Dismiss.seconds() * 3.0)).clamp(0.0, 1.0) as f32;
                if age < HOLD + Motion::Dismiss.seconds() * 3.0 {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(30));
                }
                (fade_in * (1.0 - Motion::Dismiss.ease(out))).clamp(0.0, 1.0)
            });
            let expired = self
                .notice_shown
                .as_ref()
                .is_some_and(|(_, since)| now - since > HOLD + 0.4);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // The pen's state lives here, in one place (D3.19).
                match device {
                    Some(pen) if pen.in_proximity => {
                        dense(ui, "Pen in range".into(), theme::STATE_OK);
                    }
                    Some(_) => {}
                    None => {
                        dense(
                            ui,
                            "No pen support: using the mouse".into(),
                            theme::TEXT_SECONDARY,
                        );
                    }
                }

                // Activity area (D17.5): background work stays visible.
                let mut jobs: Vec<(String, Option<f32>)> = Vec::new();
                if let Some((done, total)) = self.export.progress() {
                    jobs.push((
                        format!("Exporting frame {done} of {total}"),
                        Some(done as f32 / total.max(1) as f32),
                    ));
                }
                if let Some(d) = &self.codec_download {
                    jobs.push((
                        "Downloading OpenH264".into(),
                        d.total.map(|t| d.done as f32 / t.max(1) as f32),
                    ));
                }
                if let Some(v) = &self.video_import {
                    jobs.push((format!("Importing {}", v.name), None));
                }
                if let Some(i) = &self.sound_import {
                    jobs.push((
                        if i.files == 1 {
                            "Importing sound".into()
                        } else {
                            format!("Importing {} sounds", i.files)
                        },
                        None,
                    ));
                }
                if let Some(i) = &self.image_import {
                    jobs.push((
                        if i.files == 1 {
                            "Importing an image".into()
                        } else {
                            format!("Importing {} images", i.files)
                        },
                        None,
                    ));
                }
                if let Some(b) = &self.brush_import {
                    jobs.push((
                        if b.files == 1 {
                            "Importing brushes".into()
                        } else {
                            format!("Importing brushes from {} files", b.files)
                        },
                        None,
                    ));
                }
                if self.saving.is_some() {
                    jobs.push(("Saving".into(), None));
                }
                if self.autosaving.is_some() {
                    jobs.push(("Autosaving".into(), None));
                }
                for (label, frac) in jobs {
                    ui.add_space(8.0);
                    if let Some(f) = frac {
                        feedback::progress_bar(ui, Some(f), 64.0);
                    }
                    dense(ui, label, theme::TEXT_PRIMARY);
                    feedback::spinner(ui, 12.0);
                }
                // The last notice gets whatever room is left, cut short
                // with an ellipsis (full text on hover), never overlapping.
                if let Some(n) = notice.filter(|_| !expired) {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.multiply_opacity(notice_opacity);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&n)
                                    .font(theme::dense())
                                    .color(theme::TEXT_PRIMARY),
                            )
                            .truncate(),
                        )
                        .on_hover_text(n);
                    });
                }
            });
        });
    }

    /// Screenshot mode: draw sample strokes with the first imported
    /// brushes, to review textured strokes on the canvas.
    fn shot_strokes(&mut self) {
        use symphony_core::stroke::{Point, Stroke, StrokeKind};
        let imported: Vec<_> = self
            .presets
            .brush
            .iter()
            .filter(|p| p.source.is_some())
            .take(6)
            .cloned()
            .collect();
        for (row, p) in imported.iter().enumerate() {
            let b = p.settings;
            if let Some(tex) = b.texture {
                for k in [tex.tip, tex.grain].into_iter().flatten() {
                    brush_import::ensure_texture(&mut self.s.doc, k);
                }
            }
            let y = -170.0 + row as f32 * 60.0;
            let points = (0..=60)
                .map(|i| {
                    let t = i as f32 / 60.0;
                    Point {
                        x: -420.0 + t * 380.0,
                        y: y + (t * std::f32::consts::TAU).sin() * 14.0,
                        pressure: (t * std::f32::consts::PI).sin(),
                        width_offset: 0.0,
                        pen: Default::default(),
                    }
                })
                .collect();
            let st = Stroke {
                id: self.s.doc.ids.fresh(),
                kind: StrokeKind::Brush,
                art: Default::default(),
                swatch: self.s.swatch,
                min_width: b.min_width.min(40.0),
                max_width: b.max_width.min(40.0),
                points,
                tips: Default::default(),
                texture: b.texture,
                shape: Vec::new(),
            };
            let layer = self.s.doc.layers.len().saturating_sub(1);
            self.s.commit_stroke(layer, 1, st);
        }
    }

    /// Brush and preset files dropped anywhere on the window import as
    /// Brush presets; while files hover, say what dropping will do.
    /// Everything search can find, built fresh when it opens or the query
    /// changes (it's small).
    fn switch_workspace(&mut self, workspace: Workspace) {
        if self.workspace != workspace {
            self.workspace = workspace;
            self.maximised = None;
            if workspace == Workspace::Drawing {
                self.s.playing = false;
                self.s.animate = false;
            }
            if let Some(art) = workspace.preferred_art() {
                self.s.set_art(art);
            }
        }
    }

    fn mac_settings_shortcut(&self) -> bool {
        cfg!(target_os = "macos")
            && !Action::ALL.iter().any(|&a| {
                keymap::binding(self.profile, a).is_some_and(|b| {
                    b.key == egui::Key::Comma && b.mods == egui::Modifiers::COMMAND
                })
            })
    }

    fn search_entries(&self) -> Vec<search::Entry> {
        use search::{Command, Entry, Kind, Setting};
        use symphony_core::stroke::ArtLayer;
        let canvas = [View::Camera, View::Drawing];
        let mut out: Vec<Entry> = Vec::new();
        for workspace in Workspace::PRODUCTION_LAYOUTS {
            out.push(Entry::new(
                &format!("Switch to {} workspace", workspace.title()),
                Kind::Action,
                Command::SwitchWorkspace(workspace),
                &format!("workspace.{}", workspace.title()),
            ));
        }

        out.push(
            Entry::new(
                "Align onion skins",
                Kind::Action,
                Command::ShowOnionAlignment,
                "onion.align",
            )
            .words(
                "move reposition rotate scale offset ghost previous next shift and trace \
                 shift trace tracing",
            )
            .ctx(&canvas),
        );
        use symphony_core::guide::GuideKind;
        for kind in GuideKind::ALL {
            let words = match kind {
                GuideKind::OnePoint => "one point 1 point perspective vanishing horizon corridor",
                GuideKind::TwoPoint => "two point 2 point perspective vanishing horizon building",
                GuideKind::ThreePoint => {
                    "three point 3 point perspective vanishing bird's eye worm's eye up down"
                }
                GuideKind::Grid => "square grid ruler field",
                GuideKind::Isometric => "isometric iso grid game pixel axonometric",
                GuideKind::Panorama => "panorama pan curvilinear horizontal pan background",
                GuideKind::VerticalPan => "vertical pan curvilinear tilt up down tall background",
                GuideKind::Ruler => "ruler straight edge parallel line angle",
                GuideKind::Loop => {
                    "360 loop panorama 4 point continuous wrap seam seamless background turn"
                }
                GuideKind::Symmetry => "symmetry mirror kaleidoscope radial mandala flip",
                GuideKind::Pattern => {
                    "pattern tile repeat seamless wallpaper fabric texture half drop brick"
                }
                GuideKind::Fisheye => "fisheye fish eye five point 5 point curvilinear wide",
            };
            out.push(
                Entry::new(
                    &format!("Add {} guide", kind.title().to_lowercase()),
                    Kind::Action,
                    Command::AddGuide(kind),
                    &format!("guide.add.{kind:?}").to_lowercase(),
                )
                .words(&format!("{words} guide drawing guides"))
                .ctx(&canvas),
            );
        }
        for (command, title, id, words) in [
            (
                Command::ShowGuides(true),
                "Show guides",
                "guide.show",
                "perspective grid",
            ),
            (
                Command::ShowGuides(false),
                "Hide guides",
                "guide.hide",
                "perspective grid",
            ),
            (
                Command::SnapToGuides(true),
                "Snap lines to guides",
                "guide.snap",
                "perspective align follow ruler",
            ),
            (
                Command::SnapToGuides(false),
                "Draw freely over guides",
                "guide.free",
                "perspective snapping off align",
            ),
        ] {
            out.push(
                Entry::new(title, Kind::Action, command, id)
                    .words(words)
                    .ctx(&canvas),
            );
        }
        // The Line tool's shapes ("circle", "square", "triangle"). Line
        // itself is the Line tool's own entry.
        for (shape, words) in [
            (
                session::LineShape::Ellipse,
                "circle oval round ellipse shape",
            ),
            (session::LineShape::Rectangle, "square box rectangle shape"),
            (session::LineShape::Triangle, "triangle shape"),
        ] {
            out.push(
                Entry::new(
                    shape.title(),
                    Kind::Tool,
                    Command::LineShape(shape),
                    &format!("tool.line.{}", shape.title().to_lowercase()),
                )
                .words(words)
                .ctx(&canvas),
            );
        }
        for mode in session::LineSculpt::ALL {
            out.push(
                Entry::new(
                    mode.title(),
                    Kind::Tool,
                    Command::LineSculpt(mode),
                    mode.id(),
                )
                .words("line editor sculpt width pressure")
                .ctx(&canvas),
            );
        }
        #[cfg(target_os = "macos")]
        out.push(
            Entry::new(
                "Pick colour from screen",
                Kind::Action,
                Command::PickScreenColour,
                "colour.pick-screen",
            )
            .words("eyedropper sample pixel desktop monitor color")
            .ctx(&[
                View::Colour,
                View::Camera,
                View::Drawing,
                View::ToolProperties,
            ]),
        );
        if self.s.has_selected_points() {
            let label = if self.s.show_selected_points {
                "Hide selected points"
            } else {
                "Show selected points"
            };
            out.push(
                Entry::new(
                    label,
                    Kind::Action,
                    Command::Action(Action::ToggleSelectedPoints),
                    "drawing.show-points",
                )
                .words("display vector control points vertices")
                .ctx(&[View::Drawing, View::Camera]),
            );
        }
        out.push(
            Entry::new(
                "Cutter",
                Kind::Tool,
                Command::Action(Action::SelectCutter),
                "drawing.cutter",
            )
            .words("cut split selection lasso")
            .ctx(&[View::Drawing, View::Camera, View::ToolProperties]),
        );
        if self.s.can_reduce_points() {
            out.push(
                Entry::new(
                    "Reduce stroke points",
                    Kind::Action,
                    Command::ReduceStrokePoints,
                    "drawing.reduce-points",
                )
                .words("simplify vector line remove control points")
                .ctx(&[View::Drawing, View::Camera, View::ToolProperties]),
            );
        }
        let node_views = vec![View::Node, View::NodeLibrary];
        out.push(
            Entry::new(
                "Arrange Nodes",
                Kind::Node,
                Command::Action(Action::ArrangeNodes),
                "node.arrange",
            )
            .words("auto arrange layout tidy graph")
            .ctx(&node_views),
        );
        for (action, words) in [
            (
                Action::GroupNodes,
                "group nodes folder collapse tidy combine",
            ),
            (Action::UngroupNodes, "ungroup explode break apart group"),
            (Action::EnterGroup, "enter open inside group"),
            (Action::ExitGroup, "exit leave close parent up group"),
        ] {
            out.push(
                Entry::new(
                    action.name(),
                    Kind::Node,
                    Command::Action(action),
                    action.id(),
                )
                .words(words)
                .ctx(&node_views),
            );
        }
        if let Some(id) = views::node::selected_node(&self.s) {
            if let Some(label) = views::node::smart_joint_label(&self.s, id) {
                out.push(
                    Entry::new(
                        label,
                        Kind::Node,
                        Command::ToggleSmartJoint(id),
                        "node.smart-joint",
                    )
                    .words("inverse kinematics ik bone rig elbow knee")
                    .ctx(&node_views),
                );
            }
            if let Some(label) = views::node::drawing_conversion_label(&self.s, id) {
                out.push(
                    Entry::new(
                        label,
                        Kind::Node,
                        Command::ConvertDrawing(id),
                        "node.convert-drawing",
                    )
                    .words("convert change drawing mask matte regular artwork")
                    .ctx(&node_views),
                );
            }
        }
        for kind in views::node::addable_nodes() {
            let name = views::node::kind_label(&kind);
            let filter_words;
            use symphony_core::graph::{Effect, NodeKind};
            let aliases = match &kind {
                NodeKind::Composite => "node create insert composite combine stack merge inputs",
                NodeKind::Skeleton(_) => "node create start rig skeleton puppet",
                NodeKind::Bone(_) => "node create extend rig bone limb joint",
                NodeKind::Effect(Effect::Blur { .. }) => {
                    "node create insert effect box gaussian motion directional radial spin zoom \
                     blur trail smear bokeh lens depth of field variable focus"
                }
                NodeKind::Effect(Effect::Time { .. }) => {
                    "node create insert effect time posterize twos threes hold step stutter \
                     offset delay retime"
                }
                NodeKind::Peg(p) if !p.motions.is_empty() && name != "Peg" => {
                    use symphony_core::motion::MotionKind;
                    match p.motions[0].kind {
                        MotionKind::Shake(_) => {
                            "node create motion peg shake quake camera shake impact jitter \
                             vibrate tremble wiggle"
                        }
                        MotionKind::Orbit { .. } => {
                            "node create motion peg orbit circle round ellipse loop cycle"
                        }
                        MotionKind::Bounce { .. } => {
                            "node create motion peg bounce hop jump ball squash cycle"
                        }
                        MotionKind::Pendulum { .. } => {
                            "node create motion peg pendulum swing sway hang cycle"
                        }
                        MotionKind::Spin { .. } => {
                            "node create motion peg spin rotate turn wheel propeller"
                        }
                        _ => "node create motion peg",
                    }
                }
                NodeKind::Effect(Effect::Filter { filter, .. }) => {
                    filter_words = format!("node create insert effect filter {}", filter.words());
                    &filter_words
                }
                _ => "node create insert effect",
            };
            let key_name = if matches!(kind, NodeKind::Composite) {
                "Composite"
            } else {
                name
            };
            let mut entry = Entry::new(
                &format!("Add {name}"),
                Kind::Node,
                Command::AddNode(kind),
                &format!("node.add.{key_name}"),
            )
            .words(aliases);
            entry.context.clone_from(&node_views);
            out.push(entry);
        }
        {
            let mut entry = Entry::new(
                "Add Smart Chart",
                Kind::Node,
                Command::AddNode(views::node::smart_chart()),
                "node.add.Smart Chart",
            )
            .words(
                "node create chart smart timing spacing motion path arc trajectory guide \
                 breakdown key pose",
            );
            entry.context.clone_from(&node_views);
            out.push(entry);
            out.push(
                Entry::new(
                    "Follow Smart Chart",
                    Kind::Action,
                    Command::FollowChart,
                    "chart.follow",
                )
                .words(
                    "chart smart follow motion path drive attach move along peg layer \
                     trajectory",
                ),
            );
            // Every chart in the scene, by name: straight back to editing it.
            for (id, node) in self.s.doc.graph.nodes() {
                if matches!(node.kind, symphony_core::graph::NodeKind::Chart(_)) {
                    out.push(
                        Entry::new(
                            &format!("Edit {}", node.name),
                            Kind::Go,
                            Command::EditChart(id),
                            &format!("chart.edit.{}", id.0),
                        )
                        .words("smart chart select open motion path"),
                    );
                }
            }
        }
        // The manual: every page, and every section on it ("Manual: Draw
        // the path (Smart Charts)"), straight to that heading.
        for page in symphony_manual::PAGES {
            out.push(
                Entry::new(
                    &format!("Manual: {}", page.title()),
                    Kind::Manual,
                    Command::OpenManual(page.slug, None),
                    &format!("manual.{}", page.slug),
                )
                .words("help manual documentation docs guide how learn"),
            );
            for section in page.sections().into_iter().filter(|s| s.level == 2) {
                out.push(
                    Entry::new(
                        &format!("Manual: {} ({})", section.title, page.title()),
                        Kind::Manual,
                        Command::OpenManual(page.slug, Some(section.anchor.clone())),
                        &format!("manual.{}.{}", page.slug, section.anchor),
                    )
                    .words("help manual documentation how"),
                );
            }
        }
        // Every blend mode is its own search result ("subtract", "glow",
        // "shadow"...), adding a Blend Modes node already set to it.
        for mode in symphony_core::graph::BlendMode::ALL {
            let kind =
                symphony_core::graph::NodeKind::Effect(symphony_core::graph::Effect::Blend {
                    mode,
                    amount: 1.0,
                });
            let mut entry = Entry::new(
                &format!("Blend mode: {}", mode.title()),
                Kind::Node,
                Command::AddNode(kind),
                &format!("node.add.blend.{}", mode.title()),
            )
            .words(&format!(
                "blend modes layer mode composite {}",
                mode.words()
            ));
            entry.context.clone_from(&node_views);
            out.push(entry);
        }
        for extra in self
            .extras
            .iter()
            .filter(|e| matches!(e.manifest.kind.as_str(), extras::NODE_GROUP | extras::NODE))
        {
            out.push(
                Entry::new(
                    &format!("Add {}", extra.manifest.name),
                    Kind::Node,
                    Command::AddExtra(extra.dir.clone()),
                    &format!("extra.{}", extra.manifest.name),
                )
                .words(&format!(
                    "extra tool node group {}",
                    extra.manifest.description
                ))
                .ctx(&node_views),
            );
        }
        let mut drawing = Entry::new(
            "Add Drawing node",
            Kind::Node,
            Command::AddDrawingNode,
            "node.add.drawing",
        )
        .words("create insert drawing layer");
        drawing.context = node_views;
        out.push(drawing);
        for a in Action::ALL {
            if matches!(
                a,
                Action::Search
                    | Action::Timeline(_)
                    | Action::SelectCutter
                    | Action::ToggleSelectedPoints
                    | Action::ArrangeNodes
                    | Action::GroupNodes
                    | Action::UngroupNodes
                    | Action::EnterGroup
                    | Action::ExitGroup
                    | Action::ShowNodeProperties
                    | Action::RenderNodePreview
                    | Action::ResetNodeView
                    | Action::ToggleCameraEffects
                    | Action::ToggleAutoKey
                    | Action::ToggleLayerVisible
            ) {
                continue;
            }
            let id = a.id();
            let (kind, ctx): (Kind, Vec<View>) = match id.split('.').next().unwrap_or("") {
                "tool" => (
                    Kind::Tool,
                    vec![View::Camera, View::Drawing, View::ToolProperties],
                ),
                "timing" | "frame" | "playback" | "layer" => {
                    (Kind::Action, vec![View::Timeline, View::Xsheet])
                }
                "view" | "drawing" | "onion" | "chart" => (Kind::Action, canvas.to_vec()),
                _ => (Kind::Action, Vec::new()),
            };
            // Harmony's names for the same job, so its users find it.
            let harmony = match a {
                Action::PreviousVersion => " restore backup recover earlier save history",
                Action::ToolLineEditor => {
                    " contour editor pencil editor centerline editor smooth editor reshape \
                     points thickness width"
                }
                _ => "",
            };
            out.push(
                Entry::new(a.name(), kind, Command::Action(a), id)
                    .words(&format!("{}{harmony}", id.replace(['.', '_'], " ")))
                    .ctx(&ctx),
            );
        }
        let timing_views = [View::Timeline, View::Xsheet];
        out.push(
            Entry::new(
                "Add timeline bookmark",
                Kind::Action,
                Command::AddBookmark,
                "timeline.bookmark.add",
            )
            .words("frame marker range note")
            .ctx(&timing_views),
        );
        for bookmark in self
            .s
            .doc
            .bookmarks
            .iter()
            .filter(|bookmark| bookmark.start <= self.s.length())
        {
            out.push(
                Entry::new(
                    &format!("Bookmark: {}", bookmark.name),
                    Kind::Go,
                    Command::GoToFrame(bookmark.start),
                    &format!("timeline.bookmark.{}", bookmark.id.0),
                )
                .words(&bookmark.notes)
                .ctx(&timing_views),
            );
        }
        for action in views::timing::TimelineAction::ALL {
            let binding = if action == views::timing::TimelineAction::Extend {
                Action::IncreaseExposure
            } else {
                Action::Timeline(action)
            };
            out.push(
                Entry::new(
                    action.label(),
                    Kind::Action,
                    Command::Action(binding),
                    action.id(),
                )
                .words(action.keywords())
                .ctx(&timing_views),
            );
        }
        for (id, name) in self.s.element_drawings(self.s.selected) {
            out.push(
                Entry::new(
                    &format!("Reuse Drawing {name}"),
                    Kind::Action,
                    Command::ReuseDrawing(id),
                    &format!("timeline.reuse.{}", id.0),
                )
                .words("insert existing drawing exposure frame")
                .ctx(&timing_views),
            );
        }
        out.push(
            Entry::new(
                "Camera Settings",
                Kind::Setting,
                Command::CameraSettings,
                "camera.settings",
            )
            .words(
                "camera node lens field of view depth of field focus pull rack blur aperture \
                 f-stop bokeh exposure white balance temperature tint saturation glow bloom \
                 halation vignette look film grain vhs tape 8mm super 8 camcorder retro \
                 scanlines tracking colour bleed chromatic aberration fringe dust flicker \
                 gate weave soft",
            ),
        );
        for (step, how) in [(1, "on Ones"), (2, "on Twos"), (3, "on Threes")] {
            out.push(
                Entry::new(
                    &format!("Motion Assist {how}"),
                    Kind::Action,
                    Command::MakeInbetweens(step),
                    &format!("tween.make.{step}"),
                )
                .words("make inbetweens make in-betweens inbetween in-between tween auto draw between keys interpolate morph shadows effects fx breakdowns")
                .ctx(&timing_views),
            );
        }
        out.push(
            Entry::new(
                "Update Motion Assist",
                Kind::Action,
                Command::UpdateInbetweens,
                "tween.update",
            )
            .words("update in-betweens inbetweens inbetween in-between tween redraw refresh keys changed match")
            .ctx(&timing_views),
        );
        out.push(
            Entry::new(
                "Motion Assist Matches",
                Kind::Action,
                Command::MatchInbetweens,
                "tween.match",
            )
            .words("fix in-between matches inbetween in-between tween match pair partner line wrong swap flip direction")
            .ctx(&timing_views),
        );
        out.push(
            Entry::new(
                "Remove Motion Assist",
                Kind::Action,
                Command::RemoveInbetweens,
                "tween.remove",
            )
            .words("remove in-betweens inbetweens inbetween in-between tween delete undo hold key")
            .ctx(&timing_views),
        );
        for fps in [12.0, 24.0, 30.0, 48.0] {
            out.push(
                Entry::new(
                    &format!("Set Scene to {fps} FPS"),
                    Kind::Setting,
                    Command::SetFrameRate(fps),
                    &format!("timing.fps.{fps}"),
                )
                .words("frame rate playback speed")
                .ctx(&timing_views),
            );
        }
        for (title, command, key, words, views) in [
            (
                "Open Node Properties",
                Command::Action(Action::ShowNodeProperties),
                "node.properties",
                "inspect layer settings",
                &[View::Node, View::LayerProperties][..],
            ),
            (
                "Toggle Camera Effects",
                Command::Action(Action::ToggleCameraEffects),
                "camera.effects",
                "render camera preview draft bypass effects",
                &[View::Camera][..],
            ),
            (
                "Render Node Preview",
                Command::Action(Action::RenderNodePreview),
                "node.preview",
                "display camera effects",
                &[View::Node, View::Camera][..],
            ),
            (
                "Reset Node View",
                Command::Action(Action::ResetNodeView),
                "node.reset",
                "reset pan zoom",
                &[View::Node][..],
            ),
            (
                "Add Colour Swatch",
                Command::AddSwatch,
                "colour.add",
                "new color palette",
                &[View::Colour][..],
            ),
            (
                "Toggle Auto-key",
                Command::Action(Action::ToggleAutoKey),
                "timing.animate",
                "auto key animation animate mode",
                &[View::LayerProperties, View::Timeline][..],
            ),
            (
                "Reset This Workspace",
                Command::ResetWorkspace,
                "workspace.reset",
                "restore panels default docking",
                &[][..],
            ),
            (
                "Update Symphony",
                Command::UpdateApp,
                "app.update",
                "rebuild latest version",
                &[][..],
            ),
        ] {
            out.push(
                Entry::new(title, Kind::Action, command, key)
                    .words(words)
                    .ctx(views),
            );
        }
        // Views: bring a tab to the front.
        for v in View::ALL {
            let title = if v == View::Multiplane {
                v.title().to_owned()
            } else {
                format!("{} view", v.title())
            };
            out.push(
                Entry::new(
                    &title,
                    Kind::View,
                    Command::ShowView(v),
                    &format!("view.show.{v:?}"),
                )
                .words(match v {
                    View::Multiplane => {
                        "window panel tab parallax depth side staging stage 3d orbit guides"
                    }
                    View::ColourLab => {
                        "window panel tab light lighting shading shadow highlight sphere cube \
                         rim bounce blend mode recipe multiply screen cel tones"
                    }
                    View::Reference => {
                        "window panel tab reference ref board moodboard mood pureref pictures \
                         photos images inspiration notes model sheet"
                    }
                    _ => "window panel tab",
                }),
            );
        }
        // Export, by format.
        for (title, f, w) in [
            (
                "Export movie (MP4)",
                symphony_render::Format::Mp4Movie,
                "video h264 mp4 film",
            ),
            (
                "Export GIF",
                symphony_render::Format::AnimatedGif,
                "animated loop",
            ),
            (
                "Export image sequence (PNG)",
                symphony_render::Format::PngSequence,
                "frames pictures still",
            ),
        ] {
            out.push(
                Entry::new(
                    title,
                    Kind::Action,
                    Command::OpenExport(f),
                    &format!("export.{f:?}"),
                )
                .words(w),
            );
        }
        out.push(
            Entry::new("Lasso Fill", Kind::Tool, Command::LassoFill, "paint.None")
                .words("freehand solid silhouette region fill brush")
                .ctx(&[View::Camera, View::Drawing, View::ToolProperties]),
        );
        out.push(
            Entry::new(
                "New brush from current settings",
                Kind::Action,
                Command::NewBrush,
                "brush.new",
            )
            .words("custom duplicate create save preset tip grain")
            .ctx(&[View::Drawing, View::Camera, View::ToolProperties]),
        );
        // Settings.
        let settings: [(&str,Setting,&str);12]=[
            ("Colour inside lines", Setting::ColourInsideLines, "color inside the lines stay within ink boundaries walls brush pencil colour art"),
            (
                "Brush size cursor",
                Setting::BrushSizeCursor,
                "circle outline cursor",
            ),
            (
                "Brush size follows zoom",
                Setting::SizeFollowsZoom,
                "screen relative",
            ),
            (
                "Support Overlay and Underlay Arts",
                Setting::OverlayUnderlay,
                "art layers advanced",
            ),
            (
                "Interface animations",
                Setting::InterfaceAnimations,
                "motion reduce",
            ),
            (
                "Interface effects (blur, glass, shadows)",
                Setting::InterfaceEffects,
                "slow computer performance fast lighter low end blur glass shadow",
            ),
            ("Use no AI", Setting::UseNoAi, "ai machine learning assist"),
            (
                "Connect device",
                Setting::ConnectDevice,
                "phone tablet ipad iphone android remote wireless wifi qr code second screen pair pairing",
            ),
            (
                "Harmony shortcut profile",
                Setting::ProfileHarmony,
                "keys keyboard toon boom",
            ),
            (
                "Symphony shortcut profile",
                Setting::ProfileSymphony,
                "keys keyboard",
            ),
            (
                "Stroke detail (points kept per line)",
                Setting::StrokeDetail,
                "smooth points curve optimise jaggy wobbly",
            ),
            (
                "Stage colour",
                Setting::StageColour,
                "grey gray background canvas paper",
            ),
        ];
        for (title, s, w) in settings {
            out.push(
                Entry::new(
                    title,
                    Kind::Setting,
                    Command::Setting(s),
                    &format!("setting.{s:?}"),
                )
                .words(w),
            );
        }
        out.push(
            Entry::new(
                "Preferences",
                Kind::Setting,
                Command::OpenPreferences,
                "prefs",
            )
            .words("settings options accessibility reduce motion transparency increase contrast follow mac display"),
        );
        // Tool size and layer visibility.
        out.push(
            Entry::new(
                "Bigger tool size",
                Kind::Action,
                Command::ToolSizeBy(1.25),
                "size.up",
            )
            .words("increase thicker larger brush pencil eraser")
            .ctx(&[View::Camera, View::Drawing, View::ToolProperties]),
        );
        out.push(
            Entry::new(
                "Smaller tool size",
                Kind::Action,
                Command::ToolSizeBy(0.8),
                "size.down",
            )
            .words("decrease thinner finer brush pencil eraser")
            .ctx(&[View::Camera, View::Drawing, View::ToolProperties]),
        );
        out.push(
            Entry::new(
                "Hide or show the selected layer",
                Kind::Action,
                Command::Action(Action::ToggleLayerVisible),
                "layer.visible",
            )
            .words("visibility eye")
            .ctx(&[View::Timeline, View::Xsheet]),
        );
        // Art layers.
        let mut arts = vec![
            (ArtLayer::LineArt, "Line Art"),
            (ArtLayer::ColourArt, "Colour Art"),
        ];
        if self.s.overlay_underlay {
            arts.push((ArtLayer::Overlay, "Overlay Art"));
            arts.push((ArtLayer::Underlay, "Underlay Art"));
        }
        arts.push((ArtLayer::Sketch, "Sketch"));
        for (art, name) in arts {
            out.push(
                Entry::new(
                    &format!("Draw on {name}"),
                    Kind::Action,
                    Command::SetArt(art),
                    &format!("art.{art:?}"),
                )
                .words("art layer")
                .ctx(&canvas),
            );
        }
        // The scene's layers, colours and the user's presets.
        for i in 0..self.s.layer_count() {
            let name = self.s.layer_name(i);
            out.push(
                Entry::new(
                    &format!("Layer {name}"),
                    Kind::Layer,
                    Command::SelectLayer(i),
                    &format!("layer.{name}"),
                )
                .ctx(&[View::Timeline, View::Xsheet, View::Node]),
            );
        }
        for sw in &self.s.doc.palette.swatches {
            out.push(
                Entry::new(
                    &format!("Colour {}", sw.name),
                    Kind::Colour,
                    Command::SelectSwatch(sw.id),
                    &format!("colour.{}", sw.name),
                )
                .words("swatch palette")
                .ctx(&[View::Colour]),
            );
        }
        for (pencil, list) in [(false, &self.presets.brush), (true, &self.presets.pencil)] {
            for p in list {
                let tool = if pencil { "Pencil" } else { "Brush" };
                use symphony_core::stroke::Medium;
                let aliases = match p.settings.texture.map(|t| t.medium) {
                    Some(Medium::Smear) => "smudge blend drag pixel brush",
                    Some(Medium::Airbrush) => "spray soft pixel brush",
                    Some(Medium::Wash | Medium::Bloom) => "watercolor wet pigment pixel brush",
                    _ => "",
                };
                out.push(
                    Entry::new(
                        &format!("{tool} preset {}", p.name),
                        Kind::Preset,
                        Command::UsePreset {
                            pencil,
                            name: p.name.clone(),
                        },
                        &format!("preset.{tool}.{}", p.name),
                    )
                    .words(p.source.as_deref().unwrap_or(""))
                    .words(aliases)
                    .ctx(&[View::ToolProperties]),
                );
            }
        }
        for entry in &mut out {
            match &entry.command {
                Command::Action(action) => {
                    entry.shortcut = keymap::label(self.profile, *action);
                    entry.place = menu::path(*action).unwrap_or_default();
                }
                Command::AddNode(kind) => {
                    entry.place = format!("Insert → {}", views::node::library_group(kind));
                }
                Command::OpenPreferences => {
                    entry.place = "Edit".into();
                    if self.mac_settings_shortcut() {
                        entry.shortcut = "Cmd+,".into();
                    }
                }
                Command::AddDrawingNode => entry.place = "Insert".into(),
                Command::AddExtra(_) => entry.place = "Insert → Extra tools".into(),
                _ => {}
            }
        }
        out.retain(|entry| entry.command.available_in(self.workspace));
        out
    }

    /// Show the search box when open, and run what is chosen.
    fn search_box(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.palette.take() else {
            return;
        };
        st.workspace = self.workspace;
        let mut entries = self.search_entries();
        if st.query.trim().eq_ignore_ascii_case("undo") {
            let applied: Vec<_> = self
                .s
                .history
                .entries()
                .take(self.s.history.undo_len())
                .collect();
            for (index, name) in applied.into_iter().rev().take(4).enumerate() {
                entries.push(search::Entry::new(
                    &format!("Undo through {name}"),
                    search::Kind::Action,
                    search::Command::UndoThrough(index + 1),
                    &format!("history.undo.{index}"),
                ));
            }
        }
        let uses = self.search_uses.clone();
        match views::palette::ui(
            ctx,
            &mut st,
            &entries,
            &|k| uses.get(k).copied().unwrap_or(0),
            self.profile,
        ) {
            views::palette::Outcome::Open | views::palette::Outcome::Closing => {
                self.palette = Some(st)
            }
            views::palette::Outcome::Closed => {}
            views::palette::Outcome::Chosen(cmd, key) => {
                *self.search_uses.entry(key).or_insert(0) += 1;
                self.run_command(ctx, *cmd);
                // Fade out after running it.
                st.closing = true;
                self.palette = Some(st);
            }
        }
    }

    fn run_command(&mut self, ctx: &egui::Context, cmd: search::Command) {
        if !cmd.available_in(self.workspace) {
            return;
        }
        use search::{Command, Setting};
        match cmd {
            Command::LineShape(shape) => {
                self.s.tool = Tool::Line;
                self.s.line_shape = shape;
            }
            Command::LineSculpt(mode) => {
                self.s.tool = Tool::LineEditor;
                self.s.line_sculpt = mode;
                self.s.line_points.clear();
            }
            Command::AddGuide(kind) => {
                self.s.add_guide(kind);
                self.s.tool = Tool::Guides;
            }
            Command::ShowGuides(on) => {
                let mut guides = self.s.doc.guides.clone();
                guides.shown = on;
                self.s.set_guides(guides, false);
            }
            Command::SnapToGuides(on) => {
                let mut guides = self.s.doc.guides.clone();
                guides.snap = on;
                guides.shown |= on;
                self.s.set_guides(guides, false);
            }
            Command::ShowOnionAlignment => {
                self.s.begin_onion_alignment();
                if !matches!(self.hovered_view, Some(View::Camera | View::Drawing)) {
                    self.maximised = None;
                    self.show_view(View::Camera);
                }
            }
            Command::UndoThrough(steps) => {
                for _ in 0..steps.min(self.s.history.undo_len()) {
                    self.s.undo();
                }
            }

            Command::Action(a) => self.run(ctx, a),
            Command::SwitchWorkspace(workspace) => self.switch_workspace(workspace),
            Command::ShowView(v) => {
                self.maximised = None;
                self.show_floating(ctx, v);
            }
            Command::OpenPreferences => self.open_preferences(),
            Command::AddExtra(dir) => {
                let found = self.extras.iter().find(|e| e.dir == dir);
                if let Some(extra) = found.filter(|e| e.manifest.kind == extras::NODE) {
                    match extras::load_code(extra) {
                        Ok(source) => views::node::add_code_node(
                            &mut self.s,
                            &mut self.node_view,
                            &extra.manifest.name,
                            &source,
                        ),
                        Err(e) => self.s.note(e),
                    }
                    return;
                }
                match found.map(extras::load_group) {
                    Some(Ok(group)) => {
                        // To the right of everything already in the graph.
                        let right = self
                            .s
                            .doc
                            .node_positions
                            .values()
                            .map(|p| p[0])
                            .fold(0.0_f32, f32::max);
                        extras::insert(&mut self.s, &group, [right + 220.0, 100.0]);
                    }
                    Some(Err(e)) => self.s.note(e),
                    None => self
                        .s
                        .note("That extra isn't installed any more.".to_owned()),
                }
            }
            Command::OpenExport(f) => self.export.open(f, &self.s),
            Command::Setting(s) => {
                let flip = |b: &mut bool, name: &str, notice: &mut Option<String>| {
                    *b = !*b;
                    *notice = Some(format!("{name}: {}", if *b { "on" } else { "off" }));
                };
                let notice = &mut self.s.notice;
                match s {
                    Setting::ColourInsideLines => flip(
                        &mut self.s.colour_inside_lines,
                        "Colour inside lines (Colour Art)",
                        notice,
                    ),
                    Setting::BrushSizeCursor => {
                        flip(&mut self.s.brush_size_cursor, "Brush size cursor", notice)
                    }
                    Setting::SizeFollowsZoom => flip(
                        &mut self.s.size_follows_zoom,
                        "Brush size follows zoom",
                        notice,
                    ),
                    Setting::OverlayUnderlay => flip(
                        &mut self.s.overlay_underlay,
                        "Overlay and Underlay Arts",
                        notice,
                    ),
                    Setting::InterfaceEffects => {
                        self.interface_effects = !self.interface_effects;
                        self.display
                            .apply(ctx, self.interface_effects, self.interface_animations);
                    }
                    Setting::InterfaceAnimations => {
                        self.interface_animations = !self.interface_animations;
                        self.display
                            .apply(ctx, self.interface_effects, self.interface_animations);
                    }
                    Setting::UseNoAi => self.use_no_ai = !self.use_no_ai,
                    Setting::ProfileHarmony => self.profile = Profile::Harmony,
                    Setting::ProfileSymphony => self.profile = Profile::Symphony,
                    Setting::StrokeDetail => {
                        self.prefs_page = PrefsPage::Drawing;
                        self.open_preferences();
                    }
                    Setting::StageColour => {
                        self.prefs_page = PrefsPage::Canvas;
                        self.open_preferences();
                    }
                    Setting::ConnectDevice => {
                        self.prefs_page = PrefsPage::Devices;
                        self.open_preferences();
                        self.start_pairing(ctx);
                    }
                }
            }
            Command::ReduceStrokePoints => self.s.reduce_points(),
            #[cfg(target_os = "macos")]
            Command::PickScreenColour => screen_colour::pick(ctx, self.s.key.clone()),
            Command::AddBookmark => self.timing.new_bookmark(&self.s),
            Command::GoToFrame(f) => self.s.frame = f.clamp(1, self.s.length()),
            Command::SetZoom(z) => {
                self.camera.set_zoom(z);
                self.drawing.set_zoom(z);
            }
            Command::SetToolSize(n) => self.set_tool_size(|_| n),
            Command::ToolSizeBy(k) => self.set_tool_size(|w| w * k),
            Command::InsertInbetweens(count) => self
                .s
                .insert_inbetweens(count.min(100_000u32.saturating_sub(self.s.length()))),
            Command::RemoveFrames(count) => self.s.remove_frames(count),
            Command::ReuseDrawing(id) => self
                .s
                .insert_exposure(crate::session::InsertExposure::Reuse(id)),
            Command::SetFrameRate(fps) => self.s.set_frame_rate(fps),
            Command::AddSwatch => self.s.add_swatch(),
            Command::ResetWorkspace => {
                *self.layout_mut() = self.workspace.preset();
                self.maximised = None;
            }
            Command::UpdateApp => self.guard(ctx, Pending::Update),
            Command::SetLength(n) => self.s.set_length(n),
            Command::SelectLayer(i) => self.s.selected = i,
            Command::SelectSwatch(id) => self.s.swatch = id,
            Command::LassoFill => panels::select_lasso_fill(&mut self.s),
            Command::NewBrush => {
                let pencil = self.s.tool == Tool::Pencil;
                let (tool, b) = if pencil {
                    (presets::PresetTool::Pencil, self.s.pencil)
                } else {
                    self.s.tool = Tool::Brush;
                    self.s.lasso_fill = false;
                    (presets::PresetTool::Brush, self.s.brush)
                };
                let name = self.presets.add(
                    tool,
                    if pencil {
                        "Custom Pencil"
                    } else {
                        "Custom Brush"
                    },
                    b,
                );
                self.open_tool_properties();
                self.s.note(format!(
                    "Created {name}. Choose Update preset to save edits."
                ));
            }
            Command::UsePreset { pencil, name } => {
                let list = if pencil {
                    &self.presets.pencil
                } else {
                    &self.presets.brush
                };
                if let Some(p) = list.iter().find(|p| p.name == name).cloned() {
                    if pencil {
                        self.s.pencil = p.settings;
                        self.s.tool = Tool::Pencil;
                    } else {
                        panels::apply_preset(&mut self.s, p.settings);
                        self.s.tool = Tool::Brush;
                    }
                    let tool = if pencil {
                        presets::PresetTool::Pencil
                    } else {
                        presets::PresetTool::Brush
                    };
                    self.presets.set_current(tool, Some(name));
                }
            }
            Command::SetArt(a) => self.s.set_art(a),
            // With several frames chosen in the Timeline, every gap between
            // keys in them; otherwise from the key at the playhead.
            Command::MakeInbetweens(step) => {
                let made = match self.timing.chosen_frames() {
                    Some((layers, frames)) => self.s.make_inbetweens_in(&layers, frames, step),
                    None => self.s.make_inbetweens(step).map(|()| 1),
                };
                timing::tween_note(&mut self.s, made);
            }
            Command::UpdateInbetweens => match self.s.update_inbetweens() {
                Ok(0) => self.s.note("In-betweens drawn again."),
                Ok(kept) => self.s.note(format!(
                    "In-betweens drawn again, except {kept} you changed by hand."
                )),
                Err(e) => self.s.note(e),
            },
            Command::MatchInbetweens => {
                if let Err(e) = self.s.open_matches() {
                    self.s.note(e);
                }
            }
            Command::RemoveInbetweens => {
                if let Err(e) = self.s.remove_inbetweens() {
                    self.s.note(e);
                }
            }
            Command::CameraSettings => {
                views::node::show_camera_properties(&mut self.s, &mut self.node_view)
            }
            Command::ConvertDrawing(id) => views::node::convert_drawing(&mut self.s, id),
            Command::ToggleSmartJoint(id) => views::node::toggle_smart_joint(&mut self.s, id),
            Command::AddDrawingNode => {
                self.s.add_layer();
                if let Some(layer) = self.s.doc.layers.get(self.s.selected) {
                    self.s.select_graph_node(layer.node, true);
                }
            }
            Command::AddNode(kind) => {
                views::node::add_from_search(&mut self.s, &mut self.node_view, kind)
            }
            Command::FollowChart => self.s.follow_chart(),
            Command::EditChart(id) => {
                self.s.select_graph_node(id, true);
                self.s.fit_tool_to_context();
            }
            Command::OpenManual(slug, anchor) => {
                self.manual.open(slug, anchor);
                self.show_manual(ctx);
            }
        }
    }

    /// Change the current drawing tool's maximum size (minimum follows).
    fn set_tool_size(&mut self, f: impl Fn(f32) -> f32) {
        self.s.scale_tool_size(f);
    }

    /// File > Import…: pick any files Symphony can bring in.
    fn import_dialog(&mut self, ctx: &egui::Context) {
        let files = rfd::FileDialog::new()
            .set_title("Import")
            .add_filter("Everything Symphony can import", &import::extensions())
            .pick_files();
        if let Some(paths) = files {
            self.import_paths(ctx, paths);
        }
    }

    /// Bring in any files, from Import… or dropped on the window: each goes
    /// to the importer for its kind.
    fn import_paths(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        use import::Kind;
        let mut by_kind: std::collections::BTreeMap<u8, Vec<PathBuf>> = Default::default();
        let mut notes = Vec::new();
        for p in paths {
            let slot = match import::classify(&p) {
                Kind::Image => 0,
                Kind::Brush => 1,
                Kind::Preset => 2,
                Kind::Project => 3,
                Kind::HarmonyScene => 4,
                Kind::Sound => 5,
                Kind::Video => 6,
                Kind::Unknown => 7,
            };
            by_kind.entry(slot).or_default().push(p);
        }
        let name = |p: &PathBuf| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        for (slot, paths) in by_kind {
            match slot {
                0 => {
                    let only_svg = paths
                        .iter()
                        .all(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")));
                    if self.image_import.is_some() || self.image_import_asking.is_some() {
                        notes.push(
                            "Still importing the last images. Try these again in a moment.".into(),
                        );
                    } else if self.shot.is_some()
                        && std::env::var_os("SYMPHONY_SHOT_IMPORT_ASK").is_none()
                    {
                        self.image_import = Some(import::ImageImport::finished(
                            paths,
                            import::ImportOptions {
                                fps: self.s.doc.settings.fps,
                                ..Default::default()
                            },
                        ));
                    } else if only_svg {
                        // Nothing to ask: SVG is always a vector drawing.
                        let opts = import::ImportOptions {
                            fps: self.s.doc.settings.fps,
                            ..self.import_options
                        };
                        self.image_import = Some(import::ImageImport::start(paths, opts, ctx));
                    } else {
                        // SYMPHONY_SHOT_IMPORT_ASK=colour shows the question
                        // in a screenshot run, set to Vector drawing.
                        if let Ok(how) = std::env::var("SYMPHONY_SHOT_IMPORT_ASK") {
                            self.import_options.as_vectors = true;
                            if how == "colour" {
                                self.import_options.vectorize =
                                    vector_import::Vectorize::Colour { colours: 8 };
                            }
                        }
                        self.image_import_asking = Some(paths);
                    }
                }
                1 => {
                    if self.brush_import.is_some() {
                        notes.push(
                            "Still importing the last brushes. Try these again in a moment.".into(),
                        );
                    } else {
                        self.brush_import = Some(brush_import::BrushImport::start(paths, ctx));
                    }
                }
                2 => {
                    for p in paths {
                        notes.push(match self.presets.import(&p) {
                            Ok(n) => format!("Imported {n} presets from {}.", name(&p)),
                            Err(e) => format!("{}: {e}", name(&p)),
                        });
                    }
                }
                3 | 4 => {
                    // Opening replaces the scene: never over unsaved work.
                    if let Some(p) = paths.into_iter().next() {
                        if self.s.dirty() || self.saving.is_some() {
                            notes.push(format!(
                                "Save or close this scene first, then import {} again.",
                                name(&p)
                            ));
                        } else {
                            self.open_path(p, slot == 4, ctx);
                        }
                    }
                }
                5 => {
                    if self.sound_import.is_some() {
                        notes.push(
                            "Still importing the last sound. Try this again in a moment.".into(),
                        );
                    } else {
                        self.sound_import = Some(import::SoundImport::start(paths, ctx));
                    }
                }
                6 => {
                    // Videos decode with Cisco's OpenH264, which the user
                    // turns on themselves (Symphony never ships it).
                    let Some(codec) = codec::installed() else {
                        notes.push(
                            "Video import needs Cisco's free OpenH264 codec. Download it once in Preferences > Video, then import again."
                                .into(),
                        );
                        continue;
                    };
                    if self.video_import.is_some() {
                        notes.push(
                            "Still importing the last video. Try this again in a moment.".into(),
                        );
                        continue;
                    }
                    let mut paths = paths.into_iter();
                    if let Some(p) = paths.next() {
                        let st = &self.s.doc.settings;
                        self.video_import = Some(video::VideoImport::start(
                            p,
                            codec,
                            st.fps,
                            [st.width, st.height],
                            ctx,
                        ));
                    }
                    for p in paths {
                        notes.push(format!(
                            "{}: one video at a time. Import it again after this one.",
                            name(&p)
                        ));
                    }
                }
                _ => {
                    for p in paths {
                        notes.push(format!("{} isn't something Symphony can import.", name(&p)));
                    }
                }
            }
        }
        if !notes.is_empty() {
            self.s.notice = Some(notes.join(" "));
        }
    }

    fn file_drops(&mut self, ctx: &egui::Context) {
        // A video finished decoding: its frames become a layer from the
        // current frame, its sound a clip at the same frame.
        if let Some(job) = &self.video_import {
            if let Some(done) = job.poll() {
                let shown = job.name.clone();
                self.video_import = None;
                let frames = done.frames.as_ref().map_or(0, |g| g.frames.len());
                if let Some(g) = done.frames {
                    self.s.import_images(vec![g]);
                }
                let sound = done.sound.is_some();
                self.s.import_sounds(done.sound.into_iter().collect());
                let mut text = if frames > 0 {
                    format!(
                        "Imported {shown}: {frames} frames{} at frame {}.",
                        if sound { " and its sound" } else { "" },
                        self.s.frame
                    )
                } else {
                    String::new()
                };
                if !done.problems.is_empty() {
                    text.push(' ');
                    text.push_str(&done.problems.join(". "));
                }
                if !text.is_empty() {
                    self.s.notice = Some(text.trim().to_owned());
                }
            }
        }
        // Sounds finished decoding: put them on the timeline.
        if let Some(job) = &self.sound_import {
            if let Some(done) = job.poll() {
                self.sound_import = None;
                let names: Vec<String> = done.sounds.iter().map(|s| s.name.clone()).collect();
                let placed = self.s.import_sounds(done.sounds);
                let mut text = match placed {
                    0 => String::new(),
                    1 => format!("Imported {} at frame {}.", names[0], self.s.frame),
                    n => format!("Imported {n} sounds at frame {}.", self.s.frame),
                };
                if !done.problems.is_empty() {
                    text.push(' ');
                    text.push_str(&done.problems.join(". "));
                }
                if !text.is_empty() {
                    self.s.notice = Some(text.trim().to_owned());
                }
            }
        }
        // Pictures waiting on the Import Images question.
        if let Some(paths) = &self.image_import_asking {
            match import::options_ui(ctx, paths, &mut self.import_options) {
                Some(true) => {
                    let paths = self.image_import_asking.take().unwrap_or_default();
                    let opts = import::ImportOptions {
                        fps: self.s.doc.settings.fps,
                        ..self.import_options
                    };
                    self.image_import = Some(import::ImageImport::start(paths, opts, ctx));
                }
                Some(false) => self.image_import_asking = None,
                None => {}
            }
        }
        // Images finished reading in the background: place them.
        if let Some(job) = &self.image_import {
            if let Some(done) = job.poll() {
                self.image_import = None;
                let placed =
                    self.s.import_images(done.groups) + self.s.import_vectors(done.vectors);
                let mut text = match placed {
                    0 => String::new(),
                    1 => "Imported an image.".to_owned(),
                    n => format!("Imported {n} images."),
                };
                if !done.problems.is_empty() {
                    text.push(' ');
                    text.push_str(&done.problems.join(". "));
                }
                if !text.is_empty() {
                    self.s.notice = Some(text.trim().to_owned());
                }
            }
        }
        if let Some(job) = &self.brush_import {
            if let Some(done) = job.poll() {
                self.brush_import = None;
                let n = done.presets.len();
                // Importing a brush again (same name, same app) updates it
                // in place: improved importers reach old presets without
                // leaving numbered copies.
                let mut updated = 0;
                for p in done.presets {
                    if let Some(old) =
                        self.presets.brush.iter_mut().find(|o| {
                            o.name == p.name && o.source.is_some() && o.source == p.source
                        })
                    {
                        *old = p;
                        updated += 1;
                        continue;
                    }
                    let name = self
                        .presets
                        .unique_name(presets::PresetTool::Brush, &p.name);
                    self.presets.brush.push(presets::Preset { name, ..p });
                }
                // One line: what arrived, then anything that didn't.
                let mut text = match done.messages.as_slice() {
                    [] if n == 0 => "No brushes were imported.".to_owned(),
                    [] => format!("Imported {n} brushes."),
                    [only] => format!("Imported {only}."),
                    [first, rest @ ..] => format!("Imported {first}. {}", rest.join(". ")),
                };
                if n == 0 {
                    text = text.replacen("Imported ", "", 1);
                }
                if updated > 0 {
                    text.push_str(&format!(
                        " {updated} already here {} updated.",
                        if updated == 1 { "was" } else { "were" }
                    ));
                }
                for m in &done.messages {
                    eprintln!("Brush import: {m}");
                }
                if n > 0 {
                    self.s.tool = Tool::Brush;
                }
                if self.shot.is_some() && n > 0 {
                    self.shot_strokes();
                }
                self.s.notice = Some(text);
            }
        }
        let (hovered, dropped) =
            ctx.input(|i| (i.raw.hovered_files.len(), i.raw.dropped_files.clone()));
        // While files hover: a glass panel that fades and grows in, a soft
        // blue glow around the window, and both fade out again.
        let shown = symphony_ui::motion::presence(
            ctx,
            egui::Id::unique("symphony-drop-hint-shown"),
            hovered > 0,
        );
        if shown > 0.0 {
            let screen = ctx.content_rect();
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("symphony-drop-glow"),
            ))
            .rect_stroke(
                screen.shrink(4.0),
                theme::GLASS_RADIUS,
                egui::Stroke::new(2.0, theme::ACCENT_SELECT.gamma_multiply(0.6 * shown)),
                egui::StrokeKind::Inside,
            );
            let lift = symphony_ui::motion::look(shown).drop;
            egui::Area::new(egui::Id::unique("symphony-drop-hint"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, lift))
                .interactable(false)
                .fade_in(false)
                .show(ctx, |ui| {
                    ui.multiply_opacity(shown);
                    let slot = ui.painter().add(egui::Shape::Noop);
                    let panel = egui::Frame::new()
                        .stroke(egui::Stroke::new(1.0, theme::ACCENT_SELECT.gamma_multiply(0.55)))
                        .corner_radius(theme::GLASS_RADIUS)
                        .shadow(ui.visuals().popup_shadow)
                        .inner_margin(egui::Margin::same(18))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("Drop to import")
                                    .font(egui::FontId::proportional(theme::SIZE_HEADING))
                                    .color(theme::TEXT_PRIMARY),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "Images and image sequences, sound, video, brushes from other apps, Symphony presets and projects, Harmony scenes",
                                )
                                .font(theme::dense())
                                .color(theme::TEXT_SECONDARY),
                            );
                        });
                    ui.painter().set(
                        slot,
                        egui::Shape::Vec(backdrop::glass(
                            ui.ctx(),
                            panel.response.rect,
                            f32::from(theme::GLASS_RADIUS),
                        )),
                    );
                });
        }
        let paths: Vec<std::path::PathBuf> = dropped
            .into_iter()
            .map(|f| f.path().to_path_buf())
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if paths.is_empty() {
            return;
        }
        // Pictures dropped on the reference board go on the board.
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let on_board = self.hovered_view == Some(View::Reference)
            || pointer.is_some_and(|p| self.reference.contains(p));
        if on_board {
            let (pictures, rest): (Vec<_>, Vec<_>) = paths
                .into_iter()
                .partition(|p| matches!(import::classify(p), import::Kind::Image));
            if !pictures.is_empty() {
                self.reference.add_files(ctx, pictures, pointer);
            }
            if !rest.is_empty() {
                self.import_paths(ctx, rest);
            }
            return;
        }
        self.import_paths(ctx, paths);
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(choice) = self.versions.as_mut().and_then(|v| v.show(ctx)) {
            self.versions = None;
            if let versions::Choice::Open(path, v) = choice {
                self.read_project(path, false, Some(v), ctx);
            }
        }
        if let Some(o) = &self.opening {
            let name = symphony_io::project_name(&o.path);
            let elapsed = self.last_time.unwrap_or(0.0) - o.started;
            let mut cancel = widgets::dialog_cancel(ctx);
            theme::glass_modal(ctx, "symphony-opening").show(ctx, |ui| {
                ui.set_width(320.0);
                ui.horizontal(|ui| {
                    feedback::spinner(ui, 16.0);
                    ui.label(format!("Opening {name}"));
                });
                ui.add_space(8.0);
                feedback::progress_bar(ui, None, ui.available_width());
                if let Some(e) = feedback::elapsed_label(elapsed) {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(e)
                                .font(theme::dense())
                                .color(theme::TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            cancel |= ui.button("Cancel").clicked();
                        });
                    });
                }
            });
            if cancel {
                // The read finishes in the background and is ignored.
                self.opening = None;
            }
        }

        if let Some(p) = self.pending {
            let name = self.s.name();
            let mut choice = None;
            theme::glass_modal(ctx, "symphony-unsaved").show(ctx, |ui| {
                ui.set_width(400.);
                ui.heading(format!("Save changes to “{name}”?"));
                ui.label("If you don’t save, you’ll lose changes since the last save.");
                ui.add_space(12.);
                let cancel = widgets::dialog_cancel(ctx);
                widgets::dialog_row(ui, |ui| {
                    if widgets::primary_button(ui, "Save", true).clicked()
                        || (!cancel && widgets::dialog_return(ctx))
                    {
                        choice = Some(0);
                    }
                    if ui.button("Cancel").clicked() || cancel {
                        choice = Some(2);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if ui
                            .button(widgets::destructive_label("Don’t Save"))
                            .clicked()
                        {
                            choice = Some(1);
                        }
                    });
                });
            });
            match choice {
                Some(0) => {
                    self.pending = None;
                    if let Some(path) = self.s.path.clone() {
                        self.save_to(ctx, path, false, Some(p));
                    } else {
                        self.show_save_dialog(Some(p));
                    }
                }
                Some(1) => {
                    self.pending = None;
                    // Scene setup can be cancelled. Keep the previous scene
                    // dirty and recoverable until the replacement succeeds.
                    if p == Pending::Quit {
                        if let Some(r) = &self.recovery {
                            r.clear(&self.s.key);
                        }
                        self.s.saved_version = self.s.doc.version;
                    }
                    self.proceed(ctx, p);
                }
                Some(_) => self.pending = None,
                None => {}
            }
        }

        if let Some((dialog, next)) = self.save_dialog.as_mut() {
            let action = dialog.show(ctx, self.s.path.as_deref());
            let next = *next;
            match action {
                Some(save_dialog::Action::Save { path, create }) => {
                    self.save_dialog = None;
                    self.save_to(ctx, path, create, next);
                }
                Some(save_dialog::Action::Cancel) => self.save_dialog = None,
                None => {}
            }
        }

        if !self.recovered.is_empty() {
            let mut choice = None;
            theme::glass_modal(ctx, "symphony-recover").show(ctx, |ui| {
                ui.set_width(440.0);
                ui.heading("Recover unsaved work?");
                if self.recovered.len() > 1 {
                    ui.label("Open one autosave now. The others will be available next launch.");
                }
                let id = egui::Id::unique("symphony-recovery-selection");
                let mut selected = ctx
                    .data(|data| data.get_temp::<usize>(id))
                    .unwrap_or(0)
                    .min(self.recovered.len() - 1);
                ui.add_space(8.);
                let name = |origin: &Option<PathBuf>| {
                    origin
                        .as_deref()
                        .map(symphony_io::project_name)
                        .unwrap_or_else(|| "Untitled scene".into())
                };
                if self.recovered.len() > 1 {
                    egui::ScrollArea::vertical()
                        .max_height(184.)
                        .show(ui, |ui| {
                            for (index, (key, origin, _, stamp)) in
                                self.recovered.iter().enumerate()
                            {
                                ui.push_id(key, |ui| {
                                    let text =
                                        format!("{} · {}", name(origin), recovery_age(*stamp));
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), theme::ROW],
                                            egui::Button::selectable(index == selected, text)
                                                .truncate(),
                                        )
                                        .clicked()
                                    {
                                        selected = index;
                                    }
                                });
                            }
                        });
                    ctx.data_mut(|data| data.insert_temp(id, selected));
                    ui.add_space(8.);
                }
                let (key, origin, doc, stamp) = &self.recovered[selected];
                let label = name(origin);
                if self.recovered.len() == 1 {
                    ui.strong(format!("{label} · {}", recovery_age(*stamp)));
                }
                if let Some(path) = origin {
                    ui.label(path.display().to_string());
                }
                let count =
                    |n: usize, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
                ui.label(format!(
                    "{} · {} · {}",
                    count(doc.settings.length as usize, "frame"),
                    count(doc.layers.len(), "layer"),
                    count(doc.drawings.len(), "drawing")
                ));
                ui.add_space(16.);
                let mut defer = widgets::dialog_cancel(ctx);
                widgets::dialog_row(ui, |ui| {
                    if widgets::primary_button(ui, "Recover", true).clicked()
                        || (!defer && widgets::dialog_return(ctx))
                    {
                        choice = Some((selected, true));
                    }
                    defer |= ui.button("Decide next launch").clicked();
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.push_id(key, |ui| {
                            ui.menu_button("Discard…", |ui| {
                                ui.label(format!("Permanently delete the autosave for “{label}”?"));
                                if ui
                                    .button(widgets::destructive_label("Delete autosave"))
                                    .clicked()
                                {
                                    choice = Some((selected, false));
                                    ui.close();
                                }
                                if ui.button("Cancel").clicked() {
                                    ui.close();
                                }
                            });
                        });
                    });
                });
                if defer && choice.is_none() {
                    self.recovered.clear();
                }
            });
            if let Some((index, recover)) = choice {
                let (key, origin, doc, _) = self.recovered.remove(index);
                if recover {
                    // Drop the other in-memory copies only. Their files stay on disk.
                    self.recovered.clear();
                    let mut next = Session::from_doc(doc, origin);
                    next.key = key;
                    // Recovered work isn't saved yet, so it shows as edited.
                    next.saved_version = next.doc.version.wrapping_sub(1);
                    self.welcome = None;
                    self.s = next;
                    if let Some(art) = self.workspace.preferred_art() {
                        self.s.set_art(art);
                    }
                    self.autosaved_version = self.s.doc.version;
                } else if let Some(r) = &self.recovery {
                    r.clear(&key);
                }
            }
        }

        if let Some(e) = self.error.clone() {
            theme::glass_modal(ctx, "symphony-error").show(ctx, |ui| {
                ui.set_max_width(400.0);
                ui.heading("Symphony couldn’t complete this action");
                ui.add_space(6.0);
                ui.label(e);
                ui.add_space(12.0);
                widgets::dialog_row(ui, |ui| {
                    if widgets::primary_button(ui, "OK", true).clicked()
                        || widgets::dialog_cancel(ctx)
                        || widgets::dialog_return(ctx)
                    {
                        self.error = None;
                    }
                });
            });
        }
    }
}

fn add_tab_menu(
    ui: &mut egui::Ui,
    workspace: Workspace,
    section: egui_dock::NodePath,
    locations: &[(egui_dock::NodePath, View)],
) -> Option<View> {
    let mut chosen = None;
    ui.menu_button("Add Tab", |ui| {
        for view in View::ALL
            .into_iter()
            .filter(|view| workspace.allows_view(*view))
        {
            let here = locations.contains(&(section, view));
            let elsewhere = locations.iter().any(|(_, existing)| *existing == view);
            let option = ui.add_enabled(!here, egui::Button::new(view.title()));
            if elsewhere && !here {
                option
                    .clone()
                    .on_hover_text("Move this tab here from its current section");
            }
            if option.clicked() {
                chosen = Some(view);
                ui.close();
            }
        }
    });
    if chosen.is_some() {
        ui.close();
    }
    chosen
}

fn add_tab_to(layout: &mut DockState<View>, section: egui_dock::NodePath, tab: View) {
    if let Ok(leaf) = layout.leaf(section) {
        if leaf.tabs.contains(&tab) {
            return;
        }
        let end = egui_dock::TabIndex(leaf.tabs.len());
        if let Some(from) = layout.find_tab(&tab) {
            layout.move_tab(from, (section, egui_dock::TabInsert::Insert(end)));
        } else if let Ok(leaf) = layout.leaf_mut(section) {
            leaf.append_tab(tab);
            layout.set_focused_node_and_surface(section);
        }
    }
}

fn tab_strip_menu(
    ui: &mut egui::Ui,
    layout: &DockState<View>,
    workspace: Workspace,
    locations: &[(egui_dock::NodePath, View)],
) -> Option<(egui_dock::NodePath, View)> {
    let ctx = ui.ctx();
    let popup = egui::Id::unique(("add-tab-at-strip", workspace));
    if !egui::Popup::is_any_open(ctx) && ctx.input(|i| i.pointer.secondary_clicked()) {
        if let Some(pos) = ctx.pointer_interact_pos() {
            let section = layout.iter_leaves().find_map(|(section, leaf)| {
                let rect = leaf.rect();
                let bottom = if leaf.viewport.is_positive() {
                    leaf.viewport.top().min(rect.top() + theme::TAB_ROW)
                } else {
                    (rect.top() + theme::TAB_ROW).min(rect.bottom())
                };
                let strip = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), bottom));
                (!leaf.tab_bar_hidden && strip.contains(pos)).then_some(section)
            });
            if let Some(section) = section {
                ctx.data_mut(|data| data.insert_temp(popup, (section, pos)));
                egui::Popup::open_id(ctx, popup);
            }
        }
    }
    let (section, pos) =
        ctx.data(|data| data.get_temp::<(egui_dock::NodePath, egui::Pos2)>(popup))?;
    egui::Popup::new(popup, ctx.clone(), pos, ui.layer_id())
        .kind(egui::PopupKind::Menu)
        .open_memory(None)
        .show(|ui| add_tab_menu(ui, workspace, section, locations))
        .and_then(|response| response.inner.map(|view| (section, view)))
}

struct Viewer<'a> {
    workspace: Workspace,
    s: &'a mut Session,
    camera: &'a mut camera::CanvasState,
    drawing: &'a mut camera::CanvasState,
    node_view: &'a mut node::NodeViewState,
    manual: &'a mut views::manual::ManualState,
    colour_lab: &'a mut views::colour_lab::LabState,
    reference: &'a mut views::reference::BoardState,
    function: &'a mut function::FunctionState,
    timing: &'a mut timing::TimingState,
    samples: &'a [PenSample],
    device: Option<&'a DeviceInfo>,
    profile: Profile,
    presets: &'a mut presets::Presets,
    hovered: &'a mut Option<View>,
    /// For tab animations: the context, and each leaf's open tab.
    ctx: egui::Context,
    active: Vec<View>,
    compact_properties: bool,
    tab_locations: Vec<(egui_dock::NodePath, View)>,
    tab_request: Option<(egui_dock::NodePath, View)>,
}

impl Viewer<'_> {
    fn view(&mut self, ui: &mut egui::Ui, v: View) {
        if ui.ui_contains_pointer() {
            *self.hovered = Some(v);
        }
        // A view coming into sight (tab switch, workspace change) appears with
        // the shared Appear motion, fading in place: pen coordinates and hit
        // targets never move.
        if !matches!(v, View::Camera | View::Drawing) {
            let key = egui::Id::unique(("view-appearance", self.workspace, v));
            let frame = ui.ctx().cumulative_frame_nr();
            // Not drawn last frame: it's just appearing.
            let last = ui.data(|d| d.get_temp::<u64>(key));
            if last.is_none_or(|l| frame > l.saturating_add(1)) {
                symphony_ui::motion::start(ui.ctx(), key.with("p"), 0.5);
            }
            ui.data_mut(|d| d.insert_temp(key, frame));
            let p = symphony_ui::motion::value(
                ui.ctx(),
                key.with("p"),
                1.0,
                symphony_ui::motion::Motion::Appear,
            );
            if p < 1.0 {
                ui.multiply_opacity(p);
            }
        }
        let started = std::time::Instant::now();
        self.view_body(ui, v);
        perf_span(v.title(), started);
    }

    fn view_body(&mut self, ui: &mut egui::Ui, v: View) {
        match v {
            View::Camera | View::Drawing => {
                let drawing = v == View::Drawing;
                let state = if drawing {
                    &mut *self.drawing
                } else {
                    &mut *self.camera
                };
                state.still_workspace = self.workspace == Workspace::Drawing;
                camera::ui(ui, self.s, state, self.samples, drawing, self.profile);
            }
            View::Timeline => timing::timeline(ui, self.s, self.timing, self.profile),
            View::Xsheet => timing::xsheet(ui, self.s, self.timing, self.profile),
            View::Node => node::ui(ui, self.s, self.node_view),
            View::Multiplane => views::multiplane::ui(ui, self.s, self.node_view),
            View::ToolProperties => panels::tool_properties(ui, self.s, self.presets, self.device),
            View::Colour => panels::colour(ui, self.s),
            View::LayerProperties => node::inspector(ui, self.s, self.node_view),
            View::Function => function::ui(ui, self.s, self.function),
            View::NodeLibrary => node::library(ui, self.s, self.node_view),
            View::UndoHistory => panels::undo_history(ui, self.s),
            View::Library => panels::planned(ui, "Library (templates and symbols)", "M6"),
            View::Manual => views::manual::ui(ui, self.manual),
            View::ColourLab => views::colour_lab::ui(ui, self.s, self.colour_lab),
            View::Reference => views::reference::ui(ui, self.s, self.reference),
        }
    }
}

impl egui_dock::TabViewer for Viewer<'_> {
    type Tab = View;

    fn id(&mut self, tab: &mut View) -> egui::Id {
        egui::Id::unique(("symphony-view", *tab))
    }

    fn title(&mut self, tab: &mut View) -> egui::WidgetText {
        match (*tab, self.compact_properties) {
            (View::ToolProperties, true) => "Tool".into(),
            (View::LayerProperties, true) => "Node".into(),
            _ => tab.title().into(),
        }
    }

    fn on_tab_move(&mut self, ctx: &egui::Context, tab: &View, from: egui::Rect) {
        dock_motion::start(ctx, self.workspace, *tab, from);
    }

    fn on_tab_button(&mut self, tab: &mut View, response: &egui::Response) {
        if self.compact_properties && matches!(tab, View::ToolProperties | View::LayerProperties) {
            response.clone().on_hover_text(tab.title());
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut View) {
        // Switching tabs fades the new view in (Appear), rather than it
        // popping in: a view that wasn't drawn last frame starts from clear.
        let ctx = ui.ctx().clone();
        let pass = ctx.cumulative_pass_nr();
        let seen_id = egui::Id::unique(("tab-last-drawn", *tab));
        let fade_id = egui::Id::unique(("tab-fade", *tab));
        let last: Option<u64> = ctx.data(|d| d.get_temp(seen_id));
        ctx.data_mut(|d| d.insert_temp(seen_id, pass));
        if last.is_some_and(|l| l + 1 < pass) {
            symphony_ui::motion::start(&ctx, fade_id, 0.0);
        }
        let opacity =
            symphony_ui::motion::value(&ctx, fade_id, 1.0, symphony_ui::motion::Motion::Appear);
        if opacity < 1.0 {
            ui.multiply_opacity(opacity);
        }
        // One adaptive scope per view: its layout holds steady near a
        // breakpoint and reflows smoothly across it.
        let scope = egui::Id::unique(("adaptive-view", *tab));
        symphony_ui::adaptive::scope(ui, scope, |ui| {
            dock_motion::body(ui, self.workspace, *tab, |ui| self.view(ui, *tab))
        });
    }

    /// Only views in a floating window get a ×: a window has no title bar
    /// of its own, so its tab is the only way to close it. Docked views
    /// stay without one (they close from the right-click menu).
    fn is_closeable(&self, tab: &View) -> bool {
        self.tab_locations
            .iter()
            .any(|(path, v)| v == tab && !path.surface.is_main())
    }

    fn context_menu(&mut self, ui: &mut egui::Ui, _tab: &mut View, path: egui_dock::NodePath) {
        if let Some(view) = add_tab_menu(ui, self.workspace, path, &self.tab_locations) {
            self.tab_request = Some((path, view));
        }
    }

    /// Tabs ease between their open and closed look instead of switching at
    /// once, and have no keyboard-focus outline (the open tab's own fill
    /// already marks it).
    fn tab_style_override(
        &self,
        tab: &View,
        global: &egui_dock::TabStyle,
    ) -> Option<egui_dock::TabStyle> {
        let open = self.active.contains(tab);
        let t = symphony_ui::motion::value(
            &self.ctx,
            egui::Id::unique(("symphony-tab-open", *tab)),
            if open { 1.0 } else { 0.0 },
            symphony_ui::motion::Motion::Select,
        );
        let mix = |a: egui::Color32, b: egui::Color32| symphony_ui::motion::mix(a, b, t);
        let bg = mix(global.inactive.bg_fill, global.active.bg_fill);
        let text = mix(global.inactive.text_color, global.active.text_color);
        let mut s = global.clone();
        for st in [
            &mut s.active,
            &mut s.inactive,
            &mut s.focused,
            &mut s.active_with_kb_focus,
            &mut s.inactive_with_kb_focus,
            &mut s.focused_with_kb_focus,
        ] {
            st.bg_fill = bg;
            st.text_color = text;
            st.outline_color = egui::Color32::TRANSPARENT;
        }
        Some(s)
    }

    fn scroll_bars(&self, tab: &View) -> [bool; 2] {
        // Canvas-like views manage their own space.
        match tab {
            View::Camera
            | View::Drawing
            | View::Node
            | View::Timeline
            | View::Xsheet
            | View::Multiplane => [false, false],
            _ => [false, true],
        }
    }
}

/// The frame after `frame` during playback: inside the playback range
/// (or the whole scene), back to its start at the end when looping, or
/// None to stop there.
fn next_play_frame(frame: u32, range: Option<(u32, u32)>, len: u32, looping: bool) -> Option<u32> {
    let len = len.max(1);
    let (a, b) = range.map_or((1, len), |(a, b)| (a.clamp(1, len), b.clamp(1, len)));
    let (first, last) = (a.min(b), a.max(b));
    if frame < first || frame > last {
        Some(first)
    } else if frame == last {
        looping.then_some(first)
    } else {
        Some(frame + 1)
    }
}

#[cfg(test)]
#[test]
fn playback_stays_in_its_range() {
    // Whole scene, looping.
    assert_eq!(next_play_frame(47, None, 48, true), Some(48));
    assert_eq!(next_play_frame(48, None, 48, true), Some(1));
    // A range: loops inside it, and jumps into it from outside.
    assert_eq!(next_play_frame(20, Some((10, 20)), 48, true), Some(10));
    assert_eq!(next_play_frame(3, Some((10, 20)), 48, true), Some(10));
    // Loop off: stops at the end.
    assert_eq!(next_play_frame(20, Some((10, 20)), 48, false), None);
    // A range past the end is held to the scene.
    assert_eq!(next_play_frame(48, Some((40, 90)), 48, true), Some(40));
}

/// SYMPHONY_PERF=1: time between painting a frame and starting the next.
fn perf_gap(gap: std::time::Duration) {
    use std::sync::Mutex;
    /// Since, frames, total ms, worst ms, frames over 10 ms.
    type Gaps = (std::time::Instant, u32, f32, f32, u32);
    static ACC: Mutex<Option<Gaps>> = Mutex::new(None);
    let mut g = ACC.lock().unwrap();
    let a = g.get_or_insert((std::time::Instant::now(), 0, 0.0, 0.0, 0));
    let ms = gap.as_secs_f32() * 1000.0;
    a.1 += 1;
    a.2 += ms;
    a.3 = a.3.max(ms);
    if ms > 10.0 {
        a.4 += 1;
    }
    if a.0.elapsed().as_secs_f32() >= 1.0 {
        eprintln!(
            "after paint, before next frame: avg {:.2} ms, worst {:.2} ms, {} over 10 ms",
            a.2 / a.1.max(1) as f32,
            a.3,
            a.4
        );
        *g = None;
    }
}

/// SYMPHONY_PERF=1: add time spent in a named part of the frame.
fn perf_span(name: &'static str, start: std::time::Instant) {
    if std::env::var_os("SYMPHONY_PERF").is_none() {
        return;
    }
    let spent = start.elapsed();
    let mut g = PERF_SPANS.lock().unwrap();
    match g.iter_mut().find(|(n, _)| *n == name) {
        Some((_, t)) => *t += spent,
        None => g.push((name, spent)),
    }
}

static PERF_SPANS: std::sync::Mutex<Vec<(&'static str, std::time::Duration)>> =
    std::sync::Mutex::new(Vec::new());

/// SYMPHONY_PERF=1: once a second, print how many frames ran and the
/// slowest one's time, to find work that runs when nothing changes.
fn perf_log(spent: std::time::Duration) {
    use std::sync::Mutex;
    static STATE: Mutex<
        Option<(
            std::time::Instant,
            u32,
            std::time::Duration,
            std::time::Duration,
        )>,
    > = Mutex::new(None);
    if std::env::var_os("SYMPHONY_PERF").is_none() {
        return;
    }
    let mut g = STATE.lock().unwrap();
    let now = std::time::Instant::now();
    let (start, frames, total, worst) =
        g.get_or_insert((now, 0, Default::default(), Default::default()));
    *frames += 1;
    *total += spent;
    *worst = (*worst).max(spent);
    if now.duration_since(*start).as_secs_f32() >= 1.0 {
        let mut spans = PERF_SPANS.lock().unwrap();
        spans.sort_by_key(|s| std::cmp::Reverse(s.1));
        let parts: Vec<String> = spans
            .iter()
            .map(|(n, t)| format!("{n} {:?}", *t / *frames))
            .collect();
        spans.clear();
        eprintln!(
            "perf: {frames} frames/s, avg {:?}, worst {:?} | {}",
            *total / *frames,
            *worst,
            parts.join(", ")
        );
        *g = None;
    }
}

impl eframe::App for SymphonyApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Poll only on existing UI frames. Never wake an idle editor.
        let now = std::time::Instant::now();
        if self.follow_display && now >= self.next_display_check {
            self.next_display_check = now + std::time::Duration::from_secs(1);
            let current = display_preferences::Display::system(true);
            if current != self.display {
                self.display = current;
                current.apply(ui.ctx(), self.interface_effects, self.interface_animations);
            }
        }
        if std::env::var_os("SYMPHONY_PERF").is_some() {
            if let Some(gap) = eframe::egui_wgpu::perf_since_paint_end() {
                perf_gap(gap);
            }
        }
        let start = std::time::Instant::now();
        #[cfg(target_os = "macos")]
        if let Some(rgb) = screen_colour::take(ui.ctx(), &self.s.key) {
            self.s.use_screen_colour(rgb);
        }
        self.assisted_tools(ui.ctx());
        // A panel's "?" asked for its manual section (DESIGN D3.25).
        if let Some((page, anchor)) = self.s.manual_request.take() {
            self.manual.open(page, anchor);
            self.show_manual(ui.ctx());
        }
        // Devices' messages wake the app (a repaint) when they arrive.
        for request in self.remote.poll(&mut self.s, &self.presets) {
            self.remote_request(ui.ctx(), request);
        }
        self.frame_ui(ui, frame);
        if self.checking_preferences() {
            self.check_preferences_window(ui.ctx());
        }
        if self.show_preferences && !self.embedded_preferences(ui.ctx()) {
            self.desktop_preferences(ui.ctx());
        }
        #[cfg(target_os = "macos")]
        mac_menu::sync(self, ui.ctx());
        self.remote.publish(remote::Ctx {
            s: &self.s,
            presets: &self.presets,
        });
        perf_log(start.elapsed());
        eframe::egui_wgpu::perf_ui_end();
        if let Some(run) = self.perf_run.as_mut() {
            run.frame(start.elapsed());
        }
        // SYMPHONY_PERF_SPIN: repaint every frame, for profiling.
        if std::env::var_os("SYMPHONY_PERF_SPIN").is_some() {
            ui.ctx().request_repaint();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // Screenshot runs use fresh layouts and test data; they must never
        // overwrite the person's real preferences.
        if self.shot.is_some() {
            return;
        }
        let saved = Saved {
            remaps: keymap::remaps(),
            tool_dock: self.tool_dock,
            tool_order: if self.tool_order == DEFAULT_TOOLS {
                Vec::new()
            } else {
                self.tool_order
                    .iter()
                    .map(|&t| tool_action(t).id().to_owned())
                    .collect()
            },
            recent_projects: self.recent_projects.clone(),
            wallpaper: self.wallpaper.choice.clone(),
            wallpaper_blur: self.wallpaper.blur,
            interface_animations: self.interface_animations,
            interface_effects: self.interface_effects,
            follow_display: self.follow_display,
            window_menus: self.window_menus,
            workspace: self.workspace,
            layers_view: self.node_view.layers_view,
            layouts: self.layouts.clone(),
            profile: self.profile,
            use_no_ai: self.use_no_ai,
            depth_model: Some(symphony_assist::depth_model().file.to_owned()),
            devices: self.remote.devices.clone(),
            devices_stopped: self.devices_stopped,
            pressure_gamma: Some(self.s.pressure_gamma),
            brush_size_cursor: self.s.brush_size_cursor,
            apply_mode: self.s.apply_mode,
            overlay_underlay: self.s.overlay_underlay,
            size_follows_zoom: self.s.size_follows_zoom,
            stroke_detail: Some(self.s.stroke_detail),
            colours: Some(self.s.colours),
            use_openh264: self.use_openh264,
            record_timelapse: self.recorder.on,
            presets: Some(self.presets.clone()),
            search_uses: self.search_uses.clone(),
            import_options: Some(self.import_options),
        };
        eframe::set_value(storage, eframe::APP_KEY, &saved);
    }

    /// Where the toolkit doesn't see the pen (Wayland), pass pen samples on
    /// to egui as pointer events, so the pen hovers, clicks and drags in the
    /// UI like a mouse. The samples themselves still go to the canvas.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.checking_preferences() {
            shot::preferences_pointer(ctx, raw);
            return;
        }
        let Some(pen) = &self.pen else {
            return;
        };
        if self.show_preferences && !raw.focused {
            self.pen_backlog.clear();
            drop(pen.drain());
            return;
        }
        // X11 reports the pen in pixels; the backend turns them into points.
        if let Some(ppp) = raw
            .viewports
            .get(&raw.viewport_id)
            .and_then(|v| v.native_pixels_per_point)
        {
            pen.set_scale_factor(f64::from(ppp));
        }
        if pen.toolkit_sees_pen() {
            return;
        }
        let samples = pen.drain();
        let zoom = ctx.zoom_factor();
        // The keys held last frame; RawInput doesn't carry them itself.
        let modifiers = ctx.input(|i| i.modifiers);
        for s in &samples {
            // The mouse reaches egui through the toolkit already.
            if s.tool == symphony_pen::Tool::Mouse {
                continue;
            }
            let pos = egui::pos2(s.x as f32 / zoom, s.y as f32 / zoom);
            raw.events.push(egui::Event::PointerMoved(pos));
            let pressed = match s.phase {
                symphony_pen::Phase::Down => true,
                symphony_pen::Phase::Up => false,
                _ => continue,
            };
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            });
        }
        self.pen_backlog.extend(samples);
    }

    fn on_exit(&mut self) {
        // Stop pen input while the window's display connection is still
        // open; the Wayland backend reads it from its own thread.
        self.pen = None;
        // A clean exit with nothing unsaved needs no recovery file (E7.5).
        if !self.s.dirty() {
            if let Some(r) = &self.recovery {
                r.clear(&self.s.key);
            }
        }
    }
}

impl SymphonyApp {
    fn open_preferences(&mut self) {
        self.show_preferences = true;
        self.focus_preferences = true;
    }

    fn embedded_preferences(&self, ctx: &egui::Context) -> bool {
        ctx.embed_viewports()
            || (self.shot.is_some() && std::env::var_os("SYMPHONY_SHOT_DETACHED").is_none())
    }

    fn preferences_owns_input(&self, ctx: &egui::Context) -> bool {
        self.show_preferences && (self.embedded_preferences(ctx) || !ctx.input(|i| i.focused))
    }

    fn desktop_preferences(&mut self, ctx: &egui::Context) {
        let id = preferences_viewport();
        let builder = egui::ViewportBuilder::default()
            .with_title("Preferences")
            .with_inner_size([690., 490.])
            .with_min_inner_size([670., 330.]);
        let raise = std::mem::take(&mut self.focus_preferences);
        ctx.show_viewport_immediate(id, builder, |ui, class| {
            if class == egui::ViewportClass::EmbeddedWindow {
                self.embedded_preferences_ui(ui.ctx());
                return;
            }
            let child = ui.ctx().clone();
            if raise {
                child.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                child.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if preferences_close_requested(&child) {
                self.show_preferences = false;
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                return;
            }
            self.preferences_panel(ui);
        });
    }

    fn preferences_panel(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::BG_INPUT).inner_margin(16))
            .show(ui, |ui| {
                self.preferences_contents(ui, ui.available_height(), true)
            });
    }

    fn embedded_preferences_ui(&mut self, ctx: &egui::Context) {
        let mut open = self.show_preferences;
        let prefs_id = egui::Id::unique("symphony-preferences");
        // While Preferences is open, the app behind softly dims, so the
        // window reads as a focused sheet (fades with Appear/Dismiss).
        let dim = symphony_ui::motion::presence(ctx, prefs_id.with("dim"), open);
        dim_behind(ctx, prefs_id, dim);
        // Keep the window above its scrim and every other window, from the
        // first frame it opens. egui only paints the grey title bar on the
        // top window, so it went missing when Preferences first opened
        // under another window.
        if open || dim > 0.0 {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, prefs_id));
        }
        let glass = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, prefs_id));
        let background = glass.add(egui::Shape::Noop);
        let preferences = preferences_window(ctx, prefs_id)
            .open(&mut open)
            .show(ctx, |ui| {
                self.preferences_contents(
                    ui,
                    (floating_window_bounds(ctx).height() - 88.).clamp(120., 560.),
                    false,
                );
            });
        if let Some(window) = preferences {
            let rect = window.response.rect;
            glass.set(background, {
                let mut surface = backdrop::glass(ctx, rect, f32::from(theme::WINDOW_RADIUS));
                surface.push(egui::Shape::rect_filled(
                    rect,
                    theme::WINDOW_RADIUS,
                    theme::BG_INPUT.gamma_multiply(0.60),
                ));
                egui::Shape::Vec(surface)
            });
            theme::glass_rim_rounded(&glass, rect, theme::WINDOW_RADIUS);
        }
        self.show_preferences = open;
    }

    fn preferences_contents(&mut self, ui: &mut egui::Ui, height: f32, expand: bool) {
        let ctx = ui.ctx().clone();
        ui.horizontal_top(|ui| {
            // Pages, like Harmony's Preferences tabs.
            ui.vertical(|ui| {
                ui.set_width(184.0);
                ui.spacing_mut().item_spacing.y = 2.;
                for page in PrefsPage::ALL {
                    if ui
                        .add(egui::Button::selectable(self.prefs_page == page, page.title()).min_size(egui::vec2(184., theme::ROW)))
                        .clicked()
                    {
                        self.prefs_page = page;
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt(("prefs", self.prefs_page.title()))
                .max_height(height)
                .min_scrolled_width(420.0)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(if expand {ui.available_width().max(420.0)} else {420.0});
                        // Every page starts with its name and a "?"
                        // to the manual (D3.25).
                        if symphony_ui::form::header(ui, self.prefs_page.title(), true) {
                            let section = if self.prefs_page == PrefsPage::Ai {
                                "Extra tools"
                            } else {
                                "Preferences"
                            };
                            self.s.manual_request = Some((
                                "workspace",
                                Some(symphony_manual::anchor(section)),
                            ));
                        }
                        match self.prefs_page {
                            PrefsPage::Interface => {
                                symphony_ui::form::heading(ui, "Look");
                                self.wallpaper.preferences(ui);
                                let mut changed = symphony_ui::form::toggle(ui, &mut self.interface_effects,
                                    "Interface effects", Some("Blur, glass, shadows and animations.")).changed();
                                ui.add_enabled_ui(self.interface_effects, |ui| {
                                    changed |= symphony_ui::form::toggle(ui,&mut self.interface_animations,
                                        "Animate interface transitions",None).changed();
                                });
                                #[cfg(target_os="macos")]
                                {
                                    changed |= symphony_ui::form::toggle(ui,&mut self.follow_display,
                                        "Follow Mac display settings",Some("Respect Reduce Motion, Reduce Transparency and Increase Contrast without changing your choices above.")).changed();
                                    symphony_ui::form::toggle(ui, &mut self.window_menus,
                                        "Menus in the window too", Some("The Mac menu bar at the top of the screen has every menu. On, they also show in Symphony's window."));
                                }
                                if changed {
                                    self.display = display_preferences::Display::system(self.follow_display);
                                    self.display.apply(&ctx,self.interface_effects,self.interface_animations);
                                }
                                symphony_ui::form::heading(ui, "Search");
                                symphony_ui::form::actions(ui, |ui| {
                                    if ui
                                        .add_enabled(
                                            !self.search_uses.is_empty(),
                                            egui::Button::new("Forget search history"),
                                        )
                                        .on_hover_text(
                                            "Search (Tab) ranks what you choose often first.",
                                        )
                                        .clicked()
                                    {
                                        self.search_uses.clear();
                                    }
                                });
                            }
                            PrefsPage::Drawing => {
                                panels::prefs_drawing(ui, &mut self.s);
                                // The one switch for every AI part
                                // (P7, AI-POLICY.md).
                                symphony_ui::form::heading(ui, "Assisted tools");
                                symphony_ui::form::toggle(
                                    ui,
                                    &mut self.use_no_ai,
                                    "Use no AI",
                                    Some("Symphony has no generative AI: it never makes art, colours or poses for you. With this on, every tool or extra that uses AI does nothing."),
                                );
                            }
                            PrefsPage::Canvas => panels::prefs_canvas(ui, &mut self.s),
                            PrefsPage::Workflow => {
                                panels::prefs_workflow(ui, &mut self.profile);
                                symphony_ui::form::heading(ui, "Node Properties");
                                let mut mode = self.s.apply_mode;
                                symphony_ui::form::choice(
                                    ui,
                                    "Changes apply",
                                    Some("Live: the scene follows as you drag. On release: when you let go or finish typing. On Apply: only when you press Apply, with Revert to undo what you haven't applied."),
                                    &mut mode,
                                    &session::ApplyMode::ALL.map(|m| (m, m.title())),
                                );
                                self.s.apply_mode = mode;
                            }
                            PrefsPage::Video => self.video_preferences(ui),
                            PrefsPage::Devices => self.prefs_devices(ui),
                            PrefsPage::Ai => panels::prefs_extras(
                                ui,
                                self.use_no_ai,
                                &mut self.models,
                                &mut self.extras_browser,
                                &mut self.extras,
                            ),
                        }
                    })
                });
        });
    }

    fn frame_ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Performance runs: open a project, and keep navigating.
        if let Some(path) = self.perf_open.take() {
            let ctx = ui.ctx().clone();
            self.open_path(path, false, &ctx);
        }
        if let Ok(how) = std::env::var("SYMPHONY_PERF_NAV") {
            let t = ui.input(|i| i.time) as f32;
            self.camera.perf_navigate(t, &how);
        }
        let ctx = ui.ctx().clone();
        if let Some(s) = self.shot.as_mut() {
            s.tick(&ctx);
            // The desktop renderer captures the root viewport only.
            if std::env::var_os("SYMPHONY_SHOT_PREFS_BODY").is_some() {
                self.preferences_panel(ui);
                return;
            }
        }
        // Design review only: show the shared loading screen (DESIGN D17.7).
        // Screenshot mode can import brushes as if dropped (SYMPHONY_SHOT_DROP).
        // SYMPHONY_SHOT_GRID: show presets as a grid in screenshot runs.
        if self.shot.is_some() && std::env::var_os("SYMPHONY_SHOT_GRID").is_some() {
            self.presets.grid = true;
        }
        // SYMPHONY_SHOT_SKELETON: a three-bone rig carrying the selected
        // layer's drawing, open in the Skeleton setup view.
        if self.shot.is_some()
            && std::env::var_os("SYMPHONY_SHOT_SKELETON").is_some()
            && self.node_view.setup.open.is_none()
        {
            use symphony_core::graph::{NodeKind, PegParams};
            use symphony_core::rig::Bone;
            let g = &mut self.s.doc.graph;
            let skeleton = g.add("Arm rig", NodeKind::Skeleton(PegParams::default()));
            let mut up = skeleton;
            for (name, length, angle) in [
                ("Shoulder", 180.0, 20.0),
                ("Elbow", 150.0, -35.0),
                ("Hand", 70.0, 10.0),
            ] {
                let b = g.add(
                    name,
                    NodeKind::Bone(Bone {
                        length,
                        rest_angle: angle,
                        origin: [-200.0, -60.0],
                        ..Bone::default()
                    }),
                );
                g.connect(up, b, 0);
                up = b;
            }
            if let Some(layer) = self.s.doc.layers.get(self.s.selected).map(|l| l.node) {
                if let Some(elbow) = self.s.doc.graph.input(up, 0) {
                    self.s.doc.graph.connect(elbow, layer, 0);
                }
            }
            self.node_view.setup.open = Some(skeleton);
        }
        // SYMPHONY_SHOT_FILTER=<name>: that filter under the selected
        // layer, with its properties open.
        // SYMPHONY_SHOT_PREFS=Devices: show a pairing code (a server on
        // this computer's address, for the screenshot run only).
        if self.shot.is_some()
            && self.prefs_page == PrefsPage::Devices
            && self.pairing.is_none()
            && self.remote.notice.is_none()
        {
            self.start_pairing(&ctx);
        }
        if let (Some(_), Ok(name)) = (&self.shot, std::env::var("SYMPHONY_SHOT_FILTER")) {
            use symphony_core::graph::{Effect, NodeKind};
            let placed = self
                .s
                .doc
                .graph
                .nodes()
                .any(|(_, n)| matches!(n.kind, NodeKind::Effect(Effect::Filter { .. })));
            let filter = symphony_core::filter::Filter::ALL
                .into_iter()
                .find(|f| f.title() == name);
            let layer = self.s.doc.layers.get(self.s.selected).map(|l| l.node);
            if let (false, Some(filter), Some(layer)) = (placed, filter, layer) {
                views::node::insert_near(&mut self.s, layer, views::node::filter_node(filter));
                views::node::show_selected_properties(&self.s, &mut self.node_view);
            }
        }
        // SYMPHONY_SHOT_CAMERA=focus|<preset title>|<kit lens name>: the
        // back layer pushed far behind and focus on the front one, a look
        // preset, or a lens from the kit, with the Camera's properties open.
        if let (Some(_), Ok(how)) = (&self.shot, std::env::var("SYMPHONY_SHOT_CAMERA")) {
            if self.s.doc.camera.is_default() {
                use symphony_core::camera::{FocusOn, Preset};
                use symphony_core::graph::NodeKind;
                let layers = self.s.doc.layers.clone();
                if how == "focus" {
                    if let Some(back) = layers.last() {
                        if let Some(NodeKind::Peg(peg)) =
                            self.s.doc.graph.node_mut(back.peg).map(|n| &mut n.kind)
                        {
                            peg.z = symphony_core::anim::Value::Constant(1600.0);
                        }
                    }
                    let camera = &mut self.s.doc.camera;
                    camera.focus.on = true;
                    camera.focus.aperture = symphony_core::anim::Value::Constant(2.0);
                    camera.focus.focus = layers
                        .first()
                        .map_or(FocusOn::Stage, |l| FocusOn::Layer(l.node));
                } else if let Some(p) = Preset::ALL.into_iter().find(|p| p.title() == how) {
                    p.apply(&mut self.s.doc.camera);
                } else if let Some((_, mm, lens)) = symphony_core::camera::KIT
                    .iter()
                    .find(|(name, ..)| *name == how)
                {
                    // A lens from the kit, with the back layer pushed away
                    // so its blur shows.
                    self.s.doc.camera_fov =
                        symphony_core::anim::Value::Constant(symphony_core::camera::fov_of_mm(*mm));
                    self.s.doc.camera.lens = *lens;
                }
                self.s.doc.version += 1;
                views::node::show_camera_properties(&mut self.s, &mut self.node_view);
            }
        }
        // SYMPHONY_SHOT_GROUP=card|inside: the first layer's peg and drawing
        // grouped, seen from outside or from inside the group.
        if let (Some(_), Ok(how)) = (&self.shot, std::env::var("SYMPHONY_SHOT_GROUP")) {
            if self.s.doc.node_groups.is_empty() {
                if let Some(layer) = self.s.doc.layers.first().copied() {
                    views::node::select_nodes(&mut self.node_view, &[layer.peg, layer.node]);
                    views::node::group_selection(&mut self.s, &mut self.node_view);
                    if how == "inside" {
                        views::node::enter_selected_group(&self.s, &mut self.node_view);
                    }
                }
            }
        }
        // SYMPHONY_SHOT_REFERENCE=<file>:<file>…: those pictures and a note
        // on the reference board, open in a floating window.
        if let (Some(_), Ok(files)) = (&self.shot, std::env::var("SYMPHONY_SHOT_REFERENCE")) {
            if !self.shot_imported {
                self.shot_imported = true;
                let ctx = ui.ctx().clone();
                let paths = files.split(':').map(PathBuf::from).collect();
                self.reference.add_files(&ctx, paths, None);
                let id = self.s.doc.ids.fresh();
                self.s
                    .doc
                    .reference
                    .items
                    .push(symphony_core::reference::Item {
                    id,
                    kind: symphony_core::reference::ItemKind::Note {
                        text:
                            "Squash on contact, stretch on the way up. Hold the top for two frames."
                                .into(),
                    },
                    rect: [-200.0, 260.0, 300.0, 120.0],
                    flip: false,
                });
                self.show_floating(&ctx, View::Reference);
            }
        }
        // SYMPHONY_SHOT_IMPORT=<file>: import any file as if dropped.
        if let (Some(_), Some(p)) = (&self.shot, std::env::var_os("SYMPHONY_SHOT_IMPORT")) {
            if !self.shot_imported {
                self.shot_imported = true;
                let ctx = ui.ctx().clone();
                self.import_paths(&ctx, vec![p.into()]);
            }
        }
        if let (Some(_), Some(p)) = (&self.shot, std::env::var_os("SYMPHONY_SHOT_DROP")) {
            if self.brush_import.is_none() && !self.presets.brush.iter().any(|p| p.source.is_some())
            {
                self.brush_import = Some(brush_import::BrushImport::finished(vec![p.into()]));
            }
        }
        if self.shot.is_some() && std::env::var_os("SYMPHONY_SHOT_LOADING").is_some() {
            feedback::loading_screen(
                ui,
                "Building the latest Symphony",
                Some("Compiling symphony-core (148 of about 246)"),
                Some(0.6),
                12.4,
            );
            return;
        }

        if self.shot.is_none() && ctx.input(|i| i.viewport().close_requested()) && !self.allow_close
        {
            if self.save_dialog.is_some()
                || self.versions.is_some()
                || self
                    .welcome
                    .as_ref()
                    .is_some_and(welcome::Welcome::creating)
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else if self.s.dirty() || self.saving.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.guard(&ctx, Pending::Quit);
            }
        }

        self.poll_startup();
        if self.welcome.is_some() {
            self.last_time = Some(ctx.input(|i| i.time));
            self.poll_saves(&ctx);
            self.poll_open();
            if let Some(welcome) = self.welcome.as_mut() {
                self.wallpaper.paint(ui);
                match welcome.ui(
                    ui,
                    &self.recent_projects,
                    self.recovery_scan.is_some(),
                    self.opening.is_some(),
                    &|rect| self.wallpaper.glass_rounded(rect, theme::HERO_RADIUS),
                ) {
                    Some(welcome::Action::Open) => self.open_dialog(&ctx),
                    Some(welcome::Action::Recent(path)) => self.open_path(path, false, &ctx),
                    Some(welcome::Action::Cancel) => self.welcome = None,
                    Some(welcome::Action::Created(scene, path)) => {
                        self.remember_project(&path);
                        self.replace_session(Session::from_doc(*scene, Some(path)));
                        self.welcome = None;
                    }
                    None => {}
                }
                self.dialogs(&ctx);
                return;
            }
        }

        let samples = match &self.pen {
            Some(p) => {
                let mut s = std::mem::take(&mut self.pen_backlog);
                s.extend(p.drain());
                if self.preferences_owns_input(&ctx) && !ctx.input(|i| i.focused) {
                    s.clear();
                }
                s
            }
            None => camera::pointer_samples(&ctx),
        };
        let device = self.pen.as_ref().map(|p| p.device());
        let now = ctx.input(|i| i.time);
        self.poll_saves(&ctx);
        self.poll_open();
        self.poll_codec();
        self.recorder.tick(&mut self.s, &ctx);
        if let Some(problem) = self.recorder.take_problem() {
            self.s.notice = Some(problem);
        }
        self.expire_notice(now);
        self.autosave(now);
        self.tick_playback(&ctx);
        let editing_text = ctx.text_edit_focused();
        let title = if self.s.dirty() {
            format!("{} (edited) - Symphony", self.s.name())
        } else {
            format!("{} - Symphony", self.s.name())
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        self.wallpaper.sync_camera_session(&self.s.key);
        self.camera.capture_wallpaper(self.wallpaper.uses_camera());
        let perf_t = std::time::Instant::now();
        self.wallpaper.paint(ui);
        let chrome = ui.painter().clone();
        perf_span("wallpaper", perf_t);
        let top_background = chrome.add(egui::Shape::Noop);
        // The Symphony profile merges Brush and Pencil into one Pen tool.
        self.s.pen_modes = self.profile == keymap::Profile::Symphony;
        if matches!(self.s.tool, Tool::Brush | Tool::Pencil) {
            self.s.last_pen = self.s.tool;
        }
        let top = egui::Panel::top("top-bar")
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 0)))
            .exact_size(theme::TOP_BAR)
            .show(ui, |ui| {
                let perf_t = std::time::Instant::now();
                self.top_bar(ui);
                perf_span("top bar", perf_t);
            });
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("floating-window-top"),
                top.response.rect.bottom().ceil(),
            );
        });
        chrome.set(
            top_background,
            self.wallpaper
                .chrome(top.response.rect, wallpaper::ChromeSide::Top),
        );

        // Tools follow what you're working on (a peg, or drawings).
        self.s.fit_tool_to_context();
        self.cursor_feedback(&ctx);
        // Sound follows the playhead (and plays a slice when scrubbing).
        self.player
            .sync(&ctx, &self.s.doc, self.s.frame, self.s.playing);
        // Unsaved and recovered scenes find imported files in the cache.
        if let Some(cache) = import::cache_dir() {
            if !self.s.doc.media_dirs.contains(&cache) {
                self.s.doc.media_dirs.push(cache);
            }
        }
        let now = ctx.input(|i| i.time);
        if let Some((shown, since)) = &self.notice_shown {
            if now - since > 4.0 && self.s.notice.as_deref() == Some(shown.as_str()) {
                self.s.notice = None;
                self.notice_shown = None;
            }
        }
        let bottom_background = chrome.add(egui::Shape::Noop);
        let bottom = egui::Panel::bottom("status")
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 0)))
            .exact_size(theme::STATUS_BAR)
            .show(ui, |ui| self.status_bar(ui, device.as_ref()));
        chrome.set(
            bottom_background,
            self.wallpaper
                .chrome(bottom.response.rect, wallpaper::ChromeSide::Bottom),
        );
        let perf_t = std::time::Instant::now();
        self.tools_panel(ui);
        perf_span("tools panel", perf_t);

        if self.tool_options_open {
            let id = egui::Id::unique("floating-tool-properties");
            let glass = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, id));
            let background = glass.add(egui::Shape::Noop);
            let window = egui::Window::new("Tool Properties")
                .constrain_to(floating_window_bounds(&ctx))
                .id(id)
                .frame(
                    egui::Frame::window(&ctx.global_style())
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(egui::Stroke::NONE),
                )
                .open(&mut self.tool_options_open)
                .default_width(310.0)
                .default_height(380.0)
                .show(&ctx, |ui| {
                    panels::tool_properties(ui, &mut self.s, &mut self.presets, device.as_ref())
                });
            if let Some(window) = window {
                let rect = window.response.rect;
                glass.set(background, {
                    let mut surface = backdrop::glass(&ctx, rect, f32::from(theme::WINDOW_RADIUS));
                    surface.push(egui::Shape::rect_filled(
                        rect,
                        theme::WINDOW_RADIUS,
                        theme::BG_INPUT.gamma_multiply(0.60),
                    ));
                    egui::Shape::Vec(surface)
                });
                theme::glass_rim_rounded(&glass, rect, theme::WINDOW_RADIUS);
            }
        }

        if self.palette.is_none()
            && self.pending.is_none()
            && self.save_dialog.is_none()
            && self.versions.is_none()
            && self.opening.is_none()
            && self.error.is_none()
            && self.recovered.is_empty()
            && !egui::Popup::is_any_open(&ctx)
            && !editing_text
        {
            if cfg!(target_os = "macos")
                && ctx.input(|i| i.key_pressed(egui::Key::Comma))
                && self.mac_settings_shortcut()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma))
            {
                self.run_command(&ctx, search::Command::OpenPreferences);
            } else if self.show_preferences
                && self.embedded_preferences(&ctx)
                && (widgets::dialog_cancel(&ctx)
                    || (cfg!(target_os = "macos")
                        && ctx
                            .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::W))))
            {
                self.show_preferences = false;
            }
        }
        if self.embedded_preferences(&ctx) {
            self.embedded_preferences_ui(&ctx);
        }
        let mut open = self.show_icon_sheet;
        egui::Window::new("Icon sheet")
            .constrain_to(floating_window_bounds(&ctx))
            .open(&mut open)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(&ctx, panels::icon_sheet);
        self.show_icon_sheet = open;

        let ws = self.workspace;
        let maximised = self.maximised;
        let layout = &mut self
            .layouts
            .iter_mut()
            .find(|(w, _)| *w == ws)
            .expect("layout")
            .1;
        let active: Vec<View> = layout
            .main_surface()
            .iter()
            .filter_map(|node| node.get_leaf())
            .filter_map(|leaf| leaf.tabs.get(leaf.active.0).copied())
            .collect();
        let tab_locations = layout
            .iter_all_tabs()
            .map(|(path, tab)| (path.node_path(), *tab))
            .collect();
        layout.translations.tab_context_menu.close_button = "Remove".into();
        self.hovered_view = None;
        let perf_dock = std::time::Instant::now();
        // Tool and Node Properties sharing a narrow leaf shorten their tab
        // names; the change holds near its width (adaptive::past).
        let shared = layout
            .iter_leaves()
            .filter(|(_, leaf)| {
                leaf.tabs.contains(&View::ToolProperties)
                    && leaf.tabs.contains(&View::LayerProperties)
                    && !leaf.tabs.contains(&View::Node)
            })
            .map(|(_, leaf)| leaf.rect().width())
            .reduce(f32::min);
        let compact_properties = shared.is_some_and(|width| {
            !symphony_ui::adaptive::past(&ctx, egui::Id::unique("compact-properties"), width, 256.)
        });
        let mut viewer = Viewer {
            compact_properties,
            ctx: ctx.clone(),
            active,
            tab_locations,
            tab_request: None,
            workspace: ws,
            s: &mut self.s,
            camera: &mut self.camera,
            drawing: &mut self.drawing,
            node_view: &mut self.node_view,
            manual: &mut self.manual,
            colour_lab: &mut self.colour_lab,
            reference: &mut self.reference,
            function: &mut self.function,
            timing: &mut self.timing,
            samples: &samples,
            device: device.as_ref(),
            profile: self.profile,
            presets: &mut self.presets,
            hovered: &mut self.hovered_view,
        };
        let central = egui::Frame::new();
        egui::CentralPanel::default()
            .frame(central)
            .show(ui, |ui| match maximised {
                Some(v) => {
                    let painter = ui.painter().clone();
                    let background = painter.add(egui::Shape::Noop);
                    let card = egui::Frame::new()
                        .fill(theme::panel_surface())
                        .corner_radius(theme::GLASS_RADIUS)
                        .outer_margin(egui::Margin::same(theme::GUTTER as i8))
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| viewer.view(ui, v));
                    let rect = card.response.rect.shrink(theme::GUTTER);
                    if let Some(mask) = self.wallpaper.glass(rect) {
                        painter.set(background, mask);
                    }
                    theme::glass_rim(&painter, rect);
                }

                None => {
                    // Reserve the fill below the dock's widgets. Leaf bounds are
                    // final only after the splitters have processed this frame.
                    let painter = ui.painter().clone();
                    let background = painter.add(egui::Shape::Noop);
                    // Floating views are glass like every other panel:
                    // the blurred wallpaper under a translucent tint.
                    // Floating views: live blur of what's behind them.
                    let blur_ctx = ui.ctx().clone();
                    let backdrop = move |rect: egui::Rect| {
                        backdrop::glass(&blur_ctx, rect, f32::from(theme::GLASS_RADIUS))
                    };
                    DockArea::new(layout)
                        .style(theme::dock_style(ui.style()))
                        .window_bounds(floating_window_bounds(ui.ctx()))
                        .window_frame(theme::glass_window_frame(ui.style()))
                        .window_backdrop(&backdrop)
                        .show_add_buttons(false)
                        // Docked views close from the tab's right-click
                        // menu; only floating windows get a × (is_closeable).
                        .show_close_buttons(true)
                        .show_leaf_close_all_buttons(false)
                        .show_leaf_collapse_buttons(false)
                        .show_inside(ui, &mut viewer);
                    dock_motion::paint(ui.ctx(), ws, layout);
                    let tab_request = viewer
                        .tab_request
                        .take()
                        .or_else(|| tab_strip_menu(ui, layout, ws, &viewer.tab_locations));
                    if let Some((section, tab)) = tab_request {
                        if let Some(old) = layout.find_tab(&tab) {
                            if old.node_path() != section {
                                if let Ok(leaf) = layout.leaf(old.node_path()) {
                                    dock_motion::start(ui.ctx(), ws, tab, leaf.rect());
                                }
                            }
                        }
                        add_tab_to(layout, section, tab);
                        ui.ctx().request_repaint();
                    }
                    let mut fills = Vec::new();
                    for leaf in layout
                        .main_surface()
                        .iter()
                        .filter_map(|node| node.get_leaf())
                    {
                        let rect = leaf.rect();
                        if rect.is_positive() && !leaf.tabs.is_empty() {
                            fills.extend(self.wallpaper.glass(rect));
                            fills.push(egui::Shape::rect_filled(
                                rect,
                                theme::GLASS_RADIUS,
                                theme::panel_surface(),
                            ));
                            theme::glass_rim(&painter, rect);
                        }
                    }
                    painter.set(background, egui::Shape::Vec(fills));
                    let rects: Vec<egui::Rect> = layout
                        .main_surface()
                        .iter()
                        .filter_map(|node| node.get_leaf())
                        .filter(|leaf| !leaf.tabs.is_empty())
                        .map(|leaf| leaf.rect())
                        .collect();
                    resize_grip(ui, &rects);
                    perf_span("dock total", perf_dock);
                }
            });

        let codec_path = self.codec();
        let downloading = self.codec_download.is_some();
        if self
            .export
            .ui(&ctx, &self.s, codec_path, downloading)
            .download_codec
        {
            self.start_codec_download(&ctx);
        }
        let codec_path = self.codec();
        if self
            .timelapse
            .ui(
                &ctx,
                &mut self.s,
                &mut self.recorder,
                codec_path,
                downloading,
            )
            .download_codec
        {
            self.start_codec_download(&ctx);
        }
        // Last session crashed: offer to send the report (the tester sees
        // it in a pre-filled issue before anything is sent).
        if let Some((path, report)) = self.crash_report.clone() {
            let mut done = false;
            theme::glass_modal(&ctx, "symphony-crash-report").show(&ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading("Symphony closed unexpectedly");
                ui.add_space(6.0);
                ui.label(
                    "Sorry about that. A report of what went wrong was saved. Sending it \
                     opens a pre-filled bug report in your browser, so you can read it and \
                     add what you were doing before you submit it.",
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if symphony_ui::widgets::primary_button(ui, "Send report…", true).clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(crash::issue_url(&report)));
                        done = true;
                    }
                    if ui.button("Show report").clicked() {
                        if let Some(dir) = path.parent() {
                            ctx.open_url(egui::OpenUrl::new_tab(format!(
                                "file://{}",
                                dir.display()
                            )));
                        }
                    }
                    if ui.button("Don't send").clicked() {
                        done = true;
                    }
                });
            });
            if done {
                crash::handled(&path);
                self.crash_report = None;
            }
        }
        let mut open = self.show_licences;
        egui::Window::new("Licences")
                .constrain_to(floating_window_bounds(&ctx))
            .open(&mut open)
            .collapsible(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(floating_window_bounds(&ctx).center())
            .default_size([560.0, 480.0])
            .show(&ctx, |ui| {
                ui.label("Symphony is free software under the GNU General Public License, version 3 or later.");
                ui.separator();
                ui.heading("OpenH264");
                ui.label(codec::NOTICE);
                egui::ScrollArea::vertical().max_height(ui.available_height().max(72.)).show(ui, |ui| {
                    ui.label(egui::RichText::new(codec::LICENSE).font(theme::dense()));
                    ui.separator();
                    ui.heading("Bricolage Grotesque");
                    ui.label(egui::RichText::new(theme::WORDMARK_LICENSE).font(theme::dense()));
                    ui.separator();
                    ui.heading("Colour Lab pictures");
                    ui.label(
                        "The Studio and Outdoors pictures a reflective object can mirror are \
                         photos from Poly Haven (polyhaven.com), released under CC0: Studio \
                         Small 09 by Sergej Majboroda and Lilienstein by Andreas Mischok.",
                    );
                });
            });
        self.show_licences = open;
        self.file_drops(&ctx);
        self.quick_colour.ui(&ctx, &mut self.s);
        views::colour_picker::dropper::update(&ctx);
        // A suggested set added from a colour editor's Goes with.
        for (name, colours) in views::colour_picker::take_add_requests(&ctx) {
            self.s.add_colours(
                &format!("Add {name} colours"),
                colours
                    .into_iter()
                    .map(|[r, g, b]| (format!("#{r:02X}{g:02X}{b:02X}"), [r, g, b, 255]))
                    .collect(),
            );
        }
        // "Open Colour Lab…" in a colour editor.
        if let Some(rgb) =
            ctx.data_mut(|d| d.remove_temp::<[u8; 3]>(views::colour_lab::open_request()))
        {
            self.colour_lab.use_colour(rgb);
            self.show_floating(&ctx, View::ColourLab);
        }
        // Screenshot mode: SYMPHONY_SHOT_MAX=<view title> fills the window
        // with that view (Maximise view), for close-up shots.
        if self.shot.is_some() {
            if let (None, Ok(name)) = (self.maximised, std::env::var("SYMPHONY_SHOT_MAX")) {
                self.maximised = View::ALL.into_iter().find(|v| v.title() == name);
            }
            // SYMPHONY_SHOT_FLOATING=<view title>: that view in a floating window.
            if let Some(view) = std::env::var("SYMPHONY_SHOT_FLOATING")
                .ok()
                .and_then(|name| View::ALL.into_iter().find(|v| v.title() == name))
            {
                self.show_floating(&ctx, view);
            }
            // SYMPHONY_SHOT_SWATCHES: the Colour view in Swatch mode.
            if std::env::var_os("SYMPHONY_SHOT_SWATCHES").is_some() {
                ctx.data_mut(|d| {
                    d.insert_persisted(egui::Id::unique("colour-view-swatch-mode"), true)
                });
            }
            // SYMPHONY_SHOT_PICKER=<0 Wheel|1 Square|2 Perceptual|3 Value>: the
            // current colour's editor open in that layout.
            // SYMPHONY_SHOT_SECTIONS=<keys,...>: those editor sections open
            // (colour-numbers, colour-goes-with, colour-lab, colour-blend).
            if let Ok(keys) = std::env::var("SYMPHONY_SHOT_SECTIONS") {
                for key in keys.split(',') {
                    for roomy in [false, true] {
                        symphony_ui::adaptive::set_open(&ctx, key, roomy, true);
                    }
                }
            }
            if let Some(layout) = std::env::var("SYMPHONY_SHOT_PICKER")
                .ok()
                .and_then(|v| v.parse::<u8>().ok())
            {
                let quick = std::env::var_os("SYMPHONY_SHOT_QUICK").is_some();
                // SYMPHONY_SHOT_LAB_SHAPE=<index>: the Colour Lab section's shape.
                if let Some(shape) = std::env::var("SYMPHONY_SHOT_LAB_SHAPE")
                    .ok()
                    .and_then(|v| v.parse::<u8>().ok())
                {
                    ctx.data_mut(|d| {
                        d.insert_persisted(views::colour_picker::lab_shape_id(), shape)
                    });
                }
                ctx.data_mut(|d| {
                    d.insert_persisted(views::colour_picker::layout_id(), layout);
                    if !quick {
                        d.insert_temp(egui::Id::unique("shot-open-colour-editor"), true);
                    }
                });
            }
            // SYMPHONY_SHOT_LAB_REFLECTION=<0..=100>: the Colour Lab's object
            // that reflective (0 matte, 100 chrome).
            if let Some(r) = std::env::var("SYMPHONY_SHOT_LAB_REFLECTION")
                .ok()
                .and_then(|v| v.parse::<f32>().ok())
            {
                self.colour_lab.lab.reflection = (r / 100.0).clamp(0.0, 1.0);
            }
            // SYMPHONY_SHOT_LAB_PICTURE=<studio|outdoors|path>: what the
            // Colour Lab's object reflects.
            if let Ok(p) = std::env::var("SYMPHONY_SHOT_LAB_PICTURE") {
                self.colour_lab.lab.picture = Some(match p.as_str() {
                    "studio" => symphony_core::lab::Picture::Studio,
                    "outdoors" => symphony_core::lab::Picture::Outdoors,
                    path => symphony_core::lab::Picture::File(path.to_owned()),
                });
            }
            // SYMPHONY_SHOT_LAB=<x>,<y>: the Colour Lab with that pixel picked.
            if let Some((x, y)) = std::env::var("SYMPHONY_SHOT_LAB")
                .ok()
                .and_then(|v| {
                    v.split_once(',')
                        .map(|(x, y)| (x.parse().ok(), y.parse().ok()))
                })
                .and_then(|(x, y)| Some((x?, y?)))
            {
                self.colour_lab.pick([x, y]);
            }
            // SYMPHONY_SHOT_QUICK: the quick colour picker (Q) open.
            if std::env::var_os("SYMPHONY_SHOT_QUICK").is_some() && !self.quick_colour.is_open() {
                self.quick_colour.toggle(&ctx, None);
            }
            // SYMPHONY_SHOT_SWATCH=<index>: the current colour.
            if let Some(sw) = std::env::var("SYMPHONY_SHOT_SWATCH")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .and_then(|i| self.s.doc.palette.swatches.get(i))
            {
                self.s.swatch = sw.id;
            }
            // SYMPHONY_SHOT_DYNAMICS=gradient,hue_per_stroke,...: dynamic
            // colour on the current colour.
            if let Ok(list) = std::env::var("SYMPHONY_SHOT_DYNAMICS") {
                use symphony_core::dynamics::{Behaviour, Dynamics};
                let behaviours: Vec<Behaviour> = list
                    .split(',')
                    .filter_map(|name| {
                        Some(match name.trim() {
                            "hue_per_stroke" => Behaviour::hue_per_stroke(),
                            "value_per_stroke" => Behaviour::value_per_stroke(),
                            "hue_along" => Behaviour::hue_along(),
                            "value_along" => Behaviour::value_along(),
                            "gradient" => Behaviour::gradient([250, 190, 40]),
                            "across" => Behaviour::across(),
                            "patches" => Behaviour::patches(),
                            "direction" => Behaviour::direction(),
                            "shine" => Behaviour::shine(),
                            "shimmer" => Behaviour::shimmer(),
                            "mix" => Behaviour::mix(vec![[220, 60, 60], [60, 90, 220]]),
                            _ => return None,
                        })
                    })
                    .map(|mut b| {
                        b.amount = 1.0;
                        b
                    })
                    .collect();
                let id = self.s.swatch;
                // SYMPHONY_SHOT_DYNAMICS_RGB=r,g,b: and this base colour.
                let rgb: Option<Vec<u8>> = std::env::var("SYMPHONY_SHOT_DYNAMICS_RGB")
                    .ok()
                    .map(|v| v.split(',').filter_map(|c| c.trim().parse().ok()).collect());
                if let Some(sw) = self
                    .s
                    .doc
                    .palette
                    .swatches
                    .iter_mut()
                    .find(|sw| sw.id == id)
                {
                    if let Some([r, g, b]) =
                        rgb.as_deref().and_then(|c| <[u8; 3]>::try_from(c).ok())
                    {
                        sw.rgb = [r, g, b];
                    }
                    sw.dynamics = Some(Box::new(Dynamics {
                        behaviours,
                        ..Default::default()
                    }));
                }
            }
            // SYMPHONY_SHOT_ZOOM=<percent>: the canvas zoom.
            if let Some(z) = std::env::var("SYMPHONY_SHOT_ZOOM")
                .ok()
                .and_then(|v| v.parse::<f32>().ok())
            {
                self.camera.set_zoom(z / 100.0);
                self.drawing.set_zoom(z / 100.0);
            }
        }
        // Screenshot mode: SYMPHONY_SHOT_MANUAL=<page>[#heading] opens the
        // Manual there.
        if let (Some(_), Ok(target)) = (&self.shot, std::env::var("SYMPHONY_SHOT_MANUAL")) {
            if !self.shot_search_opened {
                let (slug, anchor) = match target.split_once('#') {
                    Some((p, a)) => (p.to_owned(), Some(a.to_owned())),
                    None => (target, None),
                };
                if let Some(page) = symphony_manual::find(&slug) {
                    self.manual.open(page.slug, anchor);
                    self.show_manual(&ctx);
                }
                self.shot_search_opened = true;
            }
        }
        // Screenshot mode: SYMPHONY_SHOT_SEARCH="query" opens search typed.
        if let (Some(_), Ok(q)) = (&self.shot, std::env::var("SYMPHONY_SHOT_SEARCH")) {
            if !self.shot_search_opened {
                let mut st =
                    views::palette::PaletteState::new(egui::pos2(520.0, 260.0), Some(View::Camera));
                st.query = q;
                // SYMPHONY_SHOT_RECORD: the "press the new shortcut" prompt.
                if std::env::var_os("SYMPHONY_SHOT_RECORD").is_some() {
                    st.record_for_review(keymap::Action::MirrorView, "Mirror view");
                }
                self.palette = Some(st);
                self.shot_search_opened = true;
            }
        }
        if self.camera.render_effects {
            let wallpaper_pixels = self.camera.wallpaper_pixels(&self.s);
            self.wallpaper
                .update_camera(&ctx, &self.s, wallpaper_pixels);
        }
        views::node::windows(&ctx, &mut self.s, &mut self.node_view);
        if let Some((id, format)) = ctx.data_mut(|data| {
            type WriteExport = (symphony_core::graph::NodeId, symphony_render::Format);
            let key = egui::Id::unique("write-export");
            let request = data.get_temp::<WriteExport>(key);
            data.remove::<WriteExport>(key);
            request
        }) {
            self.export.open_write(format, &self.s, id);
        }
        if !editing_text
            && self.opening.is_none()
            && self.pending.is_none()
            && self.versions.is_none()
            && self.save_dialog.is_none()
            && self.recovered.is_empty()
            && self.error.is_none()
        {
            self.shortcuts(&ctx);
        }

        self.search_box(&ctx);
        self.timing.bookmark_window(&ctx, &mut self.s);
        self.dialogs(&ctx);

        if let Some(pen) = &self.pen {
            pen.set_cursor(pen_cursor(ctx.output(|o| o.cursor_icon)));
        }
        let pending = self.pen.as_ref().is_some_and(|p| p.has_pending());
        if pending || self.camera.busy() || self.drawing.busy() {
            ctx.request_repaint();
        }
        if self.export.busy() || self.saving.is_some() || self.autosaving.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // Keep autosave ticking even when idle.
        ctx.request_repaint_after(std::time::Duration::from_secs(5));
    }
}

/// The pen's cursor for what egui wants this frame. The canvas asks for
/// none and draws its own.
fn pen_cursor(icon: egui::CursorIcon) -> symphony_pen::Cursor {
    use egui::CursorIcon as I;
    use symphony_pen::Cursor as C;
    match icon {
        I::None => C::Hidden,
        I::Default => C::Default,
        I::ContextMenu => C::ContextMenu,
        I::Help => C::Help,
        I::PointingHand => C::Pointer,
        I::Progress => C::Progress,
        I::Wait => C::Wait,
        I::Cell => C::Cell,
        I::Crosshair => C::Crosshair,
        I::Text => C::Text,
        I::VerticalText => C::VerticalText,
        I::Alias => C::Alias,
        I::Copy => C::Copy,
        I::Move => C::Move,
        I::NoDrop => C::NoDrop,
        I::NotAllowed => C::NotAllowed,
        I::Grab => C::Grab,
        I::Grabbing => C::Grabbing,
        I::AllScroll => C::AllScroll,
        I::ResizeHorizontal => C::ResizeEw,
        I::ResizeVertical => C::ResizeNs,
        I::ResizeNeSw => C::ResizeNesw,
        I::ResizeNwSe => C::ResizeNwse,
        I::ResizeEast => C::ResizeE,
        I::ResizeNorth => C::ResizeN,
        I::ResizeNorthEast => C::ResizeNe,
        I::ResizeNorthWest => C::ResizeNw,
        I::ResizeSouth => C::ResizeS,
        I::ResizeSouthEast => C::ResizeSe,
        I::ResizeSouthWest => C::ResizeSw,
        I::ResizeWest => C::ResizeW,
        I::ResizeColumn => C::ResizeCol,
        I::ResizeRow => C::ResizeRow,
        I::ZoomIn => C::ZoomIn,
        I::ZoomOut => C::ZoomOut,
    }
}

/// On macOS the top bar becomes the title bar: content runs under it and
/// the window buttons float at its left (D3.1, D12.2).
fn viewport() -> egui::ViewportBuilder {
    // Design review can force a window size: SYMPHONY_SHOT_SIZE=1280x800.
    let size = std::env::var("SYMPHONY_SHOT_SIZE")
        .ok()
        .and_then(|v| {
            v.split_once('x')
                .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))
        })
        .unwrap_or([1440.0, 900.0]);
    let v = egui::ViewportBuilder::default()
        .with_icon(app_icon::window_icon())
        .with_title("Symphony")
        .with_inner_size(size)
        .with_min_inner_size([960.0, 600.0]);
    if cfg!(target_os = "macos") {
        v.with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
    } else {
        v
    }
}

fn main() -> eframe::Result {
    // `symphony code …` checks and runs code nodes for coding agents,
    // without the window (and without waiting on another open Symphony).
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "code") {
        std::process::exit(code_cli::run(&args[2..]));
    }
    crash::install();
    let _version_lock = std::env::current_exe()
        .and_then(|exe| symphony_launcher::editor_lock(&exe))
        .map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--update")) {
        return symphony_launcher::run_release_manager(true);
    }
    let options = eframe::NativeOptions {
        viewport: viewport(),
        // A forced review size must win over the remembered window size.
        persist_window: std::env::var_os("SYMPHONY_SHOT_SIZE").is_none(),
        // Screenshot runs keep their state in a throwaway folder, so a
        // design review never reads or changes the real preferences.
        persistence_path: std::env::var_os("SYMPHONY_SCREENSHOT")
            .map(|_| std::env::temp_dir().join("symphony-shot-state")),
        // Queue one frame, not two: the pen shows up a frame sooner. Our
        // GPU work per frame is small, which is when egui recommends it.
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            surface: eframe::egui_wgpu::SurfaceConfig::LOW_LATENCY,
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "Symphony",
        options,
        Box::new(|cc| Ok(Box::new(SymphonyApp::new(cc)))),
    )
}

#[cfg(test)]
mod workspace_control_tests {
    use super::*;
    use egui_kittest::Harness;

    #[test]
    fn preferences_window_consumes_its_close_shortcuts() {
        let mut h = Harness::builder().build_ui_state(
            |ui, closed| {
                if preferences_close_requested(ui.ctx()) {
                    *closed += 1;
                }
            },
            0,
        );
        h.key_press(egui::Key::W);
        h.run_steps(2);
        assert_eq!(*h.state(), 0);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
        h.run_steps(2);
        assert_eq!(*h.state(), 1);
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        assert_eq!(*h.state(), 2);
    }

    #[test]
    fn restored_window_position_clears_the_menu_bar() {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(760.0, 520.0))
            .build_ui_state(
                |ui, rect| {
                    ui.data_mut(|data| {
                        data.insert_temp(egui::Id::unique("floating-window-top"), 56.0_f32)
                    });
                    *rect = preferences_window(ui.ctx(), egui::Id::unique("test-window-bounds"))
                        .current_pos(egui::pos2(320.0, 8.0))
                        .show(ui.ctx(), |ui| ui.set_min_size(egui::vec2(250.0, 140.0)))
                        .unwrap()
                        .response
                        .rect;
                },
                egui::Rect::NOTHING,
            );
        harness.run_steps(3);
        assert!(harness.state().top() >= 56.0, "{:?}", harness.state());
    }

    #[test]
    fn preferences_title_bar_moves_the_window() {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(760.0, 520.0))
            .build_ui_state(
                |ui, rect| {
                    *rect = preferences_window(ui.ctx(), egui::Id::unique("test-preferences"))
                        .show(ui.ctx(), |ui| {
                            ui.set_min_size(egui::vec2(300.0, 180.0));
                            ui.label("Settings");
                        })
                        .unwrap()
                        .response
                        .rect;
                },
                egui::Rect::NOTHING,
            );
        harness.run_steps(3);
        harness.set_size(egui::vec2(900., 620.)).run_steps(3);
        assert!(
            (harness.state().center().x - 450.).abs() < 2.,
            "{:?}",
            harness.state()
        );
        let before = *harness.state();
        let start = egui::pos2(before.center().x, before.top() + 11.0);
        let end = start + egui::vec2(62.0, 30.0);
        for (pos, pressed) in [
            (start, None),
            (start, Some(true)),
            (end, None),
            (end, Some(false)),
        ] {
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = pressed {
                harness.input_mut().events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            harness.run_steps(1);
        }
        let delta = harness.state().center() - before.center();
        assert!(
            (delta.x - 62.0).abs() < 2.0 && (delta.y - 30.0).abs() < 2.0,
            "{delta:?}"
        );
        let placed = harness.state().center();
        harness.set_size(egui::vec2(1040., 740.)).run_steps(3);
        assert!(harness.state().center().distance(placed) < 2.);
    }

    #[test]
    fn slider_click_keeps_the_rail_focused_for_precise_arrow_steps() {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(500.0, 200.0))
            .build_ui_state(
                |ui, (value, position)| {
                    let response = symphony_ui::widgets::precise_slider(
                        ui,
                        egui::Slider::new(value, 0.0..=10.0)
                            .text("Test slider")
                            .step_by(0.1)
                            .show_value(false),
                    );
                    *position = response.rect.center();
                },
                (5.0f32, egui::Pos2::ZERO),
            );
        harness.run_steps(2);
        let pos = harness.state().1;
        for pressed in [true, false] {
            harness.input_mut().events.extend([
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            harness.run_steps(1);
        }
        let before = harness.state().0;
        harness.input_mut().events.push(egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(1);
        assert!((harness.state().0 - before - 0.1).abs() < 0.0001);
    }

    /// Where each left/right divider sits: (top of its area, x).
    fn divider_xs(layout: &DockState<View>) -> Vec<(f32, f32)> {
        let mut xs: Vec<(f32, f32)> = layout
            .main_surface()
            .iter()
            .filter_map(|n| match n {
                egui_dock::Node::Horizontal(s) => {
                    Some((s.rect.top(), s.rect.left() + s.rect.width() * s.fraction))
                }
                _ => None,
            })
            .collect();
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        xs
    }

    #[test]
    fn dragging_a_divider_near_its_neighbour_snaps_them_into_line() {
        struct TestViewer;
        impl egui_dock::TabViewer for TestViewer {
            type Tab = View;
            fn id(&mut self, tab: &mut View) -> egui::Id {
                egui::Id::unique(("snap-test-tab", *tab))
            }
            fn title(&mut self, tab: &mut View) -> egui::WidgetText {
                tab.title().into()
            }
            fn ui(&mut self, _: &mut egui::Ui, _: &mut View) {}
        }
        // Two rows, each split left/right, the dividers 35 points apart.
        let mut layout = DockState::new(vec![View::Camera]);
        let surface = layout.main_surface_mut();
        let [top, bottom] =
            surface.split_below(egui_dock::NodeIndex::root(), 0.5, vec![View::Timeline]);
        surface.split_right(top, 0.5, vec![View::Drawing]);
        surface.split_right(bottom, 0.55, vec![View::Node]);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 400.0))
            .build_ui_state(
                |ui, layout| {
                    DockArea::new(layout)
                        .style(theme::dock_style(ui.style()))
                        .show_inside(ui, &mut TestViewer);
                },
                layout,
            );
        harness.run_steps(3);
        let xs = divider_xs(harness.state());
        let (target, start) = (xs[0].1, xs[1].1);
        assert!(start - target > 20.0, "{xs:?}");
        // Drag the bottom divider to 6 points short of the top one.
        let y = 300.0;
        let mut at = egui::pos2(start, y);
        harness.input_mut().events.extend([
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        harness.run_steps(1);
        while at.x > target + 6.0 {
            at.x = (at.x - 4.0).max(target + 6.0);
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(at));
            harness.run_steps(1);
        }
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(3);
        let xs = divider_xs(harness.state());
        assert!((xs[0].1 - xs[1].1).abs() < 0.5, "snapped into line: {xs:?}");
        assert!((xs[0].1 - target).abs() < 0.5, "the other one stays put");

        // Lined up, the crossing moves all three dividers, on both axes.
        let row_y = |layout: &DockState<View>| {
            layout
                .main_surface()
                .iter()
                .find_map(|n| match n {
                    egui_dock::Node::Vertical(s) => {
                        Some(s.rect.top() + s.rect.height() * s.fraction)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let y0 = row_y(harness.state());
        let mut at = egui::pos2(xs[0].1, y0);
        harness.input_mut().events.extend([
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        harness.run_steps(1);
        for _ in 0..10 {
            at += egui::vec2(4.0, 3.0);
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(at));
            harness.run_steps(1);
        }
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(2);
        let moved = divider_xs(harness.state());
        assert!(
            (moved[0].1 - moved[1].1).abs() < 0.5,
            "still in line: {moved:?}"
        );
        assert!(moved[0].1 - xs[0].1 > 30.0, "moved across: {moved:?}");
        assert!(row_y(harness.state()) - y0 > 20.0, "moved down too");
    }

    #[test]
    fn a_lined_up_divider_segment_moves_alone() {
        struct TestViewer;
        impl egui_dock::TabViewer for TestViewer {
            type Tab = View;
            fn id(&mut self, tab: &mut View) -> egui::Id {
                egui::Id::unique(("grid-test-tab", *tab))
            }
            fn title(&mut self, tab: &mut View) -> egui::WidgetText {
                tab.title().into()
            }
            fn ui(&mut self, _: &mut egui::Ui, _: &mut View) {}
        }
        // Camera over Timeline | Tool Properties over Colour, row
        // dividers lined up.
        let mut layout = DockState::new(vec![View::Camera]);
        let surface = layout.main_surface_mut();
        let [left, right] = surface.split_right(
            egui_dock::NodeIndex::root(),
            0.6,
            vec![View::ToolProperties],
        );
        surface.split_below(left, 0.6, vec![View::Timeline]);
        surface.split_below(right, 0.6, vec![View::Colour]);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(800.0, 500.0))
            .build_ui_state(
                |ui, layout| {
                    DockArea::new(layout)
                        .style(theme::dock_style(ui.style()))
                        .show_inside(ui, &mut TestViewer);
                },
                layout,
            );
        harness.run_steps(3);
        let rect_of = |layout: &DockState<View>, v: View| {
            let path = layout.find_tab(&v).unwrap().node_path();
            layout
                .iter_leaves()
                .find(|(p, _)| *p == path)
                .map(|(_, leaf)| leaf.rect())
                .unwrap()
        };
        let camera = rect_of(harness.state(), View::Camera);
        let timeline = rect_of(harness.state(), View::Timeline);
        let colour = rect_of(harness.state(), View::Colour);
        // The divider segment beside the Timeline.
        let x = (timeline.right() + colour.left()) / 2.0;
        let mut at = egui::pos2(x, timeline.center().y);
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(at));
        harness.run_steps(2);
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(1);
        for _ in 0..10 {
            at.x -= 6.0;
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(at));
            harness.run_steps(1);
        }
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(3);
        let state = harness.state();
        assert!(
            (rect_of(state, View::Camera).right() - camera.right()).abs() < 1.0,
            "the Camera view didn't move"
        );
        assert!(
            rect_of(state, View::Colour).left() < colour.left() - 40.0,
            "Colour grew left"
        );
        assert!(rect_of(state, View::Timeline).right() < timeline.right() - 40.0);
    }

    #[test]
    fn add_tab_moves_existing_views_and_adds_missing_views_here() {
        let mut layout = DockState::new(vec![View::Camera, View::Drawing]);
        layout.main_surface_mut().split_right(
            egui_dock::NodeIndex::root(),
            0.5,
            vec![View::Timeline],
        );
        let target = layout.find_tab(&View::Timeline).unwrap().node_path();
        super::add_tab_to(&mut layout, target, View::Camera);
        super::add_tab_to(&mut layout, target, View::Node);
        assert_eq!(layout.find_tab(&View::Camera).unwrap().node_path(), target);
        assert_eq!(layout.find_tab(&View::Node).unwrap().node_path(), target);
        assert_eq!(
            layout
                .iter_all_tabs()
                .filter(|(_, view)| **view == View::Camera)
                .count(),
            1
        );
        let path = layout.find_tab(&View::Camera).unwrap();
        assert_eq!(layout.remove_tab(path), Some(View::Camera));
        assert!(layout.find_tab(&View::Camera).is_none());
    }

    #[test]
    fn right_click_in_empty_tab_strip_opens_the_add_tab_menu() {
        struct TestViewer;
        impl egui_dock::TabViewer for TestViewer {
            type Tab = View;
            fn id(&mut self, tab: &mut View) -> egui::Id {
                egui::Id::unique(("workspace-test-tab", *tab))
            }
            fn title(&mut self, tab: &mut View) -> egui::WidgetText {
                tab.title().into()
            }
            fn ui(&mut self, _: &mut egui::Ui, _: &mut View) {}
        }
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 360.0))
            .build_ui_state(
                |ui, (layout, pos, open)| {
                    DockArea::new(layout)
                        .style(theme::dock_style(ui.style()))
                        .show_inside(ui, &mut TestViewer);
                    let (_, leaf) = layout.iter_leaves().next().unwrap();
                    *pos = egui::pos2(leaf.rect().right() - 40.0, leaf.rect().top() + 8.0);
                    let _ = super::tab_strip_menu(ui, layout, Workspace::Default, &[]);
                    *open = egui::Popup::is_id_open(
                        ui.ctx(),
                        egui::Id::unique(("add-tab-at-strip", Workspace::Default)),
                    );
                },
                (DockState::new(vec![View::Camera]), egui::Pos2::ZERO, false),
            );
        harness.run_steps(2);
        let pos = harness.state().1;
        for pressed in [true, false] {
            harness.input_mut().events.extend([
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            harness.run_steps(1);
        }
        assert!(harness.state().2);
    }

    #[test]
    fn horizontal_toolbar_docks_at_top_and_bottom() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        assert_eq!(
            ToolDock::nearest(rect, egui::pos2(630.0, 20.0)),
            ToolDock::Top
        );
        assert_eq!(
            ToolDock::nearest(rect, egui::pos2(630.0, 780.0)),
            ToolDock::Bottom
        );
        assert!(ToolDock::Top.horizontal() && ToolDock::Bottom.horizontal());
        assert_eq!(
            ToolDock::nearest(rect, egui::pos2(1240.0, 420.0)),
            ToolDock::Right
        );
    }
}

#[cfg(test)]
mod preferences_tests {
    use super::*;

    /// Preferences opens with its fade at 0, so its window's layer comes
    /// first; once the app behind dims, the window still draws over the
    /// dimming, not under it.
    #[test]
    fn the_preferences_window_stays_above_the_dimmed_app() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("prefs-test");
        let window_fill = egui::Color32::from_rgb(1, 2, 3);
        let pass = |dim: f32| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let ctx = ui.ctx().clone();
                dim_behind(&ctx, id, dim);
                ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, id));
                egui::Window::new("Preferences").id(id).show(&ctx, |ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 0.0, window_fill);
                });
            });
            out.textures_delta.clear();
            out.shapes
        };
        pass(0.0);
        for dim in [0.2, 0.6, 1.0] {
            let shapes = pass(dim);
            let at = |found: &dyn Fn(&egui::epaint::RectShape) -> bool| {
                shapes
                    .iter()
                    .position(|c| matches!(&c.shape, egui::Shape::Rect(r) if found(r)))
            };
            let dimming = egui::Color32::from_black_alpha((90.0 * dim) as u8);
            let scrim = at(&|r| r.fill == dimming).expect("dimmed");
            // A new window fades in, so its colours are not exact yet:
            // find the window's content by its size.
            let window = at(&|r| r.rect.size() == egui::vec2(40.0, 40.0)).expect("window drawn");
            assert!(
                window > scrim,
                "dim {dim}: window at {window}, dimming at {scrim}"
            );
        }
    }
}

#[cfg(test)]
mod tool_order_tests {
    use super::*;

    #[test]
    fn eraser_sits_under_brush_by_default() {
        assert_eq!(DEFAULT_TOOLS[0], Tool::Brush);
        assert_eq!(DEFAULT_TOOLS[1], Tool::Eraser);
        // Every tool the toolbar offers is in the order once.
        for t in Tool::ALL.into_iter().filter(|&t| t != Tool::Pencil) {
            assert_eq!(
                DEFAULT_TOOLS.iter().filter(|&&x| x == t).count(),
                1,
                "{t:?}"
            );
        }
    }

    #[test]
    fn a_saved_order_comes_back_and_new_tools_find_a_place() {
        let mut order = DEFAULT_TOOLS.to_vec();
        move_tool(&mut order, Tool::Zoom, 0);
        let ids: Vec<String> = order
            .iter()
            .map(|&t| tool_action(t).id().to_owned())
            .collect();
        assert_eq!(tool_order_from(&ids), order);
        // An older save without Guides, and an id that no longer exists.
        let old: Vec<String> = ids
            .iter()
            .filter(|id| id.as_str() != "tool.guides")
            .cloned()
            .chain(["tool.gone".to_owned()])
            .collect();
        let back = tool_order_from(&old);
        assert_eq!(back.len(), DEFAULT_TOOLS.len());
        assert!(back.contains(&Tool::Guides));
        assert_eq!(back[0], Tool::Zoom);
    }
}
