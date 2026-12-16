//! Timeline and Xsheet: two views over the same exposure data.
//! Click a cell to go to that frame and select that layer (D8.9).
//! Double-click a layer name to rename it; right-click for layer actions.
//! The amber playhead and frame tag are Symphony's signature (D3.9).

use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use symphony_ui::icons::{self, Icon};
use symphony_ui::{theme, widgets};

use crate::keymap::{self, Action, Profile};
use crate::session::{InsertExposure, Session};
use symphony_core::{
    doc::Bookmark,
    graph::{NodeId, NodeKind},
    id::Id,
};

/// What a drag on the Timeline's tracks does, decided when it starts.
#[derive(Clone, Debug)]
enum CellDrag {
    /// An exposure block, grabbed at frame `grab`: moved, or copied with
    /// Alt.
    Move {
        layer: usize,
        start: u32,
        end: u32,
        grab: u32,
        copy: bool,
    },
    /// The end of an exposure block, to make it longer or shorter.
    Extend { layer: usize, start: u32, end: u32 },
    /// Choosing cells, from a row's slot and a frame.
    Select { slot: usize, frame: u32 },
    /// A key, moved (or copied with Alt) to another frame.
    Key {
        node: NodeId,
        slot: usize,
        from: u32,
        copy: bool,
    },
}

#[derive(Default)]
pub struct TimingState {
    bookmark: Option<(String, bool, Bookmark)>,
    renaming: Option<(usize, String)>,
    menu_row: Option<usize>,
    /// The node a right-click menu is for (a layer's drawing node too).
    menu_node: Option<NodeId>,
    /// The sound clip a right-click menu is for.
    menu_sound: Option<usize>,
    show_unanimated_nodes: bool,
    /// Parameters column: drawing name being typed, per row.
    swap_text: Option<(usize, String)>,
    /// Parameters column drag: row, starting drawing index, pixels dragged.
    swap_drag: Option<(usize, usize, f32)>,
    /// A layer being dragged to a new place in the stack (its row).
    layer_drag: Option<usize>,
    scrubbing: bool,
    /// A Smart Chart being slid along the Timeline: its node, the frame
    /// the press was on, and how far it has moved so far.
    chart_drag: Option<(NodeId, u32, i64)>,
    /// A drag on the drawing cells or on a key (see `CellDrag`).
    cell_drag: Option<CellDrag>,
    /// Cells chosen in the Timeline: the layers and the frames.
    cells: Option<(Vec<usize>, (u32, u32))>,
    /// Layer order last frame (columns), and layers that just arrived or
    /// moved with when, so their row glows briefly.
    last_order: Vec<symphony_core::id::Id>,
    arrived: Vec<(symphony_core::id::Id, f64)>,
    /// Rows folded shut: their children are hidden. Keyed by the row's
    /// node (a layer by its drawing node).
    collapsed: std::collections::HashSet<NodeId>,
    /// The selection last frame, so a newly selected row inside a folded
    /// parent is revealed once, and folding it again sticks.
    last_selected: Option<NodeId>,
    /// Fold (true) or open (false) every row, from the Show menu.
    fold_all: Option<bool>,
}

impl TimingState {
    /// The cells chosen in the Timeline, when more than one frame is
    /// chosen: (layers, first and last frame).
    pub fn chosen_frames(&self) -> Option<(Vec<usize>, (u32, u32))> {
        self.cells.clone().filter(|(_, (a, b))| a != b)
    }

    /// Fold the Timeline row of `node` shut.
    pub fn fold(&mut self, node: NodeId) {
        self.collapsed.insert(node);
    }

    pub fn new_bookmark(&mut self, s: &Session) {
        self.bookmark = Some((
            s.key.clone(),
            false,
            Bookmark {
                id: Id(0),
                name: format!("Frame {}", s.frame),
                start: s.frame,
                end: s.frame,
                colour: None,
                notes: String::new(),
            },
        ));
    }

    pub fn bookmark_window(&mut self, ctx: &egui::Context, s: &mut Session) {
        let Some((scene, existing, bookmark)) = &mut self.bookmark else {
            return;
        };
        if scene != &s.key {
            self.bookmark = None;
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut remove = false;
        let mut cancel = false;
        egui::Window::new(if *existing {
            "Edit bookmark"
        } else {
            "Add bookmark"
        })
        .constrain_to(crate::floating_window_bounds(ctx))
        .id(egui::Id::unique("timeline-bookmark"))
        .default_width(320.)
        .min_width(285.)
        .collapsible(false)
        .open(&mut open)
        .show(ctx, |ui| {
            let name = ui.label("Name");
            ui.text_edit_singleline(&mut bookmark.name)
                .labelled_by(name.id);
            let max = s.length().max(bookmark.end).max(bookmark.start);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut bookmark.start)
                        .range(1..=max)
                        .prefix("Start "),
                )
                .accessible_name("Start frame");
                ui.add(
                    egui::DragValue::new(&mut bookmark.end)
                        .range(bookmark.start..=max)
                        .prefix("End "),
                )
                .accessible_name("End frame");
            });
            let mut custom = bookmark.colour.is_some();
            if widgets::checkbox(ui, &mut custom, "Custom colour").changed() {
                bookmark.colour = custom.then_some([125, 168, 224]);
            }
            if let Some(colour) = &mut bookmark.colour {
                ui.color_edit_button_srgb(colour);
            }
            let notes = ui.label("Notes");
            ui.text_edit_multiline(&mut bookmark.notes)
                .labelled_by(notes.id);
            widgets::dialog_row(ui, |ui| {
                save =
                    widgets::primary_button(ui, "Save bookmark", !bookmark.name.trim().is_empty())
                        .clicked();
                cancel = ui.button("Cancel").clicked();
                if *existing {
                    remove = ui.button("Remove").clicked();
                }
            });
        });
        if save {
            bookmark.name = bookmark.name.trim().to_owned();
            bookmark.end = bookmark.end.max(bookmark.start);
            s.save_bookmark(bookmark.clone());
        } else if remove {
            s.remove_bookmark(bookmark.id);
        }
        if save || remove || cancel || !open {
            self.bookmark = None;
        }
    }
}

fn bookmark_menu(ui: &mut egui::Ui, s: &mut Session, t: &mut TimingState) {
    ui.menu_button("Bookmarks", |ui| {
        if ui.button("Add bookmark here").clicked() {
            t.new_bookmark(s);
            ui.close();
        }
        let length = s.length();
        let previous = s
            .doc
            .bookmarks
            .iter()
            .rev()
            .find(|bookmark| bookmark.start < s.frame)
            .map(|bookmark| bookmark.start);
        let next = s
            .doc
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.start > s.frame && bookmark.start <= length)
            .map(|bookmark| bookmark.start);
        if !s.doc.bookmarks.is_empty() {
            ui.horizontal(|ui| {
                for (label, frame) in [("Previous", previous), ("Next", next)] {
                    if ui
                        .add_enabled(frame.is_some(), egui::Button::new(label))
                        .clicked()
                    {
                        if let Some(frame) = frame {
                            s.frame = frame.max(1);
                        }
                        ui.close();
                    }
                }
            });
            ui.separator();
        }
        egui::ScrollArea::vertical()
            .max_height(244.0)
            .show(ui, |ui| {
                for bookmark in &s.doc.bookmarks {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                bookmark.start <= length,
                                egui::Button::new(&bookmark.name),
                            )
                            .clicked()
                        {
                            s.frame = bookmark.start.max(1);
                            ui.close();
                        }
                        if ui.small_button("Edit…").clicked() {
                            t.bookmark = Some((s.key.clone(), true, bookmark.clone()));
                            ui.close();
                        }
                    });
                }
            });
    });
}

/// Width of the Timeline's Parameters field (the exposed drawing's name).
const PARAM_W: f32 = 48.0;
/// Pixels of drag per drawing when scrubbing the Parameters field.
const PARAM_STEP: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimelineAction {
    SetKey,
    DeleteKey,
    InsertNew,
    Duplicate,
    CopyDrawing,
    PasteDrawing,
    CloneDrawing,
    Extend,
    InsertInbetween,
    RemoveFrame,
    DeleteLayer,
}

impl TimelineAction {
    pub const ALL: [Self; 11] = [
        Self::SetKey,
        Self::DeleteKey,
        Self::InsertNew,
        Self::Duplicate,
        Self::CopyDrawing,
        Self::PasteDrawing,
        Self::CloneDrawing,
        Self::Extend,
        Self::InsertInbetween,
        Self::RemoveFrame,
        Self::DeleteLayer,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::SetKey => "timeline.SetKey",
            Self::DeleteKey => "timeline.DeleteKey",
            Self::InsertNew => "timeline.InsertNew",
            Self::Duplicate => "timeline.Duplicate",
            Self::CopyDrawing => "timeline.CopyDrawing",
            Self::PasteDrawing => "timeline.PasteDrawing",
            Self::CloneDrawing => "timeline.CloneDrawing",
            Self::Extend => "timeline.Extend",
            Self::InsertInbetween => "timeline.InsertInbetween",
            Self::RemoveFrame => "timeline.RemoveFrame",
            Self::DeleteLayer => "timeline.DeleteLayer",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SetKey => "Set Keyframe",
            Self::DeleteKey => "Delete Keyframe",
            Self::InsertNew => "Insert New Drawing Frame",
            Self::Duplicate => "Duplicate Drawing",
            Self::CopyDrawing => "Copy Drawing",
            Self::PasteDrawing => "Paste Drawing",
            Self::CloneDrawing => "Clone Drawing",
            Self::Extend => "Extend Exposure",
            Self::InsertInbetween => "Insert In-between Frame",
            Self::RemoveFrame => "Remove Frame From Scene",
            Self::DeleteLayer => "Delete Layer",
        }
    }

    pub fn keywords(self) -> &'static str {
        match self {
            Self::SetKey => "add create key pose animation timeline",
            Self::DeleteKey => "remove key pose animation timeline",
            Self::InsertNew => "add new frame drawing blank empty cel cell",
            Self::Duplicate => "duplicate frame exposure independent cel",
            Self::CopyDrawing => "copy artwork from frame to clipboard",
            Self::PasteDrawing => "paste independent drawing into current cell",
            Self::CloneDrawing => "clone linked shared drawing exposure frame",
            Self::Extend => "hold extend increase exposure length one frame",
            Self::InsertInbetween => "insert new frame all layers hold timing scene",
            Self::RemoveFrame => {
                "delete remove frame all layers gap empty space close timing scene"
            }
            Self::DeleteLayer => "remove layer timeline",
        }
    }

    pub(crate) fn enabled(self, s: &Session) -> bool {
        match self {
            Self::SetKey => !s.doc.layers.is_empty() || s.selected_node.is_some(),
            Self::DeleteKey => super::node::selected_has_key(s),
            Self::InsertNew => s.can_insert_exposure(),
            Self::CopyDrawing => s.doc.exposed(s.selected, s.frame).is_some(),
            Self::PasteDrawing => s.can_paste_drawing(),
            Self::Duplicate | Self::CloneDrawing | Self::Extend => {
                s.can_insert_exposure() && s.doc.exposed(s.selected, s.frame).is_some()
            }
            Self::InsertInbetween => s.length() < 100_000,
            Self::RemoveFrame => s.length() > 1,
            Self::DeleteLayer => s.layer_count() > 1,
        }
    }

    pub fn run(self, s: &mut Session) {
        match self {
            Self::SetKey => super::node::set_selected_key(s, false),
            Self::DeleteKey => super::node::set_selected_key(s, true),
            Self::InsertNew => s.insert_exposure(InsertExposure::New),
            Self::Duplicate => s.insert_exposure(InsertExposure::Duplicate),
            Self::CopyDrawing => s.copy_exposed_drawing(),
            Self::PasteDrawing => s.paste_drawing(),
            Self::CloneDrawing => s.insert_exposure(InsertExposure::Clone),
            Self::Extend => s.change_exposure(1),
            Self::InsertInbetween => s.insert_inbetweens(1),
            Self::RemoveFrame => s.remove_frames(1),
            Self::DeleteLayer => s.delete_layer(s.selected),
        }
    }

    pub fn menu(self, ui: &mut egui::Ui, s: &mut Session, profile: Profile) {
        let action = if self == Self::Extend {
            Action::IncreaseExposure
        } else {
            Action::Timeline(self)
        };
        let button = egui::Button::new(self.label()).shortcut_text(keymap::label(profile, action));
        if ui.add_enabled(self.enabled(s), button).clicked() {
            self.run(s);
            ui.close();
        }
    }
}

/// Say how making in-betweens went.
pub fn tween_note(s: &mut Session, made: Result<usize, String>) {
    match made {
        Ok(1) => s.note("Motion Assist filled one gap. Check the spacing and adjust the drawings."),
        Ok(n) => s.note(format!(
            "Motion Assist filled {n} gaps. Check the spacing and adjust the drawings."
        )),
        Err(e) => s.note(e),
    }
}

/// What to do with the chosen cells (right-click menu).
fn cells_menu(ui: &mut egui::Ui, s: &mut Session, t: &mut TimingState) {
    let Some((layers, frames)) = t.cells.clone() else {
        return;
    };
    let count = frames.1 - frames.0 + 1;
    let what = if count == 1 && layers.len() == 1 {
        "Cell".to_owned()
    } else {
        format!("{count} Frames")
    };
    if ui
        .button(format!("Clear {what}"))
        .on_hover_text("Delete")
        .clicked()
    {
        s.clear_cells(&layers, frames);
        ui.close();
    }
    if ui
        .button(format!("Remove {what}"))
        .on_hover_text("Shift+Delete: what's after them moves in")
        .clicked()
    {
        s.remove_cells(&layers, frames);
        t.cells = None;
        ui.close();
    }
    ui.menu_button("Motion Assist", |ui| {
        ui.weak("Fills gaps between your drawings.");
        for (step, how) in [(1, "on Ones"), (2, "on Twos"), (3, "on Threes")] {
            if ui.button(how).clicked() {
                let made = s.make_inbetweens_in(&layers, frames, step);
                tween_note(s, made);
                ui.close();
            }
        }
    });
    if count > 1 {
        if ui.button("Hold First Drawing").clicked() {
            s.hold_cells(&layers, frames);
            ui.close();
        }
        if ui.button("Reverse").clicked() {
            s.reverse_cells(&layers, frames);
            ui.close();
        }
    }
}

fn drawing_clipboard_menu(ui: &mut egui::Ui, s: &mut Session, profile: Profile) {
    for action in [
        TimelineAction::CopyDrawing,
        TimelineAction::PasteDrawing,
        TimelineAction::Duplicate,
        TimelineAction::CloneDrawing,
    ] {
        action.menu(ui, s, profile);
    }
}

fn frame_menu(ui: &mut egui::Ui, s: &mut Session, profile: Profile) {
    for action in [
        TimelineAction::InsertNew,
        TimelineAction::Duplicate,
        TimelineAction::CloneDrawing,
        TimelineAction::CopyDrawing,
        TimelineAction::PasteDrawing,
        TimelineAction::Extend,
    ] {
        action.menu(ui, s, profile);
    }
    ui.menu_button("Reuse Existing Drawing", |ui| {
        let drawings = s.element_drawings(s.selected);
        if drawings.is_empty() {
            ui.label("This layer has no drawings yet.");
        }
        egui::ScrollArea::vertical()
            .max_height(280.0)
            .show(ui, |ui| {
                for (id, name) in drawings {
                    if ui
                        .add_enabled(s.can_insert_exposure(), egui::Button::new(name))
                        .clicked()
                    {
                        s.insert_exposure(InsertExposure::Reuse(id));
                        ui.close();
                    }
                }
            });
    });
    ui.separator();
    TimelineAction::InsertInbetween.menu(ui, s, profile);
    TimelineAction::RemoveFrame.menu(ui, s, profile);
    TimelineAction::DeleteKey.menu(ui, s, profile);
    ui.separator();
    if ui
        .button("Clear exposure")
        .on_hover_text("Empty this cell; the drawing stays in the layer's drawings.")
        .clicked()
    {
        s.clear_cell();
        ui.close();
    }
    if ui
        .button("Remove frame")
        .on_hover_text("Take out this cell and pull the rest of the layer one frame earlier.")
        .clicked()
    {
        s.remove_frame();
        ui.close();
    }
}

/// View header: transport, timing fields and layer buttons (D3.2).
/// The Timeline and Xsheet toolbar: one row (D3.22). Play, the frame and
/// its key, the Frames menu, then what the view shows (`show`), and adding
/// or deleting a layer at the right. Scene settings (length, frame rate)
/// live in the Scene menu (D3.19).
pub fn header(
    ui: &mut egui::Ui,
    s: &mut Session,
    profile: Profile,
    show: impl FnOnce(&mut egui::Ui, &mut Session),
) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(theme::CARD_PAD, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let icon = if s.playing { Icon::Pause } else { Icon::Play };
                if icons::button(
                    ui,
                    icon,
                    s.playing,
                    true,
                    &keymap::tooltip(profile, Action::PlayPause),
                )
                .clicked()
                {
                    s.playing = !s.playing;
                }
                ui.spacing_mut().item_spacing.x = 6.0;
                let len = s.length();
                ui.add(
                    egui::DragValue::new(&mut s.frame)
                        .range(1..=len)
                        .prefix("Frame "),
                );
                let keyed = super::node::selected_has_key(s);
                let (icon, action) = if keyed {
                    (Icon::RemoveKeyframe, TimelineAction::DeleteKey)
                } else {
                    (Icon::AddKeyframe, TimelineAction::SetKey)
                };
                let tooltip = keymap::tooltip(profile, Action::Timeline(action));
                if icons::button(ui, icon, keyed, action.enabled(s), &tooltip).clicked() {
                    action.run(s);
                }
                ui.menu_button("Frames", |ui| frame_menu(ui, s, profile));
                show(ui, s);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    // Removing comes last (D3.21).
                    if icons::button(ui, Icon::Trash, false, s.layer_count() > 1, "Delete layer")
                        .clicked()
                    {
                        s.delete_layer(s.selected);
                    }
                    if icons::button(
                        ui,
                        Icon::Plus,
                        false,
                        true,
                        &keymap::tooltip(profile, Action::AddLayer),
                    )
                    .clicked()
                    {
                        s.add_layer();
                    }
                });
            });
        });
}

/// Keyframe: amber diamond (amber = time, plus a shape, D4.5).
fn key_diamond(painter: &egui::Painter, c: Pos2, r: f32) {
    let pts = vec![
        c + Vec2::new(0.0, -r),
        c + Vec2::new(r, 0.0),
        c + Vec2::new(0.0, r),
        c + Vec2::new(-r, 0.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts,
        theme::ACCENT_TIME,
        Stroke::new(1.0, theme::BG_PANEL),
    ));
}

/// The amber frame tag on a ruler (D3.9).
fn frame_tag(painter: &egui::Painter, centre: Pos2, frame: u32) {
    let text = frame.to_string();
    let w = 10.0 + 7.0 * text.len() as f32;
    let r = Rect::from_center_size(centre, Vec2::new(w, 16.0));
    painter.rect_filled(r, theme::RADIUS_CONTROL as f32, theme::ACCENT_TIME);
    painter.text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        theme::numbers(),
        theme::BG_BASE,
    );
}

/// The Timeline ruler's beats for a frame rate: [small step, half second,
/// second], in frames. 24 fps: 6, 12, 24; 30 fps: 5, 15, 30; 25 fps: 5,
/// 25 (no whole half), 25; 12 fps: 3, 6, 12.
fn ruler_steps(fps: f32) -> [u32; 3] {
    let second = (fps.round() as u32).max(1);
    let half = if second.is_multiple_of(2) {
        second / 2
    } else {
        second
    };
    let small = [4, 6, 5, 3, 2]
        .into_iter()
        .find(|d| second.is_multiple_of(*d) && second / d >= 3)
        .map_or(half, |d| second / d);
    [small.max(1), half.max(1), second]
}

/// Indent per level of the node hierarchy, in the Timeline's name column.
const INDENT: f32 = 12.0;

/// One Timeline row: a layer, a node track (index into the shown node
/// tracks) or a sound clip.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Slot {
    Layer(usize),
    Node(usize),
    Sound(usize),
}

fn kind_of(s: &Session, id: NodeId) -> Option<&NodeKind> {
    s.doc.graph.node(id).map(|n| &n.kind)
}

// Index only image inputs. A matte connection must not move the effect
// under the drawing supplying its mask.
type EffectBranches = std::collections::HashMap<NodeId, Vec<NodeId>>;
fn effect_branches(s: &Session) -> EffectBranches {
    let mut branches = EffectBranches::new();
    for link in s.doc.graph.links() {
        if link.port == 0 && matches!(kind_of(s, link.to), Some(NodeKind::Effect(_))) {
            branches.entry(link.from).or_default().push(link.to);
        }
    }
    for list in branches.values_mut() {
        list.sort_unstable();
    }
    branches
}

/// The pegs above a layer's drawing (outermost first) and the effects
/// after it, in order.
fn layer_chain(s: &Session, layer: usize, branches: &EffectBranches) -> (Vec<NodeId>, Vec<NodeId>) {
    let graph = &s.doc.graph;
    let node = s.doc.layers[layer].node;
    let mut pegs = Vec::new();
    let mut cur = node;
    while let Some(up) = graph.input(cur, 0) {
        if matches!(
            kind_of(s, up),
            Some(
                NodeKind::Peg(_)
                    | NodeKind::MeshWarp(_)
                    | NodeKind::Skeleton(_)
                    | NodeKind::Bone(_)
            )
        ) && !pegs.contains(&up)
        {
            pegs.push(up);
            cur = up;
        } else {
            break;
        }
    }
    pegs.reverse();
    let mut effects = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if !seen.insert(current) {
            continue;
        }
        if current != node {
            effects.push(current);
        }
        if let Some(children) = branches.get(&current) {
            stack.extend(children.iter().rev());
        }
    }
    (pegs, effects)
}

/// Nodes that are part of some layer's hierarchy.
fn attached_nodes(s: &Session) -> std::collections::HashSet<NodeId> {
    let branches = effect_branches(s);
    (0..s.layer_count())
        .flat_map(|i| {
            let (pegs, effects) = layer_chain(s, i, &branches);
            pegs.into_iter().chain(effects)
        })
        .collect()
}

/// One row of the Timeline's hierarchy.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    pub(super) slot: Slot,
    pub(super) depth: usize,
    /// The node the row stands for (a layer's drawing node), for folding.
    pub(super) key: Option<NodeId>,
    /// The row it hangs under, as an index into the rows.
    pub(super) parent: Option<usize>,
    pub(super) has_children: bool,
}

/// Timeline rows following the node connections, as Harmony's Timeline
/// does: each peg holds the pegs and layers connected under it, and a
/// layer holds the effects after it. Layers sharing a peg sit together
/// under it. Then sound, then the remaining nodes.
pub(super) fn hierarchy_rows(s: &Session, tracks: &[NodeId], sounds: usize) -> Vec<Row> {
    struct Branch {
        slot: Slot,
        key: NodeId,
        children: Vec<usize>,
    }
    let index = |id: NodeId| tracks.iter().position(|&x| x == id);
    let mut tree: Vec<Branch> = Vec::new();
    let mut roots = Vec::new();
    let mut branch_of: std::collections::HashMap<NodeId, usize> = Default::default();
    let attach =
        |tree: &mut Vec<Branch>, roots: &mut Vec<usize>, parent: Option<usize>, b: Branch| {
            tree.push(b);
            let at = tree.len() - 1;
            match parent {
                Some(p) => tree[p].children.push(at),
                None => roots.push(at),
            }
            at
        };
    let branches = effect_branches(s);
    // Keep simple chains flat. At a fork, give each arm a collapsible
    // head so its downstream effects stay visibly separate from siblings.
    let mut effect_parent = std::collections::HashMap::new();
    for i in 0..s.layer_count() {
        let (pegs, effects) = layer_chain(s, i, &branches);
        let mut parent = None;
        for peg in pegs {
            let Some(j) = index(peg) else { continue };
            let at = match branch_of.get(&peg) {
                Some(&at) => at,
                None => {
                    let at = attach(
                        &mut tree,
                        &mut roots,
                        parent,
                        Branch {
                            slot: Slot::Node(j),
                            key: peg,
                            children: Vec::new(),
                        },
                    );
                    branch_of.insert(peg, at);
                    at
                }
            };
            parent = Some(at);
        }
        let layer = attach(
            &mut tree,
            &mut roots,
            parent,
            Branch {
                slot: Slot::Layer(i),
                key: s.doc.layers[i].node,
                children: Vec::new(),
            },
        );
        let drawing = s.doc.layers[i].node;
        if let Some(first) = branches.get(&drawing) {
            for &fx in first {
                effect_parent.insert(fx, (layer, first.len() > 1));
            }
        }
        for fx in effects {
            if let (Some(j), false) = (index(fx), branch_of.contains_key(&fx)) {
                let (owner, arm) = effect_parent.get(&fx).copied().unwrap_or((layer, false));
                let at = attach(
                    &mut tree,
                    &mut roots,
                    Some(owner),
                    Branch {
                        slot: Slot::Node(j),
                        key: fx,
                        children: Vec::new(),
                    },
                );
                branch_of.insert(fx, at);
                if let Some(children) = branches.get(&fx) {
                    let fork = children.len() > 1;
                    for &child in children {
                        effect_parent.insert(child, (if arm || fork { at } else { owner }, fork));
                    }
                }
            }
        }
    }
    // Depth first, in the order things first appear in the layer stack.
    fn walk(tree: &[Branch], at: usize, depth: usize, parent: Option<usize>, out: &mut Vec<Row>) {
        let b = &tree[at];
        out.push(Row {
            slot: b.slot,
            depth,
            key: Some(b.key),
            parent,
            has_children: !b.children.is_empty(),
        });
        let me = out.len() - 1;
        for &child in &b.children {
            walk(tree, child, depth + 1, Some(me), out);
        }
    }
    let mut out = Vec::new();
    for &root in &roots {
        walk(&tree, root, 0, None, &mut out);
    }
    let loose = |slot| Row {
        slot,
        depth: 0,
        key: None,
        parent: None,
        has_children: false,
    };
    out.extend((0..sounds).map(|k| loose(Slot::Sound(k))));
    for (j, id) in tracks.iter().enumerate() {
        if !branch_of.contains_key(id) {
            out.push(Row {
                key: Some(*id),
                ..loose(Slot::Node(j))
            });
        }
    }
    out
}

/// The row a hidden row shows under: its nearest ancestor that's shown
/// (None when the row itself is shown).
fn folded_into(
    rows: &[Row],
    collapsed: &std::collections::HashSet<NodeId>,
    at: usize,
) -> Option<usize> {
    let mut shown_at = None;
    let mut cur = rows[at].parent;
    while let Some(p) = cur {
        if rows[p].key.is_some_and(|k| collapsed.contains(&k)) {
            shown_at = Some(p);
        }
        cur = rows[p].parent;
    }
    // The outermost folded ancestor is the one on screen.
    shown_at
}

/// Every row under `at`, at any depth.
fn descendants(rows: &[Row], at: usize) -> Vec<usize> {
    (at + 1..rows.len())
        .take_while(|&r| rows[r].depth > rows[at].depth && rows[r].key.is_some())
        .collect()
}

/// Fold or unfold a row; with `all`, its rows inside too.
fn set_folded(t: &mut TimingState, rows: &[Row], at: usize, fold: bool, all: bool) {
    let mut targets = vec![at];
    if all {
        targets.extend(
            descendants(rows, at)
                .into_iter()
                .filter(|&r| rows[r].has_children),
        );
    }
    for r in targets {
        if let Some(key) = rows[r].key {
            if fold {
                t.collapsed.insert(key);
            } else {
                t.collapsed.remove(&key);
            }
        }
    }
}

/// Right-click items for a row that has rows under it.
fn fold_menu(ui: &mut egui::Ui, t: &mut TimingState, rows: &[Row], at: usize) {
    if !rows[at].has_children {
        return;
    }
    let folded = rows[at].key.is_some_and(|k| t.collapsed.contains(&k));
    if ui
        .button(if folded { "Expand" } else { "Collapse" })
        .clicked()
    {
        set_folded(t, rows, at, !folded, false);
        ui.close();
    }
    if ui.button("Expand all inside").clicked() {
        set_folded(t, rows, at, false, true);
        ui.close();
    }
    if ui.button("Collapse all inside").clicked() {
        set_folded(t, rows, at, true, true);
        ui.close();
    }
    ui.separator();
}

/// "Add node" from a Timeline row: the new node goes in the nearest place
/// in the hierarchy that fits (a peg above, an effect after), so the
/// Timeline can work like a layer stack or like nodes.
fn add_node_menu(ui: &mut egui::Ui, s: &mut Session, target: NodeId) {
    ui.menu_button("Add node", |ui| {
        if ui.button("Drawing layer").clicked() {
            s.add_layer();
            ui.close();
        }
        ui.separator();
        let filter = |k: &NodeKind| {
            matches!(
                k,
                NodeKind::Effect(symphony_core::graph::Effect::Filter { .. })
            )
        };
        for kind in super::node::addable_nodes().filter(|k| !filter(k)) {
            if ui.button(super::node::kind_label(&kind)).clicked() {
                super::node::insert_near(s, target, kind);
                ui.close();
            }
        }
        // Filters by their Node Library heading: one long menu is hard to
        // scan.
        for group in symphony_core::filter::Filter::GROUPS {
            ui.menu_button(group, |ui| {
                for kind in super::node::addable_nodes().filter(|k| match k {
                    NodeKind::Effect(symphony_core::graph::Effect::Filter { filter, .. }) => {
                        filter.group() == group
                    }
                    _ => false,
                }) {
                    if ui.button(super::node::kind_label(&kind)).clicked() {
                        super::node::insert_near(s, target, kind);
                        ui.close();
                    }
                }
            });
        }
    });
}

fn sound_menu(ui: &mut egui::Ui, s: &mut Session, k: usize) {
    let muted = s.doc.sounds.get(k).is_some_and(|c| c.muted);
    if ui
        .button(if muted { "Unmute sound" } else { "Mute sound" })
        .clicked()
    {
        s.toggle_sound_mute(k);
        ui.close();
    }
    ui.separator();
    if ui.button("Delete sound").clicked() {
        s.delete_sound(k);
        ui.close();
    }
}

fn layer_menu(ui: &mut egui::Ui, s: &mut Session, t: &mut TimingState, row: usize) {
    if ui.button("Rename layer").clicked() {
        t.renaming = Some((row, s.layer_name(row).to_owned()));
        ui.close();
    }
    let vis = if s.layer_visible(row) {
        "Hide layer"
    } else {
        "Show layer"
    };
    if ui.button(vis).clicked() {
        s.toggle_visible(row);
        ui.close();
    }
    ui.separator();
    if ui
        .add_enabled(s.layer_count() > 1, egui::Button::new("Delete layer"))
        .clicked()
    {
        s.delete_layer(row);
        ui.close();
    }
}

/// Inline rename field over a layer name. Enter or clicking away keeps it,
/// Escape cancels (D8.6).
/// Harmony's Timeline Parameters column for a drawing layer: the drawing
/// exposed at the current frame. Drag sideways to cycle through the
/// layer's drawings, or double-click to type a drawing's name.
fn parameters_field(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    s: &mut Session,
    t: &mut TimingState,
    row: usize,
    rect: Rect,
) {
    let frame = s.frame;
    if let Some((_, text)) = t.swap_text.as_mut().filter(|(r, _)| *r == row) {
        let resp = ui.put(rect, egui::TextEdit::singleline(text).font(theme::dense()));
        resp.request_focus();
        let (enter, esc) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if esc {
            t.swap_text = None;
        } else if enter || resp.lost_focus() {
            let wanted = text.trim().to_lowercase();
            t.swap_text = None;
            let found = s
                .element_drawings(row)
                .into_iter()
                .find(|(_, n)| n.to_lowercase() == wanted);
            match found {
                Some((id, _)) => {
                    s.swap_drawing(row, frame, id);
                    s.end_gesture();
                }
                None if !wanted.is_empty() => {
                    s.notice = Some(format!("This layer has no drawing called {wanted}"));
                }
                None => {}
            }
        }
        return;
    }
    let exposed = s.doc.exposed(row, frame);
    let name = exposed
        .and_then(|d| s.doc.drawings.get(&d))
        .map(|d| d.name.clone());
    painter.rect_filled(rect, theme::RADIUS_CONTROL as f32, theme::BG_INPUT);
    widgets::fitted_text(
        ui,
        painter,
        rect.center(),
        Align2::CENTER_CENTER,
        name.as_deref().unwrap_or(""),
        theme::dense(),
        theme::TEXT_PRIMARY,
        rect.width() - 6.0,
    );
    if exposed.is_none() {
        return;
    }
    let resp = ui
        .interact(
            rect,
            ui.scope_id().with(("swap", row)),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text(
            "Drawing at this frame. Drag sideways to swap it, or double-click to type a name.",
        );
    if resp.drag_started() || resp.clicked() {
        s.select_graph_node(s.doc.layers[row].node, false);
    }
    if resp.double_clicked() {
        t.swap_text = Some((row, name.unwrap_or_default()));
        return;
    }
    let list = s.element_drawings(row);
    if resp.drag_started() {
        let start = list
            .iter()
            .position(|(id, _)| Some(*id) == exposed)
            .unwrap_or(0);
        t.swap_drag = Some((row, start, 0.0));
    }
    if resp.dragged() {
        if let Some((_, start, moved)) = t.swap_drag.as_mut().filter(|(r, ..)| *r == row) {
            *moved += resp.drag_delta().x;
            let steps = (*moved / PARAM_STEP).round() as isize;
            let i = start
                .saturating_add_signed(steps)
                .min(list.len().saturating_sub(1));
            if let Some((id, _)) = list.get(i) {
                s.swap_drawing(row, frame, *id);
            }
        }
    }
    if resp.drag_stopped() {
        t.swap_drag = None;
        s.end_gesture();
    }
}

fn rename_field(ui: &mut egui::Ui, s: &mut Session, t: &mut TimingState, rect: Rect) {
    let Some((row, text)) = t.renaming.as_mut() else {
        return;
    };
    let row = *row;
    let resp = ui.put(rect, egui::TextEdit::singleline(text).font(theme::body()));
    resp.request_focus();
    let (enter, esc) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if esc {
        t.renaming = None;
    } else if enter || resp.lost_focus() {
        let name = text.clone();
        t.renaming = None;
        s.rename_layer(row, &name);
    }
}

fn reveal_track(ui: &egui::Ui, row: Rect, reveal: bool) {
    let visible = ui.clip_rect();
    if reveal && (row.top() < visible.top() || row.bottom() > visible.bottom()) {
        let x = visible.center().x;
        ui.scroll_to_rect(
            Rect::from_min_max(Pos2::new(x, row.top()), Pos2::new(x, row.bottom())),
            None,
        );
    }
}

pub fn timeline(ui: &mut egui::Ui, s: &mut Session, t: &mut TimingState, profile: Profile) {
    const HEAD: f32 = 176.0;
    const RULER: f32 = 28.0;
    let cw = theme::FRAME_CELL;
    let rh = theme::ROW;
    let rows = s.layer_count();
    let len = s.length();
    let reveal = s.reveal_node_track.take();
    let visible_node = super::node::selected_node(s);
    let mut node_tracks = Vec::new();
    let mut has_unanimated_nodes = false;
    for (id, node) in s.doc.graph.nodes() {
        use symphony_core::graph::NodeKind;
        if matches!(node.kind, NodeKind::Drawing { .. }) {
            continue;
        }
        let mut frames = std::collections::BTreeSet::new();
        frames.extend(
            s.doc
                .graph
                .keys(id)
                .into_iter()
                .flat_map(|keys| keys.keys().copied()),
        );
        match &node.kind {
            NodeKind::Peg(peg) | NodeKind::Skeleton(peg) => {
                for value in [&peg.x, &peg.y, &peg.z, &peg.rotation]
                    .into_iter()
                    .chain(peg.scale_x.iter())
                    .chain(peg.scale_y.iter())
                    .chain(peg.tilt.iter().flat_map(|angles| angles.iter()))
                {
                    frames.extend(value.keys().iter().map(|key| key.frame));
                }
            }
            NodeKind::Bone(bone) => {
                for value in bone.values() {
                    frames.extend(value.keys().iter().map(|key| key.frame));
                }
            }
            NodeKind::MeshWarp(warp) => {
                for value in [&warp.x, &warp.y, &warp.width, &warp.height]
                    .into_iter()
                    .chain(warp.points.iter().flatten())
                {
                    frames.extend(value.keys().iter().map(|key| key.frame));
                }
            }
            NodeKind::Chart(chart) => frames.extend(chart.key_frames()),
            NodeKind::Code(code) => frames.extend(code.key_frames()),
            NodeKind::Display => {
                let motion = &s.doc.camera_motion;
                for value in [&s.doc.camera_fov, &motion.x, &motion.y, &motion.dolly] {
                    frames.extend(value.keys().iter().map(|key| key.frame));
                }
            }
            _ => {}
        }
        has_unanimated_nodes |= frames.is_empty();
        node_tracks.push((id, super::node::node_name(node), frames));
    }
    // Pegs and effects that belong to a layer always show: they're part
    // of the layer's hierarchy. The filter is for loose nodes.
    let attached = attached_nodes(s);
    node_tracks.retain(|(id, _, frames)| {
        t.show_unanimated_nodes
            || !frames.is_empty()
            || Some(*id) == visible_node
            || attached.contains(id)
    });
    // Own labels because timeline interactions can mutate the document.
    let node_tracks: Vec<_> = node_tracks
        .into_iter()
        .map(|(id, name, frames)| (id, name.to_owned(), frames))
        .collect();
    // One toolbar row: what the Timeline shows sits beside Frames.
    header(ui, s, profile, |ui, s| {
        bookmark_menu(ui, s, t);
        ui.menu_button("Show", |ui| {
            ui.add_enabled(
                has_unanimated_nodes,
                egui::Checkbox::new(&mut t.show_unanimated_nodes, "All node tracks"),
            )
            .on_hover_text("Animated nodes and the selected node are always shown.");
            ui.separator();
            if ui.button("Expand all rows").clicked() {
                t.fold_all = Some(false);
                ui.close();
            }
            if ui.button("Collapse all rows").clicked() {
                t.fold_all = Some(true);
                ui.close();
            }
        });
    });
    let sound_rows = s.doc.sounds.len();
    // Where each row goes, following the node hierarchy; rows inside a
    // folded parent are hidden and count as being on that parent's row.
    let track_ids: Vec<NodeId> = node_tracks.iter().map(|(id, _, _)| *id).collect();
    let tree = hierarchy_rows(s, &track_ids, sound_rows);
    match t.fold_all.take() {
        Some(true) => t
            .collapsed
            .extend(tree.iter().filter(|r| r.has_children).filter_map(|r| r.key)),
        Some(false) => t.collapsed.clear(),
        None => {}
    }
    // A row selected elsewhere (Camera, Node view) inside a folded parent
    // is revealed once, when it becomes selected.
    if visible_node != t.last_selected {
        t.last_selected = visible_node;
        if let Some(at) = tree
            .iter()
            .position(|r| r.key.is_some() && r.key == visible_node)
        {
            let mut cur = tree[at].parent;
            while let Some(p) = cur {
                if let Some(k) = tree[p].key {
                    t.collapsed.remove(&k);
                }
                cur = tree[p].parent;
            }
        }
    }
    let folded: Vec<Option<usize>> = (0..tree.len())
        .map(|at| folded_into(&tree, &t.collapsed, at))
        .collect();
    let layout: Vec<Row> = tree
        .iter()
        .zip(&folded)
        .filter(|(_, f)| f.is_none())
        .map(|(r, _)| *r)
        .collect();
    let shown_slot = |at: usize| -> usize {
        let on = folded[at].unwrap_or(at);
        tree[..on]
            .iter()
            .zip(&folded)
            .filter(|(_, f)| f.is_none())
            .count()
    };
    let track_count = layout.len();
    let mut layer_slot = vec![0usize; rows];
    let mut layer_depth = vec![0usize; rows];
    let mut layer_hidden = vec![false; rows];
    let mut node_slot = vec![usize::MAX; node_tracks.len()];
    let mut node_depth = vec![0usize; node_tracks.len()];
    let mut node_hidden = vec![false; node_tracks.len()];
    let mut sound_slot = vec![0usize; sound_rows];
    // Folded rows' keys, shown faintly on the row they're folded into.
    let mut folded_keys: Vec<(usize, std::collections::BTreeSet<u32>)> = Vec::new();
    for (at, row) in tree.iter().enumerate() {
        let slot = shown_slot(at);
        let hidden = folded[at].is_some();
        match row.slot {
            Slot::Layer(i) => {
                layer_slot[i] = slot;
                layer_depth[i] = row.depth;
                layer_hidden[i] = hidden;
            }
            Slot::Node(j) => {
                if !hidden {
                    node_slot[j] = slot;
                }
                node_depth[j] = row.depth;
                node_hidden[j] = hidden;
                if hidden {
                    match folded_keys.iter_mut().find(|(s, _)| *s == slot) {
                        Some((_, keys)) => keys.extend(node_tracks[j].2.iter().copied()),
                        None => folded_keys.push((slot, node_tracks[j].2.clone())),
                    }
                }
            }
            Slot::Sound(k) => sound_slot[k] = slot,
        }
    }
    let width = HEAD + len as f32 * cw + 16.0;
    // Bookmarks live in the ruler itself: no row of their own.
    let header_height = RULER;

    let out = egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, scroll_viewport| {
            let size = Vec2::new(
                width.max(ui.available_width()),
                (header_height + track_count as f32 * rh + 8.0).max(ui.available_height()),
            );
            let (resp, viewport_painter) = ui.allocate_painter(size, Sense::click_and_drag());
            let o = resp.rect.min;
            let frame_x = |f: u32| o.x + HEAD + (f - 1) as f32 * cw;
            let rows_bottom = o.y + header_height + track_count as f32 * rh;
            // The ruler shares the tracks' horizontal scroll origin.
            let viewport = ui.clip_rect();
            let ruler_top = o.y + scroll_viewport.top().max(0.0);
            let ruler_bottom = ruler_top + RULER;
            let ruler = viewport_painter.with_clip_rect(Rect::from_min_max(
                Pos2::new(viewport.left(), ruler_top),
                Pos2::new(viewport.right(), ruler_bottom),
            ));
            // Each bookmark tints its frames in the ruler, with a bar at its
            // start and its name in a tag over the frame numbers there.
            let mut marks: Vec<(&Bookmark, Rect, egui::Color32)> = Vec::new();
            let mut shown: Vec<&Bookmark> =
                s.doc.bookmarks.iter().filter(|b| b.start <= len).collect();
            shown.sort_by_key(|b| b.start);
            for (k, bookmark) in shown.iter().enumerate() {
                let colour = bookmark.colour.map_or(theme::ACCENT_SELECT, |[r, g, b]| {
                    egui::Color32::from_rgb(r, g, b)
                });
                let x = frame_x(bookmark.start.max(1));
                let end = frame_x(bookmark.end.min(len).max(bookmark.start)) + cw;
                ruler.rect_filled(
                    Rect::from_min_max(Pos2::new(x, ruler_top), Pos2::new(end, ruler_bottom)),
                    0.0,
                    colour.gamma_multiply(0.14),
                );
                ruler.rect_filled(
                    Rect::from_min_max(Pos2::new(x, ruler_top), Pos2::new(x + 2.0, ruler_bottom)),
                    0.0,
                    colour,
                );
                // The tag runs to the next bookmark at most.
                let room = shown
                    .get(k + 1)
                    .map_or(viewport.right(), |next| frame_x(next.start.max(1)))
                    - x
                    - 4.0;
                let text = ui.painter().layout_no_wrap(
                    bookmark.name.clone(),
                    theme::dense(),
                    theme::TEXT_PRIMARY,
                );
                let width = (text.size().x + 10.0).min(room);
                if width >= 14.0 {
                    let tag = Rect::from_min_size(
                        Pos2::new(x + 2.0, ruler_top + 2.0),
                        Vec2::new(width, 15.0),
                    );
                    marks.push((bookmark, tag, colour));
                }
            }
            let under_tag = |x: f32| {
                marks
                    .iter()
                    .any(|(_, tag, _)| x > tag.left() - 10.0 && x < tag.right() + 10.0)
            };
            let track_clip = Rect::from_min_max(
                Pos2::new(viewport.left(), ruler_bottom.min(viewport.bottom())),
                viewport.max,
            );
            ui.set_clip_rect(track_clip);
            let painter = viewport_painter.with_clip_rect(track_clip);

            // Beats follow the frame rate: the second, its half and a
            // small step (24 fps: 24, 12, 6; 30 fps: 30, 15, 5). Lines and
            // numbers sit on the frame's centre, like the playhead.
            let [small, half, second] = ruler_steps(s.doc.settings.fps);
            // Number every small step if there's room, else every half.
            let label_step = if small as f32 * cw >= 22.0 {
                small
            } else {
                half
            };
            for f in 1..=len {
                let x = frame_x(f) + cw / 2.0;
                let level = if f % second == 0 {
                    3
                } else if f % half == 0 {
                    2
                } else if f % small == 0 {
                    1
                } else {
                    0
                };
                if level > 0 {
                    let alpha = [0.0, 0.35, 0.6, 1.0][level];
                    painter.line_segment(
                        [Pos2::new(x, o.y + header_height), Pos2::new(x, rows_bottom)],
                        Stroke::new(1.0, theme::LINE_STRONG.gamma_multiply(alpha)),
                    );
                }
                let top = match level {
                    0 => 22.0,
                    1 => 18.0,
                    _ => 15.0,
                };
                ruler.line_segment(
                    [
                        Pos2::new(x, ruler_top + top),
                        Pos2::new(x, ruler_bottom - 2.0),
                    ],
                    Stroke::new(1.0, theme::LINE_STRONG),
                );
                if (f == 1 || f % label_step == 0) && !under_tag(x) {
                    ruler.text(
                        Pos2::new(x, ruler_top + 4.0),
                        Align2::CENTER_TOP,
                        f.to_string(),
                        theme::numbers(),
                        if level == 3 {
                            theme::TEXT_PRIMARY
                        } else {
                            theme::TEXT_SECONDARY
                        },
                    );
                }
            }

            let mut jump = None;
            for (bookmark, tag, colour) in &marks {
                let clipped = tag.intersect(ruler.clip_rect());
                if !clipped.is_positive() {
                    continue;
                }
                ruler.rect_filled(*tag, theme::RADIUS_CONTROL, theme::BG_RAISED);
                ruler.rect_filled(*tag, theme::RADIUS_CONTROL, colour.gamma_multiply(0.3));
                widgets::fitted_text(
                    ui,
                    &ruler,
                    tag.left_center() + Vec2::new(5.0, 0.0),
                    Align2::LEFT_CENTER,
                    &bookmark.name,
                    theme::dense(),
                    theme::TEXT_PRIMARY,
                    tag.width() - 8.0,
                );
                let response = ui.interact(
                    clipped,
                    resp.id.with(("bookmark", bookmark.id)),
                    Sense::click(),
                );
                if response.clicked() {
                    jump = Some(bookmark.start.max(1));
                }
                if response.double_clicked() {
                    t.bookmark = Some((s.key.clone(), true, (*bookmark).clone()));
                }
                let response = response.on_hover_text(if bookmark.notes.is_empty() {
                    "Click to go there, double-click to edit."
                } else {
                    bookmark.notes.as_str()
                });
                let _ = response;
            }
            if let Some(frame) = jump {
                s.frame = frame;
            }

            // A folded row's triangle points right, an open one down.
            let fold_mark = |painter: &egui::Painter, at: Pos2, open: bool| {
                let r = 3.5;
                let pts = if open {
                    vec![
                        Pos2::new(at.x - r, at.y - r * 0.6),
                        Pos2::new(at.x + r, at.y - r * 0.6),
                        Pos2::new(at.x, at.y + r * 0.8),
                    ]
                } else {
                    vec![
                        Pos2::new(at.x - r * 0.6, at.y - r),
                        Pos2::new(at.x + r * 0.8, at.y),
                        Pos2::new(at.x - r * 0.6, at.y + r),
                    ]
                };
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    theme::TEXT_SECONDARY,
                    Stroke::NONE,
                ));
            };
            for row in &layout {
                if !row.has_children {
                    continue;
                }
                let Some(key) = row.key else { continue };
                let slot = match row.slot {
                    Slot::Layer(i) => layer_slot[i],
                    Slot::Node(j) => node_slot[j],
                    Slot::Sound(_) => continue,
                };
                let y = o.y + header_height + slot as f32 * rh;
                let x = o.x + 9.0 + row.depth as f32 * INDENT;
                fold_mark(
                    &painter,
                    Pos2::new(x, y + rh / 2.0),
                    !t.collapsed.contains(&key),
                );
            }
            // What's folded away still shows when it's keyed: faint marks
            // on the row it's folded into.
            for (slot, keys) in &folded_keys {
                let y = o.y + header_height + *slot as f32 * rh + rh / 2.0;
                for f in keys.iter().copied().filter(|f| (1..=len).contains(f)) {
                    painter.circle_filled(
                        Pos2::new(frame_x(f) + cw / 2.0, y + rh * 0.3),
                        1.8,
                        theme::TEXT_SECONDARY.gamma_multiply(0.7),
                    );
                }
            }
            for i in 0..rows {
                if layer_hidden[i] {
                    continue;
                }
                let y = o.y + header_height + layer_slot[i] as f32 * rh;
                let indent = layer_depth[i] as f32 * INDENT;
                let node = s.doc.layers[i].node;
                let sel = visible_node == Some(node);
                let visible = s.layer_visible(i);
                let row = Rect::from_min_size(
                    Pos2::new(o.x + 4.0, y + 1.0),
                    Vec2::new(width - 8.0, rh - 2.0),
                );
                reveal_track(ui, row, reveal == Some(node));
                if sel {
                    painter.rect_filled(row, theme::RADIUS_CONTROL as f32, theme::BG_RAISED);
                    let edge = Rect::from_min_size(row.min, Vec2::new(3.0, row.height()));
                    painter.rect_filled(
                        edge,
                        CornerRadius {
                            nw: 2,
                            sw: 2,
                            ne: 0,
                            se: 0,
                        },
                        theme::ACCENT_SELECT,
                    );
                }
                let eye = if visible { Icon::Eye } else { Icon::EyeOff };
                let eye_rect = Rect::from_center_size(
                    Pos2::new(o.x + 22.0 + indent, y + rh / 2.0),
                    Vec2::splat(16.0),
                );
                icons::paint(
                    &painter,
                    eye_rect,
                    eye,
                    if visible {
                        theme::TEXT_SECONDARY
                    } else {
                        theme::TEXT_DISABLED
                    },
                );
                if !matches!(t.renaming, Some((r, _)) if r == i) {
                    let name_col = if visible {
                        theme::TEXT_PRIMARY
                    } else {
                        theme::TEXT_SECONDARY
                    };
                    widgets::fitted_text(
                        ui,
                        &painter,
                        Pos2::new(o.x + 40.0 + indent, y + rh / 2.0),
                        Align2::LEFT_CENTER,
                        s.layer_name(i),
                        theme::body(),
                        name_col,
                        HEAD - 56.0 - PARAM_W - indent,
                    );
                }
                parameters_field(
                    ui,
                    &painter,
                    s,
                    t,
                    i,
                    Rect::from_min_size(
                        Pos2::new(o.x + HEAD - PARAM_W - 6.0, y + 4.0),
                        Vec2::new(PARAM_W, rh - 8.0),
                    ),
                );

                if let Some(col) = s.doc.column(i) {
                    let mut f = 1;
                    while f <= len {
                        let Some(d) = col.get(f) else {
                            f += 1;
                            continue;
                        };
                        let start = f;
                        while f <= len && col.get(f) == Some(d) {
                            f += 1;
                        }
                        let block = Rect::from_min_max(
                            Pos2::new(frame_x(start) + 1.0, y + 5.0),
                            Pos2::new(frame_x(f) - 1.0, y + rh - 5.0),
                        );
                        let fill = if sel {
                            theme::LINE_STRONG
                        } else {
                            theme::BG_HOVER
                        };
                        painter.rect_filled(block, theme::RADIUS_CONTROL as f32, fill);
                        let name = s
                            .doc
                            .drawings
                            .get(&d)
                            .map(|d| d.name.as_str())
                            .unwrap_or("?");
                        // The drawing name must stay readable: step it past the
                        // playhead and any keyframe diamond it would sit under.
                        let text_w = 7.0 * name.len() as f32;
                        let mut obstacles: Vec<f32> = (start..f)
                            .filter(|fr| s.doc.graph.has_key(node, *fr) || *fr == s.frame)
                            .map(|fr| frame_x(fr) + cw / 2.0)
                            .collect();
                        obstacles.sort_by(f32::total_cmp);
                        let mut x = block.left() + 5.0;
                        for ob in obstacles {
                            if ob + 6.0 > x - 2.0 && ob - 6.0 < x + text_w {
                                x = ob + 7.0;
                            }
                        }
                        if x + text_w < block.right() - 2.0 {
                            painter.text(
                                Pos2::new(x, block.center().y),
                                Align2::LEFT_CENTER,
                                name,
                                theme::dense(),
                                theme::TEXT_PRIMARY,
                            );
                        }
                    }
                }
                for f in s
                    .doc
                    .graph
                    .keys(node)
                    .into_iter()
                    .flat_map(|keys| keys.keys().copied())
                    .filter(|f| (1..=len).contains(f))
                {
                    key_diamond(
                        &painter,
                        Pos2::new(frame_x(f) + cw / 2.0, y + rh / 2.0),
                        4.5,
                    );
                }
            }

            // Sound clips: a row each, with the waveform from their frame.
            let fps = s.doc.settings.fps.max(1.0);
            for (k, clip) in s.doc.sounds.iter().enumerate() {
                // Right under the layers, where it's easy to see.
                let y = o.y + header_height + sound_slot[k] as f32 * rh;
                widgets::fitted_text(
                    ui,
                    &painter,
                    Pos2::new(o.x + 18.0, y + rh / 2.0),
                    Align2::LEFT_CENTER,
                    &format!("♪ {}", clip.name),
                    theme::body(),
                    if clip.muted {
                        theme::TEXT_DISABLED
                    } else {
                        theme::TEXT_SECONDARY
                    },
                    HEAD - 30.0,
                );
                let wave = s
                    .doc
                    .media_path(clip.media)
                    .and_then(|p| crate::audio::sound(&p, ui.ctx()));
                let Some(wave) = wave else { continue };
                let bins_per_frame = crate::audio::PEAKS_PER_SECOND / fps;
                let ink = if clip.muted {
                    theme::TEXT_DISABLED
                } else {
                    theme::ACCENT_TIME.gamma_multiply(0.75)
                };
                let frames = (wave.seconds() * fps).ceil() as u32;
                for f in 0..frames {
                    let frame = clip.start + f;
                    if frame > len {
                        break;
                    }
                    let a = (f as f32 * bins_per_frame) as usize;
                    let b = (((f + 1) as f32 * bins_per_frame) as usize).max(a + 1);
                    let peak = wave.peaks[a.min(wave.peaks.len())..b.min(wave.peaks.len())]
                        .iter()
                        .fold(0.0f32, |m, p| m.max(*p));
                    let x = frame_x(frame) + cw / 2.0;
                    let half = (peak * (rh / 2.0 - 3.0)).max(0.5);
                    painter.line_segment(
                        [
                            Pos2::new(x, y + rh / 2.0 - half),
                            Pos2::new(x, y + rh / 2.0 + half),
                        ],
                        Stroke::new((cw * 0.6).clamp(1.0, 6.0), ink),
                    );
                }
            }
            for (index, (node, name, frames)) in node_tracks.iter().enumerate() {
                if node_hidden[index] {
                    continue;
                }
                let y = o.y + header_height + node_slot[index] as f32 * rh;
                let indent = node_depth[index] as f32 * INDENT;
                let row = Rect::from_min_size(
                    Pos2::new(o.x + 4.0, y + 1.0),
                    Vec2::new(width - 8.0, rh - 2.0),
                );
                reveal_track(ui, row, reveal == Some(*node));
                if visible_node == Some(*node) {
                    painter.rect_filled(row, theme::RADIUS_CONTROL, theme::BG_RAISED);
                }
                widgets::fitted_text(
                    ui,
                    &painter,
                    Pos2::new(o.x + 18.0 + indent, y + rh / 2.0),
                    Align2::LEFT_CENTER,
                    name,
                    theme::body(),
                    theme::TEXT_SECONDARY,
                    HEAD - 30.0 - indent,
                );
                // A chart's span: what you grab to move it in time.
                if let Some(symphony_core::graph::NodeKind::Chart(chart)) =
                    s.doc.graph.node(*node).map(|n| &n.kind)
                {
                    if let (Some(&a), Some(&b)) = (frames.first(), frames.last()) {
                        let colour = super::chart_edit::colour(chart, *node);
                        let span = Rect::from_min_max(
                            Pos2::new(frame_x(a.min(len)) + 2.0, y + rh / 2.0 - 5.0),
                            Pos2::new(frame_x(b.min(len)) + cw - 2.0, y + rh / 2.0 + 5.0),
                        );
                        painter.rect_filled(span, 5.0, colour.gamma_multiply(0.28));
                    }
                }
                for f in frames.iter().copied().filter(|f| (1..=len).contains(f)) {
                    key_diamond(
                        &painter,
                        Pos2::new(frame_x(f) + cw / 2.0, y + rh / 2.0),
                        4.5,
                    );
                }
            }

            // A layer that was just added or moved glows briefly, so the
            // eye finds it instead of rows simply jumping.
            let now = ui.input(|i| i.time);
            let order: Vec<symphony_core::id::Id> = s.doc.layers.iter().map(|l| l.column).collect();
            if !t.last_order.is_empty() && order != t.last_order {
                for (i, id) in order.iter().enumerate() {
                    if t.last_order.get(i) != Some(id) && !t.last_order.is_empty() {
                        let moved_or_new = t.last_order.iter().position(|c| c == id) != Some(i);
                        if moved_or_new && s.selected == i {
                            t.arrived.retain(|(c, _)| c != id);
                            t.arrived.push((*id, now));
                        }
                    }
                }
            }
            t.last_order = order.clone();
            t.arrived.retain(|(_, at)| now - at < 0.8);
            for (id, at) in &t.arrived {
                if let Some(row) = order.iter().position(|c| c == id) {
                    let k = 1.0 - ((now - at) / 0.8) as f32;
                    let y = o.y + header_height + layer_slot[row] as f32 * rh;
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(o.x + 4.0, y + 1.0),
                            Vec2::new(width - 8.0, rh - 2.0),
                        ),
                        theme::RADIUS_CONTROL,
                        theme::ACCENT_SELECT.gamma_multiply(0.22 * k * k),
                    );
                    ui.ctx().request_repaint();
                }
            }
            // The playback range, as a band along the ruler.
            if let Some((a, b)) = s.play_range {
                let (a, b) = (a.clamp(1, len), b.clamp(1, len));
                let band = Rect::from_min_max(
                    Pos2::new(frame_x(a.min(b)), ruler_top + 2.0),
                    Pos2::new(frame_x(a.max(b)) + cw, ruler_bottom - 2.0),
                );
                ruler.rect_filled(
                    band,
                    theme::RADIUS_CONTROL,
                    theme::ACCENT_TIME.gamma_multiply(0.16),
                );
            }
            // A chart's track between its first and last frame is a handle
            // for the whole chart: drag it to move the chart in time.
            let chart_span_at = |p: Pos2| -> Option<(NodeId, u32)> {
                if p.x < o.x + HEAD || p.y < ruler_bottom {
                    return None;
                }
                let slot = ((p.y - o.y - header_height) / rh).floor();
                if slot < 0.0 {
                    return None;
                }
                let j = node_slot.iter().position(|&n| n == slot as usize)?;
                let (id, _, frames) = &node_tracks[j];
                let s_node = s.doc.graph.node(*id)?;
                if !matches!(s_node.kind, symphony_core::graph::NodeKind::Chart(_)) {
                    return None;
                }
                let frame = ((p.x - o.x - HEAD) / cw).floor() as i64 + 1;
                let (first, last) = (*frames.first()?, *frames.last()?);
                (i64::from(first)..=i64::from(last))
                    .contains(&frame)
                    .then_some((*id, frame as u32))
            };
            // Determine the gesture from the press, even when its current
            // pointer has crossed into the headers or past the last frame.
            let frame_of = |x: f32| -> u32 {
                (((x - o.x - HEAD) / cw).floor() as i64 + 1).clamp(1, i64::from(len) + 999) as u32
            };
            let layout_slot = |y: f32| -> Option<(usize, Slot)> {
                let r = ((y - o.y - header_height) / rh).floor();
                (r >= 0.0)
                    .then(|| layout.get(r as usize).map(|row| (r as usize, row.slot)))
                    .flatten()
            };
            if resp.drag_started_by(egui::PointerButton::Primary) {
                let origin = ui.input(|i| i.pointer.press_origin());
                t.chart_drag = origin
                    .and_then(chart_span_at)
                    .map(|(id, frame)| (id, frame, 0));
                // On the tracks (not the ruler): blocks move or stretch,
                // keys move, empty cells start a choice of cells.
                t.cell_drag = None;
                if let Some(p) = origin
                    .filter(|p| p.x >= o.x + HEAD && p.y >= ruler_bottom)
                    .filter(|_| t.chart_drag.is_none())
                {
                    let f = frame_of(p.x);
                    let copy = ui.input(|i| i.modifiers.alt);
                    t.cell_drag = match layout_slot(p.y) {
                        Some((slot, Slot::Layer(i))) => s.doc.column(i).map(|col| {
                            // The end of a block: on it, or just past it.
                            let edge_of = |f: u32| frame_x(col.run_end(f)) + cw;
                            if col.get(f).is_some() && (p.x - edge_of(f)).abs() > 5.0 {
                                CellDrag::Move {
                                    layer: i,
                                    start: col.run_start(f),
                                    end: col.run_end(f),
                                    grab: f,
                                    copy,
                                }
                            } else if col.get(f).is_some() {
                                CellDrag::Extend {
                                    layer: i,
                                    start: col.run_start(f),
                                    end: col.run_end(f),
                                }
                            } else if f > 1
                                && col.get(f - 1).is_some()
                                && (p.x - frame_x(f)).abs() <= 5.0
                            {
                                CellDrag::Extend {
                                    layer: i,
                                    start: col.run_start(f - 1),
                                    end: f - 1,
                                }
                            } else {
                                CellDrag::Select { slot, frame: f }
                            }
                        }),
                        Some((slot, Slot::Node(j))) => node_tracks[j]
                            .2
                            .iter()
                            .copied()
                            .find(|&k| (p.x - (frame_x(k) + cw / 2.0)).abs() <= 6.0)
                            .map(|from| CellDrag::Key {
                                node: node_tracks[j].0,
                                slot,
                                from,
                                copy,
                            }),
                        _ => None,
                    };
                }
                t.scrubbing = t.chart_drag.is_none()
                    && t.cell_drag.is_none()
                    && origin.is_some_and(|p| p.x >= o.x + HEAD && p.y >= ruler_top);
            }
            if let Some((id, from, moved)) = &mut t.chart_drag {
                if let Some(p) = resp.interact_pointer_pos() {
                    let frame = ((p.x - o.x - HEAD) / cw).floor() as i64 + 1;
                    let step = frame - i64::from(*from) - *moved;
                    if step != 0 {
                        let mut done = 0;
                        super::chart_edit::edit(
                            s,
                            *id,
                            "Move chart in time",
                            Some(format!("chart-shift-{}", id.0)),
                            |c| done = c.shift_frames(step),
                        );
                        *moved += done;
                    }
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                if resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                    s.end_gesture();
                    t.chart_drag = None;
                }
            } else if resp.hover_pos().and_then(chart_span_at).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            // A cell drag under way: show where it lands; apply on release.
            if let (Some(drag), Some(p)) = (t.cell_drag.clone(), resp.interact_pointer_pos()) {
                let to = frame_of(p.x);
                let ghost = |painter: &egui::Painter, slot: usize, a: u32, b: u32| {
                    let y = o.y + header_height + slot as f32 * rh;
                    let r = Rect::from_min_max(
                        Pos2::new(frame_x(a.max(1)) + 1.0, y + 4.0),
                        Pos2::new(frame_x(b.max(1)) + cw - 1.0, y + rh - 4.0),
                    );
                    painter.rect_filled(
                        r,
                        theme::RADIUS_CONTROL,
                        theme::ACCENT_SELECT.gamma_multiply(0.25),
                    );
                    painter.rect_stroke(
                        r,
                        theme::RADIUS_CONTROL,
                        Stroke::new(1.5, theme::ACCENT_SELECT),
                        egui::StrokeKind::Inside,
                    );
                };
                let done = resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down());
                match drag {
                    CellDrag::Move {
                        layer,
                        start,
                        end,
                        grab,
                        copy,
                    } => {
                        let at = (i64::from(start) + i64::from(to) - i64::from(grab)).max(1) as u32;
                        ghost(&painter, layer_slot[layer], at, at + end - start);
                        ui.ctx().set_cursor_icon(if copy {
                            egui::CursorIcon::Copy
                        } else {
                            egui::CursorIcon::Grabbing
                        });
                        if done && at != start {
                            s.move_cells(layer, start, end, at, copy);
                            t.cells = Some((vec![layer], (at, at + end - start)));
                        }
                    }
                    CellDrag::Extend { layer, start, end } => {
                        let new_end = to.max(start);
                        ghost(&painter, layer_slot[layer], start, new_end);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        if done && new_end != end {
                            s.set_exposure_end(layer, start, end, new_end);
                        }
                    }
                    CellDrag::Select { slot, frame } => {
                        let here = layout_slot(p.y).map_or(slot, |(r, _)| r);
                        let (lo, hi) = (slot.min(here), slot.max(here));
                        let layers: Vec<usize> = (0..rows)
                            .filter(|&i| !layer_hidden[i] && (lo..=hi).contains(&layer_slot[i]))
                            .collect();
                        if !layers.is_empty() {
                            t.cells = Some((layers, (frame.min(to), frame.max(to))));
                        }
                    }
                    CellDrag::Key {
                        node,
                        slot,
                        from,
                        copy,
                    } => {
                        let y = o.y + header_height + slot as f32 * rh + rh / 2.0;
                        let c = Pos2::new(frame_x(to) + cw / 2.0, y);
                        painter.circle_stroke(c, 7.0, Stroke::new(1.5, theme::ACCENT_SELECT));
                        key_diamond(&painter, c, 4.5);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        if done && to != from {
                            s.move_node_key(node, from, to, copy);
                        }
                    }
                }
                if done {
                    t.cell_drag = None;
                }
            } else if !ui.input(|i| i.pointer.primary_down()) {
                t.cell_drag = None;
                // Hovering: the cursor says what a drag would do.
                if let Some(p) = resp
                    .hover_pos()
                    .filter(|p| p.x >= o.x + HEAD && p.y >= ruler_bottom)
                {
                    let f = frame_of(p.x);
                    let cursor = match layout_slot(p.y) {
                        Some((_, Slot::Layer(i))) => s.doc.column(i).and_then(|col| {
                            let at_end =
                                |g: u32| (p.x - (frame_x(col.run_end(g)) + cw)).abs() <= 5.0;
                            if col.get(f).is_some() && at_end(f)
                                || f > 1
                                    && col.get(f).is_none()
                                    && col.get(f - 1).is_some()
                                    && at_end(f - 1)
                            {
                                Some(egui::CursorIcon::ResizeHorizontal)
                            } else if col.get(f).is_some() {
                                Some(egui::CursorIcon::Grab)
                            } else {
                                None
                            }
                        }),
                        Some((_, Slot::Node(j))) => node_tracks[j]
                            .2
                            .iter()
                            .any(|&k| (p.x - (frame_x(k) + cw / 2.0)).abs() <= 6.0)
                            .then_some(egui::CursorIcon::ResizeHorizontal),
                        _ => None,
                    };
                    if let Some(cursor) = cursor {
                        ui.ctx().set_cursor_icon(cursor);
                    }
                }
            }
            // The cells chosen: tinted, with a cel blue edge (D6.10).
            if let Some((layers, (a, b))) = &t.cells {
                for &i in layers.iter().filter(|&&i| i < rows && !layer_hidden[i]) {
                    let y = o.y + header_height + layer_slot[i] as f32 * rh;
                    let r = Rect::from_min_max(
                        Pos2::new(frame_x(*a) + 1.0, y + 3.0),
                        Pos2::new(frame_x(*b) + cw - 1.0, y + rh - 3.0),
                    );
                    painter.rect_filled(
                        r,
                        theme::RADIUS_CONTROL,
                        theme::ACCENT_SELECT.gamma_multiply(0.16),
                    );
                    painter.rect_stroke(
                        r,
                        theme::RADIUS_CONTROL,
                        Stroke::new(1.0, theme::ACCENT_SELECT),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            // Delete or Backspace empties the chosen cells, Shift with it
            // takes the frames out; Escape lets them go.
            if t.cells.is_some() && resp.contains_pointer() {
                let (clear, remove, cancel) = ui.input_mut(|i| {
                    let remove = i.consume_key(egui::Modifiers::SHIFT, egui::Key::Backspace)
                        || i.consume_key(egui::Modifiers::SHIFT, egui::Key::Delete);
                    let clear = i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Delete);
                    (
                        clear,
                        remove,
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
                    )
                });
                if let Some((layers, frames)) = t.cells.clone() {
                    if remove {
                        s.remove_cells(&layers, frames);
                        t.cells = None;
                    } else if clear {
                        s.clear_cells(&layers, frames);
                    } else if cancel {
                        t.cells = None;
                    }
                }
            }
            let scrub = t.scrubbing && (resp.dragged() || resp.drag_stopped());
            if let Some(p) = resp.interact_pointer_pos().filter(|p| {
                scrub
                    || (resp.clicked_by(egui::PointerButton::Primary)
                        && p.x >= o.x + HEAD
                        && p.y >= ruler_top)
            }) {
                let frame =
                    (((p.x - o.x - HEAD) / cw).floor() as i64 + 1).clamp(1, i64::from(len)) as u32;
                s.frame = frame;
            }
            if resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                t.scrubbing = false;
            }
            // A click jumps straight to the frame (only that frame is ever
            // shown or rendered); just the line glides there (Select
            // motion). Dragging and playing keep it exactly on the frame:
            // scrubbing must feel snappy, not trail the mouse.
            let target = s.frame.min(len) as f32;
            let playhead = egui::Id::unique("timeline-playhead");
            let shown = if s.playing || scrub || s.frame == 1 {
                symphony_ui::motion::start(ui.ctx(), playhead, target);
                target
            } else {
                symphony_ui::motion::value(
                    ui.ctx(),
                    playhead,
                    target,
                    symphony_ui::motion::Motion::Select,
                )
            };
            let whole = (shown.floor() as u32).clamp(1, len);
            let cx = frame_x(whole)
                + (frame_x((whole + 1).min(len)) - frame_x(whole)) * shown.fract()
                + cw / 2.0;
            painter.line_segment(
                [
                    Pos2::new(cx, ruler_bottom),
                    Pos2::new(cx, rows_bottom.max(ruler_bottom)),
                ],
                Stroke::new(1.5, theme::ACCENT_TIME),
            );
            ruler.line_segment(
                [
                    Pos2::new(cx, ruler_bottom - 4.0),
                    Pos2::new(cx, ruler_bottom),
                ],
                Stroke::new(1.5, theme::ACCENT_TIME),
            );
            frame_tag(&ruler, Pos2::new(cx, ruler_bottom - 12.0), s.frame);

            let slot_at = |p: Pos2| -> Option<Slot> {
                if p.y < ruler_bottom {
                    return None;
                }
                let r = ((p.y - o.y - header_height) / rh).floor();
                (r >= 0.0)
                    .then(|| layout.get(r as usize).map(|row| row.slot))
                    .flatten()
            };
            let row_at = |p: Pos2| -> Option<usize> {
                match slot_at(p) {
                    Some(Slot::Layer(i)) => Some(i),
                    _ => None,
                }
            };
            // Drag a layer by its name to move it in the stack; a line
            // shows where it will land.
            if resp.drag_started_by(egui::PointerButton::Primary) && !t.scrubbing {
                let origin = ui.input(|i| i.pointer.press_origin());
                if let (Some(p), Some(row)) = (origin, origin.and_then(row_at)) {
                    let x = p.x - o.x;
                    if (32.0..HEAD - PARAM_W).contains(&x) {
                        t.layer_drag = Some(row);
                    }
                }
            }
            if let (Some(from), Some(p)) = (t.layer_drag, resp.interact_pointer_pos()) {
                // The gap in the layer stack: layers whose row centre is
                // above the pointer come before it.
                let at = (p.y - o.y - header_height) / rh;
                // Rows follow the hierarchy, not the stack order: drop
                // before the first layer row below the pointer.
                let below = (0..rows)
                    .filter(|&i| !layer_hidden[i] && (layer_slot[i] as f32 + 0.5) >= at)
                    .min_by_key(|&i| layer_slot[i]);
                let gap = below.unwrap_or(rows);
                let line_slot = match below {
                    Some(i) => layer_slot[i],
                    None => track_count,
                };
                let y = o.y + header_height + line_slot as f32 * rh;
                painter.line_segment(
                    [Pos2::new(o.x + 8.0, y), Pos2::new(o.x + width - 8.0, y)],
                    Stroke::new(2.0, theme::ACCENT_SELECT),
                );
                if resp.drag_stopped() {
                    t.layer_drag = None;
                    let to = if gap > from { gap - 1 } else { gap };
                    s.move_layer(from, to.min(rows.saturating_sub(1)));
                }
            }
            if !resp.dragged() && !resp.drag_stopped() {
                t.layer_drag = None;
            }
            if let Some(p) = resp
                .interact_pointer_pos()
                .filter(|_| t.layer_drag.is_none())
            {
                let rel = p - o;
                // The fold triangle: a click folds or unfolds the row;
                // Option/Alt-click does every row inside it too.
                let fold_hit = resp.clicked()
                    && slot_at(p)
                        .and_then(|slot| {
                            let r = layout.iter().position(|r| r.slot == slot)?;
                            let row = layout[r];
                            let x = 9.0 + row.depth as f32 * INDENT;
                            (row.has_children && (rel.x - x).abs() <= 7.0).then_some(row)
                        })
                        .is_some_and(|row| {
                            if let Some(at) = tree.iter().position(|r| r.slot == row.slot) {
                                let open = row.key.is_some_and(|k| !t.collapsed.contains(&k));
                                let all = ui.input(|i| i.modifiers.alt);
                                set_folded(t, &tree, at, open, all);
                            }
                            true
                        });
                if fold_hit {
                    // The triangle only folds; it doesn't select.
                } else if let Some(row) = row_at(p) {
                    if resp.clicked() {
                        // A click on a cell chooses it; in the names, none.
                        t.cells =
                            (rel.x >= HEAD).then(|| (vec![row], (frame_of(p.x), frame_of(p.x))));
                    }
                    if resp.clicked() || resp.drag_started() {
                        let eye_x = 22.0 + layer_depth[row] as f32 * INDENT;
                        if (rel.x - eye_x).abs() <= 9.0 && resp.clicked() {
                            s.toggle_visible(row);
                        }
                        s.select_graph_node(s.doc.layers[row].node, false);
                    }
                    if resp.double_clicked() && rel.x < HEAD - PARAM_W - 8.0 {
                        t.renaming = Some((row, s.layer_name(row).to_owned()));
                    }
                } else if resp.clicked() || resp.drag_started() {
                    if let Some(Slot::Node(j)) = slot_at(p) {
                        s.select_graph_node(node_tracks[j].0, false);
                    }
                }
            }
            // Right-click a layer or node: its menu, with Add node, so the
            // Timeline works as a layer stack or as nodes.
            if resp.secondary_clicked() {
                t.menu_row = None;
                t.menu_node = None;
                t.menu_sound = None;
                match resp.interact_pointer_pos().and_then(slot_at) {
                    Some(Slot::Layer(r)) => {
                        t.menu_row = Some(r);
                        if let Some(p) = resp.interact_pointer_pos().filter(|p| p.x >= o.x + HEAD) {
                            s.frame = (((p.x - o.x - HEAD) / cw) as u32 + 1).clamp(1, len);
                            let inside = t.cells.as_ref().is_some_and(|(layers, (a, b))| {
                                layers.contains(&r) && (*a..=*b).contains(&s.frame)
                            });
                            if !inside {
                                t.cells = Some((vec![r], (s.frame, s.frame)));
                            }
                        }
                        t.menu_node = Some(s.doc.layers[r].node);
                    }
                    Some(Slot::Node(j)) => t.menu_node = Some(node_tracks[j].0),
                    Some(Slot::Sound(k)) => t.menu_sound = Some(k),
                    _ => {}
                }
                if let Some(node) = t.menu_node {
                    s.select_graph_node(node, false);
                }
            }
            if t.menu_node.is_some() || t.menu_sound.is_some() {
                resp.context_menu(|ui| {
                    if let Some(k) = t.menu_sound {
                        sound_menu(ui, s, k);
                        return;
                    }
                    if let Some(at) = t
                        .menu_node
                        .and_then(|node| tree.iter().position(|r| r.key == Some(node)))
                    {
                        fold_menu(ui, t, &tree, at);
                    }
                    if let Some(node) = t.menu_node {
                        add_node_menu(ui, s, node);
                    }
                    if let Some(row) = t.menu_row {
                        ui.separator();
                        cells_menu(ui, s, t);
                        ui.separator();
                        drawing_clipboard_menu(ui, s, profile);
                        ui.separator();
                        layer_menu(ui, s, t, row);
                    } else if let Some(node) = t.menu_node {
                        // A peg, Mesh Warp or effect row.
                        ui.separator();
                        let why = super::node::undeletable(s, node);
                        let b = ui.add_enabled(why.is_none(), egui::Button::new("Delete node"));
                        let b = match why {
                            Some(w) => b.on_disabled_hover_text(w),
                            None => b,
                        };
                        if b.clicked() {
                            super::node::delete_nodes(s, &[node]);
                            ui.close();
                        }
                    }
                });
            }

            if let Some((row, _)) = t.renaming {
                let y =
                    o.y + header_height + layer_slot.get(row).copied().unwrap_or(row) as f32 * rh;
                rename_field(
                    ui,
                    s,
                    t,
                    Rect::from_min_size(
                        Pos2::new(o.x + 36.0, y + 3.0),
                        Vec2::new(HEAD - 52.0 - PARAM_W, rh - 6.0),
                    ),
                );
            }
            ui.set_clip_rect(viewport);
        });
    // More tracks below (or above): a soft fade at that edge says so.
    let view = out.inner_rect;
    let (offset, content) = (out.state.clamped_offset().y, out.content_size.y);
    let fade = 24.0_f32.min(view.height() * 0.25);
    if offset + view.height() < content - 1.0 {
        theme::fade_strip(
            ui.painter(),
            Rect::from_min_max(Pos2::new(view.left(), view.bottom() - fade), view.max),
            theme::GLASS_PANEL,
            false,
        );
    }
}

pub fn xsheet(ui: &mut egui::Ui, s: &mut Session, t: &mut TimingState, profile: Profile) {
    header(ui, s, profile, |ui, s| bookmark_menu(ui, s, t));
    const NUM: f32 = 48.0;
    const CW: f32 = 72.0;
    const HEAD: f32 = 28.0;
    let rh = theme::XSHEET_ROW;
    let cols = s.layer_count();
    let len = s.length();
    let width = NUM + cols as f32 * CW + 8.0;

    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let size = Vec2::new(
                width.max(ui.available_width()),
                HEAD + len as f32 * rh + 8.0,
            );
            let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
            let o = resp.rect.min;
            let row_y = |f: u32| o.y + HEAD + (f - 1) as f32 * rh;
            // The column names stay at the top while the frames scroll,
            // as the Timeline's ruler does.
            let head_top = o.y.max(ui.clip_rect().top());

            for f in 1..=len {
                let y = row_y(f);
                if f % 2 == 0 {
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(o.x + NUM, y),
                            Vec2::new(cols as f32 * CW, rh),
                        ),
                        0.0,
                        theme::BG_RAISED,
                    );
                }
                if f % 8 == 0 {
                    // Paper exposure sheets mark every 8 frames; we keep that rhythm.
                    painter.line_segment(
                        [
                            Pos2::new(o.x + NUM, y + rh),
                            Pos2::new(o.x + NUM + cols as f32 * CW, y + rh),
                        ],
                        Stroke::new(1.0, theme::LINE_STRONG),
                    );
                }
                if f != s.frame {
                    painter.text(
                        Pos2::new(o.x + NUM - 10.0, y + rh / 2.0),
                        Align2::RIGHT_CENTER,
                        f.to_string(),
                        theme::numbers(),
                        theme::TEXT_SECONDARY,
                    );
                }
            }

            for i in 0..cols {
                let x = o.x + NUM + i as f32 * CW;
                painter.line_segment(
                    [Pos2::new(x, o.y + HEAD), Pos2::new(x, o.y + size.y)],
                    Stroke::new(1.0, theme::LINE_SUBTLE),
                );

                let Some(col) = s.doc.column(i) else { continue };
                for f in 1..=len {
                    let Some(d) = col.get(f) else { continue };
                    let y = row_y(f);
                    if f > 1 && col.get(f - 1) == Some(d) {
                        // Held cell: a vertical line, like a paper exposure sheet.
                        let cx = x + CW / 2.0;
                        painter.line_segment(
                            [Pos2::new(cx, y), Pos2::new(cx, y + rh)],
                            Stroke::new(1.5, theme::TEXT_SECONDARY),
                        );
                    } else {
                        let name = s
                            .doc
                            .drawings
                            .get(&d)
                            .map(|d| d.name.as_str())
                            .unwrap_or("?");
                        painter.text(
                            Pos2::new(x + CW / 2.0, y + rh / 2.0),
                            Align2::CENTER_CENTER,
                            name,
                            theme::numbers(),
                            theme::TEXT_PRIMARY,
                        );
                    }
                }
            }

            let y = row_y(s.frame.min(len)) + rh / 2.0;
            painter.line_segment(
                [
                    Pos2::new(o.x + NUM, y),
                    Pos2::new(o.x + NUM + cols as f32 * CW, y),
                ],
                Stroke::new(1.0, theme::ACCENT_TIME.gamma_multiply(0.6)),
            );
            if y > head_top + HEAD {
                frame_tag(&painter, Pos2::new(o.x + NUM / 2.0 + 2.0, y), s.frame);
            }
            // Column names last, over the cells that scrolled under them.
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(o.x, head_top), Vec2::new(size.x, HEAD - 2.0)),
                0.0,
                theme::GLASS_PANEL,
            );
            for i in 0..cols {
                let x = o.x + NUM + i as f32 * CW;
                let sel = i == s.selected;
                let head = Rect::from_min_size(
                    Pos2::new(x + 2.0, head_top + 2.0),
                    Vec2::new(CW - 4.0, HEAD - 6.0),
                );
                painter.rect_filled(
                    head,
                    theme::RADIUS_CONTROL as f32,
                    if sel {
                        theme::ACCENT_SELECT_FILL
                    } else {
                        theme::BG_RAISED
                    },
                );
                if !matches!(t.renaming, Some((r, _)) if r == i) {
                    let text = if sel {
                        theme::ON_ACCENT
                    } else if s.layer_visible(i) {
                        theme::TEXT_PRIMARY
                    } else {
                        theme::TEXT_SECONDARY
                    };
                    widgets::fitted_text(
                        ui,
                        &painter,
                        head.center(),
                        Align2::CENTER_CENTER,
                        s.layer_name(i),
                        theme::body(),
                        text,
                        head.width() - 8.0,
                    );
                }
            }

            let col_at = |p: Pos2| -> Option<usize> {
                let c = ((p.x - o.x - NUM) / CW).floor();
                (c >= 0.0 && (c as usize) < cols).then_some(c as usize)
            };
            if let Some(p) = resp.interact_pointer_pos() {
                let in_head = p.y < head_top + HEAD;
                if !in_head {
                    s.frame = (((p.y - o.y - HEAD) / rh) as u32 + 1).clamp(1, len);
                }
                if let Some(c) = col_at(p) {
                    if resp.clicked() || resp.drag_started() {
                        s.select_graph_node(s.doc.layers[c].node, false);
                    }
                    if resp.double_clicked() && in_head {
                        t.renaming = Some((c, s.layer_name(c).to_owned()));
                    }
                }
            }
            if resp.secondary_clicked() {
                t.menu_row = resp.interact_pointer_pos().and_then(col_at);
                if let Some(c) = t.menu_row {
                    if let Some(p) = resp
                        .interact_pointer_pos()
                        .filter(|p| p.y >= head_top + HEAD)
                    {
                        s.frame = (((p.y - o.y - HEAD) / rh) as u32 + 1).clamp(1, len);
                    }
                    s.select_graph_node(s.doc.layers[c].node, false);
                }
            }
            if let Some(c) = t.menu_row {
                resp.context_menu(|ui| {
                    drawing_clipboard_menu(ui, s, profile);
                    ui.separator();
                    layer_menu(ui, s, t, c);
                });
            }
            if let Some((c, _)) = t.renaming {
                let x = o.x + NUM + c as f32 * CW;
                rename_field(
                    ui,
                    s,
                    t,
                    Rect::from_min_size(
                        Pos2::new(x + 2.0, head_top + 2.0),
                        Vec2::new(CW - 4.0, HEAD - 6.0),
                    ),
                );
            }
        });
}

#[cfg(test)]
mod hierarchy_tests {
    use super::*;

    #[test]
    fn cancelling_a_new_bookmark_leaves_the_scene_untouched() {
        use egui_kittest::kittest::Queryable;
        let s = Session::new_scene();
        let version = s.doc.version;
        let mut t = TimingState::default();
        t.new_bookmark(&s);
        let mut h = egui_kittest::Harness::builder()
            .with_size(Vec2::new(640., 480.))
            .build_ui_state(|ui, (s, t)| t.bookmark_window(ui.ctx(), s), (s, t));
        h.run_steps(4);
        let cancel = h.get_by_label("Cancel");
        assert!(cancel.rect().right() < h.get_by_label("Save bookmark").rect().left());
        cancel.click();
        h.run_steps(3);
        assert!(h.state().1.bookmark.is_none());
        assert_eq!(h.state().0.doc.version, version);
    }

    #[test]
    fn dragging_a_block_moves_its_cells_and_its_end_stretches_it() {
        let mut session = Session::new_scene();
        let column = session.doc.layers[0].column;
        let mut d = session.doc.make_drawing(column);
        d.name = "A".into();
        let a = d.id;
        session.doc.drawings.insert(a, d);
        let col = session.doc.xsheet.column_mut(column).unwrap();
        for f in 1..=col.len() {
            col.set(f, None);
        }
        for f in 1..=3 {
            col.set(f, Some(a));
        }
        session.frame = 1;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(Vec2::new(800.0, 380.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (session, timing)| timeline(ui, session, timing, Profile::Symphony),
                (session, TimingState::default()),
            );
        harness.run_steps(3);
        let x = |frame: f32| 8.0 + 176.0 + (frame - 1.0) * theme::FRAME_CELL + 8.0;
        // The layer's row: the cursor offers to grab its block.
        let y = (0..95)
            .map(|i| i as f32 * 4.0)
            .find(|&y| {
                harness
                    .input_mut()
                    .events
                    .push(egui::Event::PointerMoved(Pos2::new(x(2.0), y)));
                harness.run_steps(1);
                harness.output().platform_output.cursor_icon == egui::CursorIcon::Grab
            })
            .expect("the block is grabbable");
        let drag = |harness: &mut egui_kittest::Harness<'_, (Session, TimingState)>,
                    from: Pos2,
                    to: Pos2| {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(from));
            harness.input_mut().events.push(button(from, true));
            harness.run_steps(1);
            for step in 1..=6 {
                let p = from.lerp(to, step as f32 / 6.0);
                harness
                    .input_mut()
                    .events
                    .push(egui::Event::PointerMoved(p));
                harness.run_steps(1);
            }
            harness.input_mut().events.push(button(to, false));
            harness.run_steps(2);
        };
        let cells = |s: &Session| {
            (1..=8)
                .map(|f| s.doc.exposed(0, f).is_some())
                .collect::<Vec<_>>()
        };
        // Grab frame 2 and drop it on frame 5: frames 4-6 now.
        drag(&mut harness, Pos2::new(x(2.0), y), Pos2::new(x(5.0), y));
        let on = |frames: &[u32]| (1..=8).map(|f| frames.contains(&f)).collect::<Vec<_>>();
        assert_eq!(cells(&harness.state().0), on(&[4, 5, 6]));
        // Its end (after frame 6) dragged out to frame 8.
        let end = x(7.0) - theme::FRAME_CELL / 2.0;
        drag(&mut harness, Pos2::new(end, y), Pos2::new(x(8.0), y));
        assert_eq!(cells(&harness.state().0), on(&[4, 5, 6, 7, 8]));
        harness.state_mut().0.undo();
        harness.state_mut().0.undo();
        assert_eq!(cells(&harness.state().0), on(&[1, 2, 3]));
    }

    /// A chart's Timeline track is a handle: dragging inside its span
    /// moves the whole chart in time, as one undo step, without scrubbing.
    #[test]
    fn dragging_a_chart_track_moves_the_chart_in_time() {
        use symphony_core::chart::{Chart, Role};
        use symphony_core::graph::NodeKind;
        let mut session = Session::new_scene();
        let mut chart = Chart::default();
        chart.set_point(3, [0.0, 0.0], Role::Key);
        chart.set_point(9, [50.0, 0.0], Role::Key);
        let id = session
            .doc
            .graph
            .add("Chart", NodeKind::Chart(Box::new(chart)));
        session.frame = 1;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(Vec2::new(800.0, 380.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (session, timing)| timeline(ui, session, timing, Profile::Symphony),
                (session, TimingState::default()),
            );
        harness.run_steps(3);
        // Find the chart's row: the cursor offers to grab its span.
        let x = |frame: f32| 8.0 + 176.0 + (frame - 1.0) * theme::FRAME_CELL + 8.0;
        let y = (0..95)
            .map(|i| i as f32 * 4.0)
            .find(|&y| {
                harness
                    .input_mut()
                    .events
                    .push(egui::Event::PointerMoved(Pos2::new(x(5.0), y)));
                harness.run_steps(1);
                harness.output().platform_output.cursor_icon == egui::CursorIcon::Grab
            })
            .expect("the chart's span is grabbable");
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let (press, to) = (Pos2::new(x(5.0), y), Pos2::new(x(8.0), y));
        harness.input_mut().events.push(button(press, true));
        harness.run_steps(1);
        for step in 1..=6 {
            let p = press.lerp(to, step as f32 / 6.0);
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(p));
            harness.run_steps(1);
        }
        harness.input_mut().events.push(button(to, false));
        harness.run_steps(2);
        let frames = |s: &Session| match &s.doc.graph.node(id).unwrap().kind {
            NodeKind::Chart(c) => c.points.iter().map(|p| p.frame).collect::<Vec<_>>(),
            _ => unreachable!(),
        };
        let session = &mut harness.state_mut().0;
        assert_eq!(frames(session), vec![6, 12]);
        assert_eq!(session.frame, 1, "moving the chart doesn't scrub");
        session.undo();
        assert_eq!(frames(session), vec![3, 9]);
    }

    #[test]
    fn timeline_scrub_can_cross_into_headers_and_reach_frame_one() {
        let mut session = Session::new_scene();
        session.frame = 6;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(Vec2::new(800.0, 380.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (session, timing)| timeline(ui, session, timing, Profile::Symphony),
                (session, TimingState::default()),
            );
        harness.run_steps(3);
        let press = Pos2::new(320.0, 96.0);
        let moved = Pos2::new(144.0, 96.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        harness
            .input_mut()
            .events
            .extend([egui::Event::PointerMoved(press), button(press, true)]);
        harness.run_steps(1);
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(moved));
        harness.run_steps(1);
        assert_eq!(harness.state().0.frame, 1);
        harness.input_mut().events.push(button(moved, false));
        harness.run_steps(1);
        assert_eq!(harness.state().0.frame, 1);
        assert!(!harness.state().1.scrubbing);
    }

    #[test]
    fn timeline_ruler_stays_above_scrolling_tracks() {
        let mut session = Session::new_scene();
        for _ in 0..12 {
            session.add_layer();
        }
        let track = session.layer_name(3).to_owned();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(Vec2::new(800.0, 380.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (session, timing)| timeline(ui, session, timing, Profile::Symphony),
                (session, TimingState::default()),
            );
        let text_y = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos.y),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing timeline label {label}"))
        };
        harness.run_steps(3);
        let ruler_before = text_y(harness.output(), "6");
        let track_before = text_y(harness.output(), &track);
        harness.input_mut().events.extend([
            egui::Event::PointerMoved(Pos2::new(320.0, 220.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -56.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Unknown,
            },
        ]);
        harness.run_steps(12);
        assert!((text_y(harness.output(), "6") - ruler_before).abs() < 0.1);
        assert!(text_y(harness.output(), &track) < track_before - 10.0);
    }

    #[test]
    fn ruler_beats_follow_the_frame_rate() {
        assert_eq!(ruler_steps(24.0), [6, 12, 24]);
        assert_eq!(ruler_steps(30.0), [5, 15, 30]);
        assert_eq!(ruler_steps(12.0), [3, 6, 12]);
        assert_eq!(ruler_steps(25.0), [5, 25, 25]);
        assert_eq!(ruler_steps(60.0), [15, 30, 60]);
    }
    use symphony_core::graph::Effect;

    /// Nodes added from the Timeline go to the nearest fitting place, and
    /// the Timeline lists each layer's pegs right above it.
    #[test]
    fn added_nodes_join_the_hierarchy_and_the_timeline_follows_it() {
        let mut s = Session::new_scene();
        let layer = s.doc.layers[0];
        let old_peg = s
            .doc
            .graph
            .input(layer.node, 0)
            .expect("layers start with a peg");
        // A peg on the drawing: a new parent between it and its old peg.
        super::super::node::insert_near(&mut s, layer.node, NodeKind::Peg(Default::default()));
        let new_peg = s.doc.graph.input(layer.node, 0).unwrap();
        assert_ne!(new_peg, old_peg);
        assert_eq!(s.doc.graph.input(new_peg, 0), Some(old_peg));
        // An effect from the (old) peg: after that layer's drawing.
        let out_before = s
            .doc
            .graph
            .links()
            .iter()
            .find(|l| l.from == layer.node)
            .copied()
            .unwrap();
        super::super::node::insert_near(
            &mut s,
            old_peg,
            NodeKind::Effect(Effect::Blur {
                radius: 2.0,
                mode: symphony_core::graph::BlurMode::Box,
            }),
        );
        let fx = s
            .doc
            .graph
            .links()
            .iter()
            .find(|l| l.from == layer.node)
            .unwrap()
            .to;
        assert!(matches!(kind_of(&s, fx), Some(NodeKind::Effect(_))));
        assert!(s
            .doc
            .graph
            .links()
            .iter()
            .any(|l| l.from == fx && l.to == out_before.to));
        // The rows: old peg, new peg, then the layer, then its effect.
        let (pegs, effects) = layer_chain(&s, 0, &effect_branches(&s));
        assert_eq!(pegs, vec![old_peg, new_peg]);
        assert_eq!(effects, vec![fx]);
        let tracks = vec![fx, new_peg, old_peg];
        let rows: Vec<_> = hierarchy_rows(&s, &tracks, 0)
            .iter()
            .map(|r| (r.slot, r.depth))
            .collect();
        assert_eq!(
            &rows[..4],
            &[
                (Slot::Node(2), 0),
                (Slot::Node(1), 1),
                (Slot::Layer(0), 2),
                (Slot::Node(0), 3)
            ]
        );
        // One undo each.
        s.undo();
        s.undo();
        assert_eq!(s.doc.graph.input(layer.node, 0), Some(old_peg));
    }

    /// Two layers on one peg sit together under it, and folding the peg
    /// hides both and folds their rows into its row.
    #[test]
    fn layers_sharing_a_peg_fold_under_it() {
        let mut s = Session::new_scene();
        s.add_layer();
        let first = s.doc.layers[0];
        let second = s.doc.layers[1];
        let peg = s.doc.graph.input(first.node, 0).unwrap();
        // Hang the second layer's drawing on the first layer's peg.
        s.doc.graph.connect(peg, second.node, 0);
        let tracks: Vec<NodeId> = s
            .doc
            .graph
            .nodes()
            .filter(|(_, n)| !matches!(n.kind, NodeKind::Drawing { .. }))
            .map(|(id, _)| id)
            .collect();
        let rows = hierarchy_rows(&s, &tracks, 0);
        let at = rows.iter().position(|r| r.key == Some(peg)).unwrap();
        assert!(rows[at].has_children);
        let inside: Vec<_> = descendants(&rows, at)
            .iter()
            .map(|&r| rows[r].slot)
            .collect();
        assert!(inside.contains(&Slot::Layer(0)) && inside.contains(&Slot::Layer(1)));
        let mut t = TimingState::default();
        set_folded(&mut t, &rows, at, true, false);
        for r in descendants(&rows, at) {
            assert_eq!(folded_into(&rows, &t.collapsed, r), Some(at));
        }
        assert_eq!(folded_into(&rows, &t.collapsed, at), None);
    }
}
