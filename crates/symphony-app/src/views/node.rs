//! Editable scene graph, with separate transform and image ports.
use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use symphony_core::{
    filter::{Channel, Filter},
    graph::{BlendMode, BlurMode, Effect, Link, Node, NodeId, NodeKey, NodeKind},
    history::Edit,
    motion::MotionKind,
    node_group::{GroupId, NodeGroups, Place},
};

use super::rope::Cable;
use crate::session::{ApplyMode, Session};

const CABLE_WIDTH: f32 = 2.0;
const ACTIVE_CABLE_WIDTH: f32 = 2.4;
use symphony_ui::{form, theme, widgets};

/// Node corner radius at 100% zoom: well rounded, scaled with zoom.
const NODE_RADIUS: f32 = 9.0;
/// Width of the arrow that opens a group, at the right end of its card.
const GROUP_ARROW: f32 = 22.0;

type Input = (NodeId, usize);

enum Drag {
    Pan,
    Marquee {
        start: Pos2,
        extend: bool,
    },
    Node(NodeId, Vec2),
    /// A group's card (and any other selected groups), by this much.
    Group(GroupId, Vec2),
    Cable {
        source: NodeId,
        old_input: Option<Input>,
    },
}

#[derive(Default)]
pub struct NodeViewState {
    pub layers_view: bool,
    layer_drag: Option<NodeId>,
    layer_filter: String,
    layer_last_selection: Option<NodeId>,
    layer_folds: BTreeMap<NodeId, bool>,
    layer_rename: Option<(NodeId, String)>,
    layer_thumb_scene: String,
    layer_thumbs: BTreeMap<NodeId, LayerThumbnail>,
    pan: Vec2,
    selection: BTreeSet<NodeId>,
    selection_scene: String,
    zoom: Option<f32>,
    keyboard_zoom: Option<f32>,
    anchor_x: Option<f32>,
    fit_next: Option<Rect>,
    drag: Option<Drag>,
    library_search: String,
    properties: Option<PropertyDraft>,
    properties_open: bool,
    preview: Option<egui::TextureHandle>,
    preview_open: bool,
    /// Links and their ends as last drawn, to animate connections that
    /// appear (drawn out from the output) and disappear (fade).
    drawn_links: Vec<(Link, Pos2, Pos2)>,
    routes: crossings::Routes,
    drawn_scene: String,
    link_anims: Vec<LinkAnim>,
    /// Where (and when) a dragged cable was last let go, so the cable's
    /// animation starts from there.
    released: Option<(Pos2, f64)>,
    /// The live drag curve and its shape at release.
    drag_cable: Option<Cable>,
    released_cable: Option<Cable>,
    /// When the drag curve last updated.
    cable_time: Option<f64>,
    /// The hover thumbnail: what it shows (drawing, scene version, frame)
    /// and its texture, plus the last card it was shown beside (for its
    /// fade-out).
    thumb: Option<(
        (symphony_core::id::Id, u64, u32),
        Option<egui::TextureHandle>,
    )>,
    thumb_at: Option<(Rect, String)>,
    /// The Skeleton setup view, when a skeleton is open in the panel.
    pub setup: super::skeleton_setup::SetupState,
    /// The group being looked at; None is the top of the graph.
    pub group: Option<GroupId>,
    /// Selected group cards.
    group_selection: BTreeSet<GroupId>,
    /// A group being renamed, and its name so far.
    renaming: Option<(GroupId, String)>,
    /// The node last selected, so a node picked elsewhere (the Timeline)
    /// that's inside a group opens that group.
    followed: Option<NodeId>,
}

struct LayerThumbnail {
    drawing: symphony_core::id::Id,
    version: u64,
    frame: u32,
    texture: Option<egui::TextureHandle>,
}

#[derive(Clone)]
struct LinkAnim {
    link: Option<Link>,
    start: f64,
    motion: CableMotion,
    curve: Cable,
}

/// What a cable is doing, like a real one.
#[derive(Clone, Copy)]
enum CableMotion {
    /// A new connection: its end goes onto the port from where it was let
    /// go, or shoots out of the output for connections made elsewhere.
    Connect { from_end: Option<Pos2> },
    /// Moved or swapped to another input: the end travels from the old
    /// input to the new one.
    Move { from_end: Pos2 },
    /// Disconnected or dropped loose: the cable winds into its output.
    Retract { source: NodeId, from: Pos2 },
}

impl CableMotion {
    fn seconds(self) -> f64 {
        match self {
            CableMotion::Connect { .. } | CableMotion::Move { .. } => 0.42,
            CableMotion::Retract { .. } => 0.24,
        }
    }
}

impl LinkAnim {
    fn retract(
        link: Option<Link>,
        source: NodeId,
        ends: (Pos2, Pos2),
        curve: Option<Cable>,
        now: f64,
    ) -> Self {
        let (from, end) = ends;
        Self {
            link,
            start: now,
            motion: CableMotion::Retract { source, from },
            curve: curve.unwrap_or_else(|| Cable::new(from, end)),
        }
    }
}

/// Can a node pass its input straight through (peg to peg, image to
/// image)? Pulling one out of a chain then rejoins its neighbours.
fn passes_through(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Peg(_) | NodeKind::MeshWarp(_) | NodeKind::Effect(_) | NodeKind::Composite
    )
}

/// The links after pulling `id` out of its chain: its own links go, and
/// what fed its first input now feeds what it fed (if it passes through).
fn detached_links(graph: &symphony_core::graph::Graph, id: NodeId) -> Vec<Link> {
    let before = graph.links();
    let mut after: Vec<Link> = before
        .iter()
        .copied()
        .filter(|l| l.from != id && l.to != id)
        .collect();
    let heals = graph.node(id).is_some_and(|n| passes_through(&n.kind));
    if let (true, Some(source)) = (heals, graph.input(id, 0)) {
        for out in before.iter().filter(|l| l.from == id) {
            if !after.iter().any(|l| l.to == out.to && l.port == out.port) {
                after.push(Link {
                    from: source,
                    to: out.to,
                    port: out.port,
                });
            }
        }
    }
    after
}

/// Why a node can't be deleted, if it can't.
pub fn undeletable(s: &Session, id: NodeId) -> Option<&'static str> {
    if id == s.doc.display {
        return Some("The Camera node shows the scene; it can't be deleted");
    }
    if s.doc.layers.iter().any(|l| l.peg == id) {
        return Some(
            "This is a layer's own peg: delete the layer to remove it, or add another peg",
        );
    }
    if matches!(
        s.doc.graph.node(id).map(|n| &n.kind),
        Some(NodeKind::Drawing { .. })
    ) && s.layer_count() <= 1
    {
        return Some("A scene needs at least one layer");
    }
    None
}

/// Delete nodes, as one undo step. Pegs, Mesh Warps and effects are
/// pulled out of their chains, which close up behind them; a Drawing
/// node takes its layer with it. Returns how many were deleted (a note
/// says why any couldn't be).
pub fn delete_nodes(s: &mut Session, ids: &[NodeId]) -> usize {
    let mut why = None;
    let mut ids: Vec<NodeId> = ids
        .iter()
        .copied()
        .filter(|&id| match undeletable(s, id) {
            Some(reason) => {
                why = Some(reason);
                false
            }
            None => s.doc.graph.node(id).is_some(),
        })
        .collect();
    ids.sort();
    ids.dedup();
    // Keep at least one layer.
    let mut layers: Vec<usize> = ids
        .iter()
        .filter_map(|&id| s.doc.layers.iter().position(|l| l.node == id))
        .collect();
    while !layers.is_empty() && layers.len() >= s.layer_count() {
        let keep = layers.pop().unwrap_or(0);
        ids.retain(|&id| s.doc.layers.get(keep).is_none_or(|l| l.node != id));
        why = Some("A scene needs at least one layer");
    }
    let mut edits = Vec::new();
    // The other nodes: pulled out of a scratch copy one by one, so their
    // chains heal around each other.
    let mut scratch = s.doc.graph.clone();
    let others: Vec<NodeId> = ids
        .iter()
        .copied()
        .filter(|id| !s.doc.layers.iter().any(|l| l.node == *id))
        .collect();
    for &id in &others {
        let after = detached_links(&scratch, id);
        scratch.replace_links(after);
        scratch.remove(id);
    }
    if !others.is_empty() {
        edits.push(Edit::RewireNodes {
            before: s.doc.graph.links().to_vec(),
            after: scratch.links().to_vec(),
            was_custom: s.doc.custom_wiring,
        });
        for &id in &others {
            if let Some(node) = s.doc.graph.node(id).cloned() {
                edits.push(Edit::RemoveNode {
                    id,
                    node,
                    position: s.doc.node_positions.get(&id).copied().unwrap_or([0.0, 0.0]),
                });
            }
        }
    }
    let mut layers: Vec<usize> = ids
        .iter()
        .filter_map(|&id| s.doc.layers.iter().position(|l| l.node == id))
        .collect();
    layers.sort_unstable();
    for &i in layers.iter().rev() {
        if let Some(snap) = s.doc.snapshot_layer(i) {
            edits.push(Edit::RemoveLayer(Box::new(snap)));
        }
    }
    let n = others.len() + layers.len();
    if n > 0 {
        let name = if n == 1 {
            "Delete node"
        } else {
            "Delete nodes"
        };
        s.history.apply(&mut s.doc, name, edits);
        if s.selected_node.is_some_and(|id| ids.contains(&id)) {
            s.selected_node = None;
        }
        s.clamp_selection();
        s.fit_tool_to_context();
    }
    if let Some(why) = why {
        s.note(why);
    }
    n
}

struct PropertyDraft {
    id: NodeId,
    scene: String,
    version: u64,
    frame: u32,
    initial: Node,
    initial_fov: Option<f32>,
    fov: Option<f32>,
    initial_motion: Option<symphony_core::doc::CameraMotion>,
    motion: Option<symphony_core::doc::CameraMotion>,
    initial_camera: Option<symphony_core::camera::CameraSettings>,
    camera: Option<symphony_core::camera::CameraSettings>,
    node: Node,
    bone_thumb: Option<Option<egui::TextureHandle>>,
}

impl PropertyDraft {
    fn new(s: &Session, id: NodeId) -> Option<Self> {
        let mut node = s.doc.graph.node_at_frame(id, s.frame)?;
        node.name = node_name(&node).to_owned();
        let fov = (id == s.doc.display).then(|| s.doc.camera_fov.at(s.frame));
        let motion = (id == s.doc.display).then(|| s.doc.camera_motion.clone());
        let camera = (id == s.doc.display).then(|| s.doc.camera.clone());
        Some(Self {
            id,
            scene: s.key.clone(),
            version: s.doc.version,
            frame: s.frame,
            initial: node.clone(),
            initial_fov: fov,
            fov,
            initial_motion: motion.clone(),
            motion,
            initial_camera: camera.clone(),
            camera,
            node,
            bone_thumb: None,
        })
    }
}

const W: f32 = 136.0;
const H: f32 = 36.0;
const GRID: f32 = 24.0;

pub fn kind_label(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::Drawing { .. } => "Drawing",
        // Likewise a peg with a motion comes as that motion (Spring, Follow
        // and Look at aren't in the library: a peg with one is a Peg).
        NodeKind::Peg(p) if p.motions.first().is_some_and(is_library_motion) => p.motions[0].name(),
        NodeKind::Peg(_) => "Peg",
        NodeKind::Skeleton(_) => "Skeleton",
        NodeKind::Bone(_) => "Bone",
        NodeKind::MeshWarp(_) => "Mesh Warp",
        NodeKind::Composite => "Combine",
        NodeKind::Display => "Camera",
        NodeKind::Write => "Write",
        NodeKind::Chart(_) => "Smart Chart",
        NodeKind::Effect(Effect::Mask { .. }) => "Mask",
        NodeKind::Effect(Effect::Blur { .. }) => "Blur",
        NodeKind::Effect(Effect::Time { .. }) => "Time",
        NodeKind::Effect(Effect::Texture { .. }) => "Texture",
        NodeKind::Effect(Effect::Grain { .. }) => "Grain",
        NodeKind::Effect(Effect::Opacity { .. }) => "Opacity",
        NodeKind::Effect(Effect::Blend { .. }) => "Blend Modes",
        NodeKind::Effect(Effect::Filter { filter, .. }) => filter.title(),
        NodeKind::Code(_) => "Code",
        NodeKind::Gradient(_) => "Gradient",
    }
}

/// A new filter node at its starting settings.
pub fn filter_node(filter: Filter) -> NodeKind {
    NodeKind::Effect(Effect::Filter {
        filter,
        invert_matte: false,
    })
}

fn effect_nodes() -> impl Iterator<Item = NodeKind> {
    [
        NodeKind::Effect(Effect::Mask { inverted: false }),
        NodeKind::Effect(Effect::Blur {
            radius: 12.0,
            mode: BlurMode::Gaussian,
        }),
        NodeKind::Effect(Effect::Texture {
            pattern: symphony_core::graph::Surface::Paper,
            mode: BlendMode::Multiply,
            amount: 0.32,
            size: 3.,
        }),
        NodeKind::Effect(Effect::Grain {
            amount: 0.16,
            seed: 0,
        }),
        NodeKind::Gradient(Default::default()),
        NodeKind::Effect(Effect::Opacity { amount: 0.5 }),
        NodeKind::Effect(Effect::Blend {
            mode: BlendMode::Multiply,
            amount: 1.0,
        }),
        NodeKind::Effect(Effect::Time { step: 2, offset: 0 }),
    ]
    .into_iter()
    .chain(Filter::ALL.map(filter_node))
}

/// A motion the library has a peg for (not Spring, Follow, Look at or
/// Code, which need more than the defaults): a peg with one first goes
/// by its name.
fn is_library_motion(m: &symphony_core::motion::Motion) -> bool {
    !m.is_linked() && !matches!(m.kind, MotionKind::Code(_))
}

/// A peg that moves by itself with one motion (the library's Shake,
/// Orbit, Bounce, Pendulum and Spin).
pub fn motion_pegs() -> impl Iterator<Item = NodeKind> {
    symphony_core::motion::Motion::defaults()
        .into_iter()
        .map(|m| {
            NodeKind::Peg(symphony_core::graph::PegParams {
                motions: vec![m],
                ..Default::default()
            })
        })
}

pub fn addable_nodes() -> impl Iterator<Item = NodeKind> {
    [NodeKind::Peg(Default::default())]
        .into_iter()
        .chain(motion_pegs())
        .chain([
            NodeKind::Skeleton(Default::default()),
            mesh_warp(1920, 1080),
            NodeKind::Composite,
            NodeKind::Write,
            code_node(symphony_code::TEMPLATE),
        ])
        .chain(effect_nodes())
}

/// A code node with `source`, at its uniforms' defaults.
pub fn code_node(source: &str) -> NodeKind {
    NodeKind::Code(Box::new(symphony_core::graph::CodeNode {
        source: source.to_owned(),
        ..Default::default()
    }))
}

/// A new Mesh Warp: a 4 x 4 grid over the whole stage (`w` x `h`).
pub fn mesh_warp(w: u32, h: u32) -> NodeKind {
    NodeKind::MeshWarp(Box::new(symphony_core::warp::MeshWarp::new(
        4, 4, 0.0, 0.0, w as f32, h as f32,
    )))
}

/// A Mesh Warp from search or a menu, sized to this scene's stage.
fn fit_to_stage(s: &Session, kind: NodeKind) -> NodeKind {
    match kind {
        NodeKind::MeshWarp(_) => mesh_warp(s.doc.settings.width, s.doc.settings.height),
        other => other,
    }
}

pub(super) fn node_name(node: &Node) -> &str {
    match (&node.kind, node.name.as_str()) {
        (NodeKind::Display, "Display") => "Camera",
        (NodeKind::Composite, "Composite") => "Combine",
        _ => &node.name,
    }
}

pub fn add_from_search(s: &mut Session, state: &mut NodeViewState, kind: NodeKind) {
    let kind = fit_to_stage(s, kind);
    // A Smart Chart stands on its own (nothing is wired to it): it's
    // selected with the Transform tool, so the next click on the canvas
    // places its first point.
    let chart = matches!(kind, NodeKind::Chart(_));
    // A Mesh Warp found by search bends the selected layer straight away.
    if matches!(kind, NodeKind::MeshWarp(_)) {
        if let Some(node) = s.doc.layers.get(s.selected).map(|l| l.node) {
            insert_near(s, node, kind);
            return;
        }
    }
    // An effect found by search applies to the selected layer straight
    // away: it goes between that layer's drawing node and where its image
    // went, so typing "subtract" is enough.
    if let NodeKind::Effect(_) = kind {
        if insert_after_selected_layer(s, state, kind.clone()) {
            return;
        }
    }
    let x = (s.doc.layers.len().saturating_sub(1) as f32 / 2.0 + 1.0) * (W + 26.0);
    let mut y = 105.0;
    while s
        .doc
        .node_positions
        .values()
        .any(|p| (p[0] - x).abs() < W && (p[1] - y).abs() < H + 10.0)
    {
        y += H + 20.0;
    }
    add_node(s, kind, [x, y]);
    state.pan = Vec2::new(-x, (105.0 - y).min(0.0));
    if chart {
        s.fit_tool_to_context();
    }
}

/// A new, empty Smart Chart.
pub fn smart_chart() -> NodeKind {
    NodeKind::Chart(Box::default())
}

/// Insert an effect node after the selected layer's drawing node, in one
/// undo step. False when that layer has no wired drawing node.
fn insert_after_selected_layer(s: &mut Session, state: &mut NodeViewState, kind: NodeKind) -> bool {
    let Some((column, drawing)) = s.doc.layers.get(s.selected).map(|l| (l.column, l.node)) else {
        return false;
    };
    let Some(old) = s
        .doc
        .graph
        .links()
        .iter()
        .find(|l| l.from == drawing)
        .copied()
    else {
        return false;
    };
    let id = s.doc.graph.next_id();
    let at = s
        .doc
        .node_positions
        .get(&drawing)
        .copied()
        .unwrap_or([0.0, 0.0]);
    let position = [at[0], at[1] + H + 30.0];
    let before = s.doc.graph.links().to_vec();
    let mut after: Vec<Link> = before.iter().filter(|l| **l != old).copied().collect();
    after.push(Link {
        from: drawing,
        to: id,
        port: 0,
    });
    after.push(Link { from: id, ..old });
    let label = kind_label(&kind);
    let layer = s
        .doc
        .xsheet
        .column(column)
        .map_or_else(|| "the layer".to_owned(), |c| c.name.clone());
    let was_custom = s.doc.custom_wiring;
    s.history.apply(
        &mut s.doc,
        "Add node",
        vec![
            Edit::AddNode {
                id,
                node: Node {
                    name: label.into(),
                    kind,
                    enabled: true,
                },
                position,
            },
            Edit::RewireNodes {
                before,
                after,
                was_custom,
            },
        ],
    );
    s.select_graph_node(id, true);
    state.pan = Vec2::new(-position[0], (105.0 - position[1]).min(0.0));
    s.notice = Some(format!("Added {label} to {layer}"));
    true
}

/// Add a node next to `target` in the nearest place in the hierarchy that
/// fits, in one undo step: a peg becomes the target's new parent (between
/// it and its old one); an effect or composite goes after the drawing the
/// target leads to (between it and where its image went). Anything else,
/// or a target with no such place, is added unconnected beside it.
pub fn insert_near(s: &mut Session, target: NodeId, kind: NodeKind) {
    let graph = &s.doc.graph;
    let kind_of = |id: NodeId| graph.node(id).map(|n| n.kind.clone());
    let at = s
        .doc
        .node_positions
        .get(&target)
        .copied()
        .unwrap_or([0.0, 0.0]);
    // (link to replace, its source, its destination) for the new node.
    let splice: Option<(Option<Link>, Option<NodeId>, Input)> = match &kind {
        NodeKind::Peg(_) | NodeKind::MeshWarp(_)
            if matches!(
                kind_of(target),
                Some(NodeKind::Drawing { .. } | NodeKind::Peg(_) | NodeKind::MeshWarp(_))
            ) =>
        {
            let parent = graph.input(target, 0);
            let old = parent.map(|from| Link {
                from,
                to: target,
                port: 0,
            });
            Some((old, parent, (target, 0)))
        }
        NodeKind::Effect(_) | NodeKind::Composite => {
            // From a peg, go down to the drawing it carries.
            let mut src = target;
            let mut guard = 0;
            while matches!(kind_of(src), Some(NodeKind::Peg(_))) && guard < 32 {
                guard += 1;
                match graph.links().iter().find(|l| l.from == src && l.port == 0) {
                    Some(l) => src = l.to,
                    None => break,
                }
            }
            graph
                .links()
                .iter()
                .find(|l| l.from == src)
                .copied()
                .map(|old| (Some(old), Some(src), (old.to, old.port)))
        }
        _ => None,
    };
    let Some((old, from, to)) = splice else {
        add_node(s, kind, [at[0] + W + 30.0, at[1]]);
        return;
    };
    let id = s.doc.graph.next_id();
    let position = if matches!(kind, NodeKind::Peg(_) | NodeKind::MeshWarp(_)) {
        [at[0], at[1] - (H + 30.0)]
    } else {
        [at[0], at[1] + H + 30.0]
    };
    let position = free_spot(s, position, W);
    let before = s.doc.graph.links().to_vec();
    let mut after: Vec<Link> = before
        .iter()
        .filter(|l| Some(**l) != old && (l.to, l.port) != to)
        .copied()
        .collect();
    if let Some(from) = from {
        after.push(Link {
            from,
            to: id,
            port: 0,
        });
    }
    after.push(Link {
        from: id,
        to: to.0,
        port: to.1,
    });
    let label = kind_label(&kind);
    let was_custom = s.doc.custom_wiring;
    s.history.apply(
        &mut s.doc,
        "Add node",
        vec![
            Edit::AddNode {
                id,
                node: Node {
                    name: label.into(),
                    kind,
                    enabled: true,
                },
                position,
            },
            Edit::RewireNodes {
                before,
                after,
                was_custom,
            },
        ],
    );
    s.select_graph_node(id, true);
}

fn add_node(s: &mut Session, kind: NodeKind, position: [f32; 2]) {
    if matches!(kind, NodeKind::Skeleton(_) | NodeKind::Bone(_)) {
        add_rig_node(s, kind, position);
        return;
    }
    // Placed clear of the others from the start (one undo step).
    let position = free_spot(s, position, W);
    let id = s.doc.graph.next_id();
    let name = if matches!(kind, NodeKind::Chart(_)) {
        unique_name(s, kind_label(&kind))
    } else {
        kind_label(&kind).into()
    };
    // A new chart takes the next colour in the chart order, so a habit
    // (head first, then torso...) gives the same colours in every scene.
    let mut kind = kind;
    if let NodeKind::Chart(chart) = &mut kind {
        if chart.colour.is_none() {
            chart.colour = Some(super::chart_edit::next_colour(&s.doc.graph));
        }
    }
    s.history.apply(
        &mut s.doc,
        "Add node",
        vec![Edit::AddNode {
            id,
            node: Node {
                name,
                kind,
                enabled: true,
            },
            position,
        }],
    );
    s.select_graph_node(id, true);
}

/// `base`, or `base 2`, `base 3`... when a node already has that name, so
/// several charts are told apart in the Timeline and search.
fn unique_name(s: &Session, base: &str) -> String {
    let taken = |name: &str| s.doc.graph.nodes().any(|(_, n)| n.name == name);
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|i| format!("{base} {i}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| base.to_owned())
}

/// Add `bone` under `parent` (a Skeleton or a bone), connected, as one
/// undo step; it's selected. For growing bones in the setup view.
pub fn add_bone_under(
    s: &mut Session,
    parent: NodeId,
    bone: symphony_core::rig::Bone,
) -> Option<NodeId> {
    if !matches!(
        s.doc.graph.node(parent).map(|n| &n.kind),
        Some(NodeKind::Skeleton(_) | NodeKind::Bone(_))
    ) {
        return None;
    }
    let id = s.doc.graph.next_id();
    let near = s
        .doc
        .node_positions
        .get(&parent)
        .copied()
        .unwrap_or([0.0, 0.0]);
    let position = free_spot(s, [near[0], near[1] + H + 28.0], W);
    let before = s.doc.graph.links().to_vec();
    let mut after = before.clone();
    after.push(Link {
        from: parent,
        to: id,
        port: 0,
    });
    let was_custom = s.doc.custom_wiring;
    s.history.apply(
        &mut s.doc,
        "Grow bone",
        vec![
            Edit::AddNode {
                id,
                node: Node {
                    name: "Bone".into(),
                    kind: NodeKind::Bone(bone),
                    enabled: true,
                },
                position,
            },
            Edit::RewireNodes {
                before,
                after,
                was_custom,
            },
        ],
    );
    s.select_graph_node(id, true);
    Some(id)
}

fn add_rig_node(s: &mut Session, kind: NodeKind, position: [f32; 2]) {
    let parent = selected_node(s).filter(|&id| {
        matches!(kind, NodeKind::Bone(_))
            && s.doc
                .graph
                .node(id)
                .is_some_and(|node| matches!(node.kind, NodeKind::Skeleton(_) | NodeKind::Bone(_)))
    });
    let first = s.doc.graph.next_id();
    let position = free_spot(s, position, W);
    let mut edits = Vec::new();
    let make_node = |id, kind: NodeKind, position| Edit::AddNode {
        id,
        node: Node {
            name: kind_label(&kind).into(),
            kind,
            enabled: true,
        },
        position,
    };
    let (parent, bone) = if let Some(parent) = parent {
        (parent, first)
    } else {
        edits.push(make_node(
            first,
            NodeKind::Skeleton(Default::default()),
            position,
        ));
        (first, NodeId(first.0 + 1))
    };
    let bone_at = if first == bone {
        position
    } else {
        free_spot_with(
            s,
            [position[0], position[1] + H + 28.0],
            W,
            Some((first, position)),
        )
    };
    edits.push(make_node(bone, NodeKind::Bone(Default::default()), bone_at));
    let before = s.doc.graph.links().to_vec();
    let mut after = before.clone();
    after.push(Link {
        from: parent,
        to: bone,
        port: 0,
    });
    edits.push(Edit::RewireNodes {
        before,
        after,
        was_custom: s.doc.custom_wiring,
    });
    s.history.apply(
        &mut s.doc,
        if first == bone {
            "Add bone"
        } else {
            "Add skeleton"
        },
        edits,
    );
    s.select_graph_node(bone, true);
}

pub fn smart_joint_label(s: &Session, id: NodeId) -> Option<&'static str> {
    let bone = s.doc.graph.bone(id)?;
    if s.doc.graph.parent_bone(id).is_some() && bone.smart.is_some() {
        Some("Remove smart joint")
    } else if s.doc.graph.can_make_smart(id) {
        Some("Make smart joint")
    } else {
        None
    }
}

pub fn toggle_smart_joint(s: &mut Session, id: NodeId) {
    use symphony_core::{anim::Value, rig::SmartJoint};
    let Some(label) = smart_joint_label(s, id) else {
        return;
    };
    let Some(before) = s.doc.graph.node(id).cloned() else {
        return;
    };
    let mut after = before.clone();
    let NodeKind::Bone(bone) = &mut after.kind else {
        return;
    };
    if bone.smart.is_some() {
        bone.smart = None;
    } else {
        let Some(pose) = s.doc.graph.bone_pose(id, s.frame) else {
            return;
        };
        let Some(basis) = s
            .doc
            .graph
            .smart_target_basis(id, s.frame)
            .and_then(|m| m.inverse())
        else {
            return;
        };
        let (x, y) = pose.tip();
        let (x, y) = basis.apply(x, y);
        let angle = bone.rest_angle + bone.rotation.at(s.frame);
        bone.smart = Some(SmartJoint {
            target: [Value::Constant(x), Value::Constant(y)],
            flip: angle.to_radians().sin() < 0.0,
        });
    }
    s.history.apply(
        &mut s.doc,
        label,
        vec![Edit::SetNodeProperties { id, before, after }],
    );
    s.select_graph_node(id, true);
}

fn open_properties(s: &Session, state: &mut NodeViewState, id: NodeId) {
    if state.properties.as_ref().is_none_or(|draft| draft.id != id) {
        state.properties = PropertyDraft::new(s, id);
    }
    state.properties_open = true;
}

pub fn selected_node(s: &Session) -> Option<NodeId> {
    s.selected_node
        .filter(|&id| s.doc.graph.node(id).is_some())
        .or_else(|| s.doc.layers.get(s.selected).map(|layer| layer.node))
}

pub fn set_selected_key(s: &mut Session, delete: bool) {
    if let Some(mut draft) = selected_node(s).and_then(|id| PropertyDraft::new(s, id)) {
        apply_properties(s, &mut draft, !delete, delete);
    }
}

pub fn selected_has_key(s: &Session) -> bool {
    selected_node(s).is_some_and(|id| s.doc.graph.has_key(id, s.frame))
}

pub fn show_selected_properties(s: &Session, state: &mut NodeViewState) {
    if let Some(id) = selected_node(s) {
        open_properties(s, state, id);
    }
}

/// The Camera node's properties, wherever the Node view is.
pub fn show_camera_properties(s: &mut Session, state: &mut NodeViewState) {
    // The properties follow the selected node.
    s.select_graph_node(s.doc.display, false);
    open_properties(s, state, s.doc.display);
}

pub fn reset_view(state: &mut NodeViewState) {
    state.pan = Vec2::ZERO;
    state.zoom = None;
    state.anchor_x = None;
}

pub fn show_render_preview(state: &mut NodeViewState) {
    state.preview_open = true;
    state.preview = None;
}

fn sync_properties(s: &Session, state: &mut NodeViewState) {
    if let Some(id) = selected_node(s) {
        if state.properties.as_ref().is_none_or(|draft| {
            draft.id != id
                || draft.scene != s.key
                || draft.frame != s.frame
                || draft.version != s.doc.version
        }) {
            state.properties = PropertyDraft::new(s, id);
        }
    } else {
        state.properties = None;
    }
}

pub fn inspector(ui: &mut egui::Ui, s: &mut Session, state: &mut NodeViewState) {
    sync_properties(s, state);
    let bones = state.setup.selected_bones(s);
    if let Some(draft) = &mut state.properties {
        inspector_content(ui, s, draft, &bones);
    } else {
        egui::Frame::new()
            .inner_margin(theme::CARD_PAD)
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("Select a node to see its properties.")
                        .color(theme::TEXT_SECONDARY),
                );
            });
    }
}

fn inspector_content(
    ui: &mut egui::Ui,
    s: &mut Session,
    draft: &mut PropertyDraft,
    bones: &[NodeId],
) {
    let pinned = ui.available_height() >= 172.;
    let batch = bones.len() > 1;
    if pinned {
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(theme::CARD_PAD, 6))
            .show(ui, |ui| {
                ui.push_id(("name", draft.id), |ui| property_identity(ui, draft, bones));
            });
    }
    egui::ScrollArea::vertical()
        .id_salt(("inspector", &s.key, draft.id.0, batch))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut margin = egui::Margin::same(theme::CARD_PAD);
            if pinned {
                margin.top = 0;
            }
            egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                if !pinned {
                    ui.push_id(("name", draft.id), |ui| property_identity(ui, draft, bones));
                }
                if batch {
                    bone_batch_form(ui, s, bones);
                } else {
                    ui.push_id(draft.id, |ui| property_form(ui, s, draft));
                }
            });
        });
}

fn property_heading(ui: &mut egui::Ui, label: &str) {
    form::heading(ui, label);
}

/// Share the value column at normal widths and stack the field in narrow docks.
/// A filter's settings (Harmony's Layer Properties names), then its matte.
fn filter_form(ui: &mut egui::Ui, filter: &mut Filter, invert_matte: &mut bool) {
    fn slider(
        ui: &mut egui::Ui,
        value: &mut f32,
        range: std::ops::RangeInclusive<f32>,
        step: f64,
        text: &str,
        suffix: &str,
    ) -> egui::Response {
        form::slider_row(
            ui,
            text,
            None,
            egui::Slider::new(value, range).step_by(step).suffix(suffix),
        )
    }
    let radius = |ui: &mut egui::Ui, r: &mut f32| slider(ui, r, 0.0..=128.0, 0.1, "Radius", " px");
    match filter {
        Filter::ColourScale {
            red,
            green,
            blue,
            alpha,
        } => {
            slider(ui, red, 0.0..=4.0, 0.01, "Red", "×");
            slider(ui, green, 0.0..=4.0, 0.01, "Green", "×");
            slider(ui, blue, 0.0..=4.0, 0.01, "Blue", "×");
            slider(ui, alpha, 0.0..=4.0, 0.01, "Alpha", "×");
        }
        Filter::HueSaturation {
            hue,
            saturation,
            lightness,
            colourize,
        } => {
            ui.checkbox(colourize, "Colourize").on_hover_text(
                "Turn the image grey, then tint it with one colour made from the values below.",
            );
            if *colourize {
                slider(ui, hue, 0.0..=360.0, 1.0, "Hue", "°");
                slider(ui, saturation, 0.0..=100.0, 1.0, "Saturation", "");
            } else {
                slider(ui, hue, -360.0..=360.0, 1.0, "Hue", "°");
                slider(ui, saturation, -100.0..=100.0, 1.0, "Saturation", "");
            }
            slider(ui, lightness, -100.0..=100.0, 1.0, "Lightness", "");
        }
        Filter::BrightnessContrast {
            brightness,
            contrast,
        } => {
            slider(ui, brightness, -100.0..=100.0, 1.0, "Brightness", "");
            slider(ui, contrast, -100.0..=100.0, 1.0, "Contrast", "");
        }
        Filter::Contrast {
            mid_point,
            dark,
            bright,
        } => {
            slider(ui, mid_point, 0.0..=1.0, 0.01, "Mid Point", "");
            slider(ui, dark, 0.0..=4.0, 0.01, "Dark Pixel Adjustment", "");
            slider(ui, bright, 0.0..=4.0, 0.01, "Bright Pixel Adjustment", "");
            hint(
                ui,
                "1 changes nothing. Less than 1 brightens, more than 1 darkens.",
            );
        }
        Filter::Gamma {
            rgb,
            red,
            green,
            blue,
            alpha,
        } => {
            slider(ui, rgb, 0.05..=4.0, 0.01, "RGB Gamma", "");
            slider(ui, red, 0.05..=4.0, 0.01, "Red Gamma", "");
            slider(ui, green, 0.05..=4.0, 0.01, "Green Gamma", "");
            slider(ui, blue, 0.05..=4.0, 0.01, "Blue Gamma", "");
            slider(ui, alpha, 0.05..=4.0, 0.01, "Alpha Gamma", "");
        }
        Filter::Greyscale {
            percent,
            matte_output,
        } => {
            slider(ui, percent, 0.0..=100.0, 1.0, "Percent", "%");
            ui.checkbox(matte_output, "Matte Output").on_hover_text(
                "Keep the colours; the darker a pixel, the more see-through it gets.",
            );
        }
        Filter::Negate {
            colour,
            alpha,
            clamp_to_alpha,
        } => {
            ui.checkbox(colour, "Negate Colour");
            ui.checkbox(alpha, "Negate Alpha");
            ui.checkbox(clamp_to_alpha, "Negate Colour Clamp to Alpha")
                .on_hover_text("Invert colour only inside the artwork's shape.");
        }
        Filter::Levels {
            input_black,
            input_white,
            gamma,
            output_black,
            output_white,
        } => {
            slider(ui, input_black, 0.0..=1.0, 0.005, "Input Black", "");
            slider(ui, input_white, 0.0..=1.0, 0.005, "Input White", "");
            slider(ui, gamma, 0.05..=4.0, 0.01, "Gamma", "");
            slider(ui, output_black, 0.0..=1.0, 0.005, "Output Black", "");
            slider(ui, output_white, 0.0..=1.0, 0.005, "Output White", "");
        }
        Filter::Glow {
            radius: r,
            colour,
            source_colour,
            multiplicative,
            intensity,
        }
        | Filter::Shadow {
            radius: r,
            colour,
            source_colour,
            multiplicative,
            intensity,
        } => {
            radius(ui, r);
            ui.checkbox(source_colour, "Use Source Colour")
                .on_hover_text("Use the artwork's own colours instead of the colour below.");
            if !*source_colour {
                property_row(ui, "Colour", |ui| super::colour_picker::swatch(ui, colour));
            }
            ui.checkbox(multiplicative, "Multiplicative")
                .on_hover_text("Multiply onto what's behind, which intensifies the effect.");
            slider(ui, intensity, 0.0..=1.0, 0.01, "Intensity", "");
            hint(
                ui,
                "Connect the drawing to the composite a second time to see it over this.",
            );
        }
        Filter::Median { radius } => {
            slider(ui, radius, 0.0..=16.0, 0.5, "Radius", " px");
        }
        Filter::Pixelate { factor } => {
            form::slider_row(
                ui,
                "Factor",
                None,
                egui::Slider::new(factor, 0.001..=1.0).logarithmic(true),
            );
            hint(ui, "The tile size, as a share of the picture's width.");
        }
        Filter::UnsharpMask {
            amount,
            radius,
            threshold,
        } => {
            slider(ui, amount, 0.0..=500.0, 1.0, "Amount", "%");
            slider(ui, radius, 0.0..=100.0, 0.1, "Radius", " px");
            slider(ui, threshold, 0.0..=255.0, 1.0, "Threshold", "");
        }
        Filter::LuminanceThreshold {
            threshold,
            soften,
            gamma,
            greyscale_matte,
        } => {
            slider(ui, threshold, 0.0..=1.0, 0.01, "Threshold", "");
            ui.checkbox(soften, "Soften Colours");
            slider(ui, gamma, 0.05..=4.0, 0.01, "Gamma Correction", "");
            ui.checkbox(greyscale_matte, "Output Greyscale Matte");
        }
        Filter::Bloom {
            threshold,
            soften,
            gamma,
            radius: r,
            composite,
            mode,
        } => {
            slider(ui, threshold, 0.0..=1.0, 0.01, "Threshold", "");
            ui.checkbox(soften, "Soften Colours");
            slider(ui, gamma, 0.05..=4.0, 0.01, "Gamma Correction", "");
            radius(ui, r);
            ui.checkbox(composite, "Composite with Source Image");
            if *composite {
                egui::ComboBox::from_label("Blend Mode")
                    .selected_text(mode.title())
                    .show_ui(ui, |ui| {
                        for m in BlendMode::ALL {
                            ui.selectable_value(mode, m, m.title());
                        }
                    });
            }
        }
        Filter::ChannelSwap {
            red,
            green,
            blue,
            alpha,
        } => {
            for (label, ch) in [
                ("Red Channel From", red),
                ("Green Channel From", green),
                ("Blue Channel From", blue),
                ("Alpha Channel From", alpha),
            ] {
                property_row(ui, label, |ui| {
                    egui::ComboBox::from_id_salt(label)
                        .selected_text(ch.title())
                        .show_ui(ui, |ui| {
                            for c in Channel::ALL {
                                ui.selectable_value(ch, c, c.title());
                            }
                        });
                });
            }
        }
        Filter::ChannelSelector {
            red,
            green,
            blue,
            alpha,
        } => {
            ui.checkbox(red, "Red");
            ui.checkbox(green, "Green");
            ui.checkbox(blue, "Blue");
            ui.checkbox(alpha, "Alpha").on_hover_text(
                "Off: the image lands as if its alpha were red + green + blue, like a light.",
            );
        }
        Filter::ColourBanding { bands } => {
            for (i, band) in bands.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.label(
                        egui::RichText::new(format!("Colour {}", i + 1))
                            .color(theme::TEXT_SECONDARY),
                    );
                    slider(ui, &mut band.threshold, 0.0..=100.0, 1.0, "Threshold", "");
                    property_row(ui, "Colour", |ui| {
                        super::colour_picker::swatch(ui, &mut band.colour)
                    });
                    slider(ui, &mut band.blur, 0.0..=64.0, 0.1, "Blur", " px");
                });
            }
            hint(
                ui,
                "A colour covers parts at least as bright as its threshold. 100 leaves it out.",
            );
        }
        Filter::ChromaKeying {
            colour,
            black_point,
            white_point,
            blur_passes,
            adjacent_pixels,
            threshold_matte,
            threshold,
        } => {
            property_row(ui, "Colour", |ui| super::colour_picker::swatch(ui, colour));
            slider(ui, black_point, 0.0..=1.0, 0.01, "Black Point", "")
                .on_hover_text("Higher keys out more, pulling the edge in.");
            slider(ui, white_point, 0.0..=1.0, 0.01, "White Point", "")
                .on_hover_text("Higher keys out less, keeping more of the edge.");
            slider(ui, blur_passes, 0.0..=10.0, 1.0, "Blur Passes", "");
            slider(
                ui,
                adjacent_pixels,
                0.0..=10.0,
                0.5,
                "Adjacent Pixels per Pass",
                " px",
            );
            ui.checkbox(threshold_matte, "Threshold Matte")
                .on_hover_text("Key out everything within the threshold, with a hard edge.");
            if *threshold_matte {
                slider(ui, threshold, 0.0..=1.0, 0.01, "Threshold", "");
            }
            hint(
                ui,
                "Set the colour to the background's own, with the dropper.",
            );
        }
        Filter::IncreaseOpacity { factor } => {
            slider(ui, factor, 1.0..=100.0, 0.1, "Factor", "×");
        }
        Filter::RemoveTransparency { threshold } => {
            slider(ui, threshold, 0.0..=255.0, 1.0, "Threshold", "");
            hint(ui, "Alpha above this turns solid; the rest turns clear.");
        }
        Filter::MatteResize { radius } => {
            slider(ui, radius, -64.0..=64.0, 0.5, "Radius", " px");
            hint(ui, "Positive grows the shape, negative shrinks it.");
        }
        Filter::Dither {
            magnitude,
            correlate,
        } => {
            slider(ui, magnitude, 0.0..=4.0, 0.01, "Magnitude", "");
            ui.checkbox(correlate, "Correlate")
                .on_hover_text("Change red, green and blue together, for truer colour.");
        }
        Filter::Outline {
            width,
            colour,
            outline_only,
        } => {
            slider(ui, width, 0.0..=64.0, 0.5, "Width", " px");
            property_row(ui, "Colour", |ui| super::colour_picker::swatch(ui, colour));
            ui.checkbox(outline_only, "Outline Only")
                .on_hover_text("Leave only the line, without the artwork inside.");
        }
        Filter::Posterize { levels } => {
            slider(ui, levels, 2.0..=64.0, 1.0, "Levels", "");
        }
        Filter::GradientMap {
            shadows,
            highlights,
            amount,
        } => {
            property_row(ui, "Shadows", |ui| {
                super::colour_picker::swatch(ui, shadows)
            });
            property_row(ui, "Highlights", |ui| {
                super::colour_picker::swatch(ui, highlights)
            });
            slider(ui, amount, 0.0..=1.0, 0.01, "Amount", "");
        }
        Filter::Vignette {
            amount,
            size,
            softness,
            colour,
        } => {
            slider(ui, amount, 0.0..=1.0, 0.01, "Amount", "");
            slider(ui, size, 0.0..=1.5, 0.01, "Size", "");
            slider(ui, softness, 0.0..=1.5, 0.01, "Softness", "");
            property_row(ui, "Colour", |ui| super::colour_picker::swatch(ui, colour));
            hint(
                ui,
                "Put it after the scene's last Composite to shade the whole picture.",
            );
        }
        Filter::ChromaticAberration { amount, angle } => {
            slider(ui, amount, 0.0..=64.0, 0.1, "Amount", " px");
            slider(ui, angle, -180.0..=180.0, 1.0, "Angle", "°");
        }
        Filter::Halftone {
            size,
            angle,
            colour,
            source_colour,
        } => {
            slider(ui, size, 2.0..=64.0, 0.5, "Size", " px");
            slider(ui, angle, -90.0..=90.0, 1.0, "Angle", "°");
            ui.checkbox(source_colour, "Use Source Colour")
                .on_hover_text("Dots in the artwork's own colours.");
            if !*source_colour {
                property_row(ui, "Colour", |ui| super::colour_picker::swatch(ui, colour));
            }
        }
        Filter::FindEdges { strength, colour } => {
            slider(ui, strength, 0.0..=4.0, 0.01, "Strength", "");
            property_row(ui, "Colour", |ui| super::colour_picker::swatch(ui, colour));
        }
        Filter::Distort(d) => distort_form(ui, d),
        Filter::HeightMap(hm) => height_form(ui, hm),
    }
    ui.add_space(4.0);
    if filter.reads_matte() {
        if matches!(filter, Filter::HeightMap(_)) {
            ui.checkbox(invert_matte, "Invert Map")
                .on_hover_text("Dark parts high and bright parts low instead.");
            hint(
                ui,
                "Connect your height map to the second port: an imported picture, a \
                 drawing or a Gradient. Brighter is higher.",
            );
        } else {
            ui.checkbox(invert_matte, "Invert Matte")
                .on_hover_text("Bend through what the matte doesn't cover instead.");
            hint(
                ui,
                "Connect the shape to look through (glass, water) to the second port.",
            );
        }
        return;
    }
    ui.checkbox(invert_matte, "Invert Matte").on_hover_text(
        "With a matte on the second port: change what the matte doesn't cover instead.",
    );
    hint(
        ui,
        "Connect a matte to the second port to change only part of the image.",
    );
}

fn height_form(ui: &mut egui::Ui, hm: &mut symphony_core::height::HeightMap) {
    use symphony_core::height::{HeightOutput, HeightSource};
    let slider = |ui: &mut egui::Ui,
                  value: &mut f32,
                  range: std::ops::RangeInclusive<f32>,
                  step: f64,
                  text: &str,
                  suffix: &str| {
        form::slider_row(
            ui,
            text,
            None,
            egui::Slider::new(value, range).step_by(step).suffix(suffix),
        )
    };
    property_row(ui, "Source", |ui| {
        egui::ComboBox::from_id_salt("height-source")
            .selected_text(hm.source.title())
            .show_ui(ui, |ui| {
                for source in HeightSource::ALL {
                    ui.selectable_value(&mut hm.source, source, source.title());
                }
            });
    });
    match hm.source {
        HeightSource::Inflate | HeightSource::Bevel => {
            slider(ui, &mut hm.width, 1.0..=400.0, 0.5, "Width", " px")
                .on_hover_text("How far in from the outline the height rises.");
        }
        HeightSource::Custom => {}
        HeightSource::Estimate => {
            use symphony_assist::{depth_model, enabled, installed};
            let model = depth_model();
            // Assisted tools are marked wherever they appear (AI-POLICY).
            let state = if !enabled() {
                "Assisted: off while Use no AI is on (Preferences → Drawing). Shows \
                 Inflate until then."
            } else if !installed(model) {
                "Assisted: download the depth model in Preferences → Extra tools. Shows \
                 Inflate until then."
            } else if symphony_render::assist_pending() {
                "Assisted: working out heights on this computer…"
            } else {
                "Assisted: a downloaded model guesses height from the picture, on this \
                 computer only."
            };
            hint(ui, state);
            if installed(model) {
                hint(ui, &format!("Model: {} ({}).", model.title, model.licence));
                if !model.commercial {
                    ui.colored_label(
                        theme::STATE_DANGER,
                        "Non-commercial model: don't use this scene for paid work.",
                    );
                }
            }
            slider(ui, &mut hm.width, 1.0..=400.0, 0.5, "Width", " px")
                .on_hover_text("Inflate's width, shown until the estimate is ready.");
        }
    }
    slider(ui, &mut hm.smooth, 0.0..=64.0, 0.5, "Smooth", " px");
    form::toggle(
        ui,
        &mut hm.invert,
        "Invert",
        Some("High becomes low: dents instead of bumps."),
    );
    form::choice(
        ui,
        "Output",
        None,
        &mut hm.output,
        &HeightOutput::ALL.map(|o| (o, o.title())),
    );
    match hm.output {
        HeightOutput::Height => hint(
            ui,
            "White is high. Feed it to Refract, Variable blur or anything that takes a matte.",
        ),
        HeightOutput::Normals => {
            slider(ui, &mut hm.strength, 0.0..=10.0, 0.05, "Strength", "");
            hint(ui, "A normal map, as 3D apps read them.");
        }
        HeightOutput::Shaded => {
            slider(ui, &mut hm.strength, 0.0..=10.0, 0.05, "Strength", "")
                .on_hover_text("How steep the surface is.");
            slider(
                ui,
                &mut hm.light_angle,
                0.0..=360.0,
                1.0,
                "Light Angle",
                "°",
            )
            .on_hover_text("Where the light comes from: 0 is the right, 90 the top.");
            slider(
                ui,
                &mut hm.light_elevation,
                0.0..=90.0,
                1.0,
                "Elevation",
                "°",
            )
            .on_hover_text("0 grazes the surface, 90 shines straight down.");
            slider(ui, &mut hm.intensity, 0.0..=4.0, 0.01, "Intensity", "");
            slider(ui, &mut hm.ambient, 0.0..=1.0, 0.01, "Ambient", "")
                .on_hover_text("Light that reaches every part, even facing away.");
            property_row(ui, "Light Colour", |ui| {
                super::colour_picker::swatch(ui, &mut hm.light_colour)
            });
            slider(ui, &mut hm.bands, 0.0..=8.0, 1.0, "Bands", "")
                .on_hover_text("0: smooth shading. 2 or more: flat cel bands.");
        }
    }
}

fn distort_form(ui: &mut egui::Ui, d: &mut symphony_core::distort::Distort) {
    use symphony_core::distort::{Distort, FractalType, NoiseType};
    fn slider(
        ui: &mut egui::Ui,
        value: &mut f32,
        range: std::ops::RangeInclusive<f32>,
        step: f64,
        text: &str,
        suffix: &str,
    ) -> egui::Response {
        form::slider_row(
            ui,
            text,
            None,
            egui::Slider::new(value, range).step_by(step).suffix(suffix),
        )
    }
    fn centre(ui: &mut egui::Ui, c: &mut [f32; 2]) {
        property_row(ui, "Centre", |ui| {
            ui.add(egui::DragValue::new(&mut c[0]).prefix("X "))
                .on_hover_text("From the middle of the stage, in pixels.");
            ui.add(egui::DragValue::new(&mut c[1]).prefix("Y "));
        });
    }
    fn noise_form(ui: &mut egui::Ui, n: &mut symphony_core::distort::Noise, fractal: bool) {
        property_row(ui, "Noise Type", |ui| {
            egui::ComboBox::from_id_salt("noise-type")
                .selected_text(n.kind.title())
                .show_ui(ui, |ui| {
                    for k in NoiseType::ALL {
                        ui.selectable_value(&mut n.kind, k, k.title());
                    }
                });
        });
        if fractal {
            property_row(ui, "Fractal Type", |ui| {
                egui::ComboBox::from_id_salt("fractal-type")
                    .selected_text(n.fractal.title())
                    .show_ui(ui, |ui| {
                        for k in FractalType::ALL {
                            ui.selectable_value(&mut n.fractal, k, k.title());
                        }
                    });
            });
        }
        slider(
            ui,
            &mut n.frequency[0],
            0.01..=20.0,
            0.01,
            "Frequency X",
            "",
        );
        slider(
            ui,
            &mut n.frequency[1],
            0.01..=20.0,
            0.01,
            "Frequency Y",
            "",
        );
        property_row(ui, "Offset", |ui| {
            ui.add(egui::DragValue::new(&mut n.offset[0]).prefix("X "));
            ui.add(egui::DragValue::new(&mut n.offset[1]).prefix("Y "));
        });
        property_row(ui, "Seed", |ui| ui.add(egui::DragValue::new(&mut n.seed)));
        slider(ui, &mut n.evolution, -100.0..=100.0, 0.01, "Evolution", "");
        slider(ui, &mut n.speed, -1.0..=1.0, 0.005, "Speed", "/frame")
            .on_hover_text("Evolves the noise by itself, every frame.");
        slider(
            ui,
            &mut n.evolution_frequency,
            0.0..=4.0,
            0.01,
            "Evolution Frequency",
            "",
        )
        .on_hover_text("How much faster each finer layer changes.");
        slider(ui, &mut n.complexity, 0.0..=7.0, 0.1, "Complexity", "")
            .on_hover_text("Layers of finer detail.");
        slider(ui, &mut n.gain, 0.0..=1.0, 0.01, "Gain", "")
            .on_hover_text("How strong each finer layer is.");
        slider(ui, &mut n.sub_scaling, 1.0..=8.0, 0.01, "Sub Scaling", "")
            .on_hover_text("How much finer each layer is.");
    }
    property_row(ui, "Type", |ui| {
        egui::ComboBox::from_id_salt("distort-type")
            .selected_text(d.title())
            .show_ui(ui, |ui| {
                for choice in Distort::ALL {
                    if ui
                        .selectable_label(d.title() == choice.title(), choice.title())
                        .clicked()
                        && d.title() != choice.title()
                    {
                        *d = choice;
                    }
                }
            });
    });
    match d {
        Distort::Wave {
            amplitude,
            wavelength,
            angle,
            phase,
            speed,
        } => {
            slider(ui, amplitude, 0.0..=128.0, 0.1, "Amplitude", " px");
            slider(ui, wavelength, 2.0..=1000.0, 1.0, "Wavelength", " px");
            slider(ui, angle, -180.0..=180.0, 1.0, "Direction", "°");
            slider(ui, phase, -360.0..=360.0, 1.0, "Phase", "°");
            slider(ui, speed, -90.0..=90.0, 0.5, "Speed", "°/frame")
                .on_hover_text("Moves the waves on by itself, every frame.");
        }
        Distort::Ripple {
            amplitude,
            wavelength,
            centre: c,
            phase,
            speed,
        } => {
            slider(ui, amplitude, 0.0..=128.0, 0.1, "Amplitude", " px");
            slider(ui, wavelength, 2.0..=1000.0, 1.0, "Wavelength", " px");
            centre(ui, c);
            slider(ui, phase, -360.0..=360.0, 1.0, "Phase", "°");
            slider(ui, speed, -90.0..=90.0, 0.5, "Speed", "°/frame")
                .on_hover_text("Sends the rings outward by itself, every frame.");
        }
        Distort::Twirl {
            angle,
            radius,
            centre: c,
        } => {
            slider(ui, angle, -1080.0..=1080.0, 1.0, "Angle", "°");
            slider(ui, radius, 1.0..=2000.0, 1.0, "Radius", " px");
            centre(ui, c);
        }
        Distort::Bulge {
            amount,
            radius,
            centre: c,
        } => {
            slider(ui, amount, -0.95..=0.95, 0.01, "Amount", "")
                .on_hover_text("Positive swells out, negative pinches in.");
            slider(ui, radius, 1.0..=2000.0, 1.0, "Radius", " px");
            centre(ui, c);
        }
        Distort::Turbulence {
            amount,
            pinning,
            noise,
        } => {
            slider(ui, &mut amount[0], 0.0..=256.0, 0.5, "Amount X", " px");
            slider(ui, &mut amount[1], 0.0..=256.0, 0.5, "Amount Y", " px");
            ui.checkbox(pinning, "Pinning")
                .on_hover_text("Keep the picture's edges in place.");
            noise_form(ui, noise, true);
        }
        Distort::TurbulentNoise { noise } => {
            noise_form(ui, noise, true);
            hint(
                ui,
                "The noise fills the input's shape. Follow with Gradient Map to colour it.",
            );
        }
        Distort::Refract { intensity, height } => {
            slider(ui, intensity, 0.0..=4.0, 0.01, "Intensity", "");
            slider(ui, height, 0.0..=128.0, 0.5, "Height", " px");
        }
        Distort::Kaleidoscope {
            segments,
            angle,
            centre: c,
        } => {
            slider(ui, segments, 1.0..=16.0, 1.0, "Segments", "");
            slider(ui, angle, -180.0..=180.0, 1.0, "Angle", "°");
            centre(ui, c);
        }
    }
}

fn blur_mode_form(ui: &mut egui::Ui, mode: &mut BlurMode) {
    let slider = |ui: &mut egui::Ui,
                  value: &mut f32,
                  range: std::ops::RangeInclusive<f32>,
                  step: f64,
                  text: &str,
                  suffix: &str| {
        form::slider_row(
            ui,
            text,
            None,
            egui::Slider::new(value, range).step_by(step).suffix(suffix),
        )
    };
    match mode {
        BlurMode::Motion { angle } => {
            slider(ui, angle, 0.0..=360.0, 1.0, "Angle", "°");
        }
        BlurMode::Trail {
            duration,
            samples,
            falloff,
        } => {
            slider(ui, duration, 1.0..=24.0, 0.1, "Duration", " frames")
                .on_hover_text("How far back the trail reaches, this frame included.");
            property_row(ui, "Samples per Frame", |ui| {
                ui.add_sized([84.0, 24.0], egui::DragValue::new(samples).range(1..=16))
            })
            .on_hover_text("In-betweens added between frames, for a smoother trail.");
            slider(ui, falloff, 0.0..=1.0, 0.01, "Fall-off Rate", "")
                .on_hover_text("0: every sample alike. 1: older samples fade fast.");
            hint(
                ui,
                "Blurs real movement: put it under the moving artwork's peg.",
            );
        }
        BlurMode::Bokeh(lens) => {
            use symphony_core::graph::BokehShape;
            property_row(ui, "Shape Type", |ui| {
                egui::ComboBox::from_id_salt("bokeh-shape")
                    .selected_text(lens.shape.title())
                    .show_ui(ui, |ui| {
                        for shape in BokehShape::ALL {
                            ui.selectable_value(&mut lens.shape, shape, shape.title());
                        }
                    });
            });
            if lens.shape != BokehShape::Disk {
                property_row(ui, "Sides", |ui| {
                    ui.add_sized(
                        [84.0, 24.0],
                        egui::DragValue::new(&mut lens.sides).range(3..=12),
                    )
                });
                if lens.shape == BokehShape::Star {
                    slider(
                        ui,
                        &mut lens.indentation,
                        0.0..=1.0,
                        0.01,
                        "Indentation",
                        "",
                    );
                }
                slider(ui, &mut lens.roundness, 0.0..=1.0, 0.01, "Roundness", "");
                slider(ui, &mut lens.angle, -180.0..=180.0, 1.0, "Angle", "°");
            }
            slider(ui, &mut lens.sharpness, 0.0..=1.0, 0.01, "Sharpness", "")
                .on_hover_text("A brighter rim on each spot.");
            ui.checkbox(&mut lens.threshold, "Threshold")
                .on_hover_text("Brighten highlights first, so they open into clear spots.");
            if lens.threshold {
                slider(
                    ui,
                    &mut lens.luminance,
                    0.0..=1.0,
                    0.01,
                    "Luminance Threshold",
                    "",
                );
                slider(
                    ui,
                    &mut lens.multiplier,
                    1.0..=10.0,
                    0.1,
                    "Brightness Multiplier",
                    "×",
                );
            }
            ui.checkbox(&mut lens.repeat_edges, "Repeat Edges")
                .on_hover_text("Keep the picture's edges from darkening.");
        }
        BlurMode::Variable {
            black_radius,
            keep_inside,
        } => {
            slider(ui, black_radius, 0.0..=128.0, 0.1, "Black Radius", " px");
            ui.checkbox(keep_inside, "Keep inside source image");
            hint(
                ui,
                "Connect a matte to the second port: solid parts take the white radius, \
                 clear parts the black.",
            );
        }
        _ => {}
    }
    if !matches!(mode, BlurMode::Variable { .. }) {
        hint(ui, "A matte on the second port limits where it blurs.");
    }
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::dense())
            .color(theme::TEXT_SECONDARY),
    );
}

/// The shared settings row (DESIGN D3.26), as in Tool Properties.
fn property_row<R>(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui) -> R) -> R {
    form::row(ui, label, None, control)
}

/// Keep box selection away from the cards and their connection targets.
const MARQUEE_CLEARANCE: f32 = 18.0;

/// Connect `source` to `input`, keeping connections where it can rather
/// than silently dropping them:
/// - an input that's already used, on a node with a free input that fits
///   (a Composite's spare port), takes the free one instead;
/// - moving a cable onto a used input swaps: the cable that was there
///   moves to the input this one came from.
///
/// Otherwise it replaces the connection, as before.
fn connect_smart(
    s: &mut Session,
    source: NodeId,
    input: Input,
    old_input: Option<Input>,
    all_inputs: &[Input],
) {
    let graph = &s.doc.graph;
    let taken_by = graph.input(input.0, input.1).filter(|&from| from != source);
    let Some(previous) = taken_by else {
        return edit_link(s, Some(source), input, old_input);
    };
    // A free input on the same node that fits: use it, keep the old one.
    if old_input.is_none() {
        if let Some(&free) = all_inputs.iter().find(|&&(node, port)| {
            node == input.0
                && graph.input(node, port).is_none()
                && graph.can_connect_to(source, node, port)
        }) {
            return edit_link(s, Some(source), free, None);
        }
    }
    // Moving a cable onto a used input: swap them.
    if let Some(from_input) = old_input {
        if graph.can_connect_to(source, input.0, input.1)
            && graph.can_connect_to(previous, from_input.0, from_input.1)
        {
            let before = graph.links().to_vec();
            let mut after = before.clone();
            after.retain(|l| (l.to, l.port) != input && (l.to, l.port) != from_input);
            after.push(Link {
                from: source,
                to: input.0,
                port: input.1,
            });
            after.push(Link {
                from: previous,
                to: from_input.0,
                port: from_input.1,
            });
            let was_custom = s.doc.custom_wiring;
            s.history.apply(
                &mut s.doc,
                "Swap connections",
                vec![Edit::RewireNodes {
                    before,
                    after,
                    was_custom,
                }],
            );
            return;
        }
    }
    edit_link(s, Some(source), input, old_input);
}

fn edit_link(s: &mut Session, source: Option<NodeId>, input: Input, old_input: Option<Input>) {
    if let Some(from) = source {
        if !s.doc.graph.can_connect_to(from, input.0, input.1) {
            s.notice =
                Some("These ports can’t connect. Check the data type or look for a loop.".into());
            return;
        }
    }
    let before = s.doc.graph.links().to_vec();
    let mut after = before.clone();
    after.retain(|link| {
        let endpoint = (link.to, link.port);
        endpoint != input && Some(endpoint) != old_input
    });
    if let Some(from) = source {
        after.push(Link {
            from,
            to: input.0,
            port: input.1,
        });
    }
    if before != after {
        let was_custom = s.doc.custom_wiring;
        let name = if source.is_some() {
            "Connect nodes"
        } else {
            "Disconnect nodes"
        };
        s.history.apply(
            &mut s.doc,
            name,
            vec![Edit::RewireNodes {
                before,
                after,
                was_custom,
            }],
        );
    }
}

fn curve(painter: &egui::Painter, from: Pos2, to: Pos2, stroke: Stroke) {
    Cable::new(from, to)
        .shape_for_ports(1.0)
        .paint(painter, stroke);
}

#[derive(Clone, Copy)]
enum AutoWire {
    Join(Link),
    Insert {
        old: Link,
        moving: NodeId,
        port: usize,
    },
}

impl AutoWire {
    fn links(self) -> [Option<Link>; 2] {
        match self {
            Self::Join(link) => [Some(link), None],
            Self::Insert { old, moving, port } => [
                Some(Link {
                    from: old.from,
                    to: moving,
                    port,
                }),
                Some(Link {
                    from: moving,
                    ..old
                }),
            ],
        }
    }

    fn replaced(self) -> Option<Link> {
        match self {
            Self::Join(_) => None,
            Self::Insert { old, .. } => Some(old),
        }
    }

    fn edit(self, s: &Session) -> Edit {
        let before = s.doc.graph.links().to_vec();
        let mut after = before.clone();
        if let Some(old) = self.replaced() {
            after.retain(|link| *link != old);
        }
        after.extend(self.links().into_iter().flatten());
        Edit::RewireNodes {
            before,
            after,
            was_custom: s.doc.custom_wiring,
        }
    }
}

fn near_cable(point: Pos2, from: Pos2, to: Pos2, path: Option<&[Pos2]>) -> f32 {
    let cable = Cable::new(from, to).shape_for_ports(1.0);
    let mut previous = from.to_vec2();
    let mut best = f32::INFINITY;
    for step in 1..=path.map_or(20, |p| p.len() - 1) {
        let next = path
            .map_or_else(|| cable.prefix(step as f32 / 20.0).end, |p| p[step])
            .to_vec2();
        let edge = next - previous;
        let along =
            ((point.to_vec2() - previous).dot(edge) / edge.length_sq().max(0.0001)).clamp(0.0, 1.0);
        best = best.min((point.to_vec2() - (previous + edge * along)).length());
        previous = next;
    }
    best
}

fn nearby_wiring(
    routes: &crossings::Routes,
    graph: &symphony_core::graph::Graph,
    moving: NodeId,
    card: Rect,
    inputs: &BTreeMap<Input, Pos2>,
    outputs: &BTreeMap<NodeId, Pos2>,
) -> Option<AutoWire> {
    const REACH: f32 = 26.0;
    let free_inputs = || {
        inputs
            .iter()
            .filter(|((id, port), _)| *id == moving && graph.input(*id, *port).is_none())
    };
    let free_output = outputs
        .get(&moving)
        .filter(|_| !graph.links().iter().any(|link| link.from == moving));
    if free_output.is_some() {
        if let Some(((_, port), _)) = free_inputs().next() {
            let crossing = graph
                .links()
                .iter()
                .filter_map(|&old| {
                    let from = *outputs.get(&old.from)?;
                    let to = *inputs.get(&(old.to, old.port))?;
                    let point = card.center();
                    if point.y <= from.y || point.y >= to.y {
                        return None;
                    }
                    let distance =
                        near_cable(point, from, to, routes.path((old.to, old.port), from, to));
                    (distance <= REACH
                        && graph.can_connect_to(old.from, moving, *port)
                        && graph.can_connect_to(moving, old.to, old.port))
                    .then_some((
                        distance,
                        AutoWire::Insert {
                            old,
                            moving,
                            port: *port,
                        },
                    ))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, candidate)) = crossing {
                return Some(candidate);
            }
        }
    }

    let incoming = free_inputs().flat_map(|(&(_, port), &to)| {
        outputs.iter().filter_map(move |(&from, &at)| {
            let distance = to.distance(at);
            (distance <= REACH
                && at.y <= card.center().y
                && graph.can_connect_to(from, moving, port))
            .then_some((
                distance,
                AutoWire::Join(Link {
                    from,
                    to: moving,
                    port,
                }),
            ))
        })
    });
    let outgoing = free_output.into_iter().flat_map(|&at| {
        inputs.iter().filter_map(move |(&(to, port), &point)| {
            let distance = at.distance(point);
            (distance <= REACH
                && point.y >= card.center().y
                && graph.input(to, port).is_none()
                && graph.can_connect_to(moving, to, port))
            .then_some((
                distance,
                AutoWire::Join(Link {
                    from: moving,
                    to,
                    port,
                }),
            ))
        })
    });
    incoming
        .chain(outgoing)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, candidate)| candidate)
}

pub fn ui(ui: &mut egui::Ui, s: &mut Session, state: &mut NodeViewState) {
    // A skeleton open for setup takes the panel until Back.
    if state.setup.open.is_some() && super::skeleton_setup::ui(ui, s, &mut state.setup) {
        return;
    }
    let mut add = None;
    ui.horizontal_wrapped(|ui| {
        theme::secondary_toolbar(ui);
        ui.spacing_mut().interact_size.y = theme::TOOLBAR_BUTTON;
        widgets::segmented(
            ui,
            "node-presentation",
            &mut state.layers_view,
            &[(false, "Nodes"), (true, "Layers")],
            false,
        );
        // The same list as Insert and the Node Library, in the same
        // groups (D3.22).
        ui.menu_button("Add node", |ui| {
            if ui.button("Drawing").clicked() {
                s.add_layer();
                if let Some(layer) = s.doc.layers.get(s.selected) {
                    s.select_graph_node(layer.node, true);
                }
                ui.close();
            }
            ui.separator();
            for group in LIBRARY_GROUPS {
                let kinds = insertable(group);
                if kinds.is_empty() {
                    continue;
                }
                ui.menu_button(group, |ui| {
                    for kind in kinds {
                        if ui.button(kind_label(&kind)).clicked() {
                            add = Some(fit_to_stage(s, kind));
                            ui.close();
                        }
                    }
                });
            }
        });
        if !state.layers_view
            && ui
                .button("Arrange")
                .on_hover_text("Arrange rigs, drawings, and effects by signal flow")
                .clicked()
        {
            arrange(s, state);
        }
        if ui
            .add_enabled(selected_node(s).is_some(), egui::Button::new("Properties"))
            .clicked()
        {
            show_selected_properties(s, state);
        }
        if ui.button("Render preview").clicked() {
            show_render_preview(state);
        }
    });
    if state.layers_view {
        if let Some(kind) = add {
            add_from_search(s, state, kind);
        }
        layer_stack(ui, s, state);
        return;
    }
    canvas(ui, s, state, add);
    // Navigation at the bottom, as in the Camera view (D3.22).
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(theme::CARD_PAD, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{:.0}%", state.zoom.unwrap_or(1.0) * 100.0))
                        .font(theme::dense())
                        .color(theme::TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if symphony_ui::icons::button(
                        ui,
                        symphony_ui::icons::Icon::Fit,
                        false,
                        true,
                        "Reset view",
                    )
                    .clicked()
                    {
                        reset_view(state);
                    }
                });
            });
        });
}

fn layer_stack(ui: &mut egui::Ui, s: &mut Session, state: &mut NodeViewState) {
    use symphony_ui::icons::{self, Icon};
    let released = ui.input(|input| input.pointer.primary_released());
    let pointer = ui.ctx().pointer_hover_pos();
    // Reserve the list actions in the header. Resolve the target after the
    // hierarchy pass so a filtered-out or folded row cannot be deleted.
    let header = ui
        .allocate_space(Vec2::new(ui.available_width(), theme::TOOLBAR_BUTTON))
        .1;
    let mut controls = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    let actions = controls
        .allocate_space(Vec2::new(
            2. * theme::TOOLBAR_BUTTON + controls.spacing().item_spacing.x,
            theme::TOOLBAR_BUTTON,
        ))
        .1;
    if !state.layer_filter.is_empty() && controls.button("Clear").clicked() {
        state.layer_filter.clear();
    }
    controls.add_sized(
        [controls.available_width().max(32.), theme::TOOLBAR_BUTTON],
        egui::TextEdit::singleline(&mut state.layer_filter).hint_text("Filter layers and nodes"),
    );
    let filter = state.layer_filter.trim().to_lowercase();
    let can_restack = !s.doc.custom_wiring && filter.is_empty();
    let mut move_to = None;
    let mut remove = None;
    let mut rename = None;
    if state.layer_thumb_scene != s.key {
        state.layer_thumb_scene.clone_from(&s.key);
        state.layer_thumbs.clear();
        state.layer_folds.clear();
        state.layer_last_selection = None;
        state.layer_rename = None;
        state.layer_drag = None;
    }
    let mut thumbnail_budget = !s.playing && !ui.input(|i| i.pointer.any_down());
    let mut visible_selection = None;
    let stack_height = (ui.available_height() - 34.0).max(0.0);
    let compact = !symphony_ui::adaptive::past(
        ui.ctx(),
        ui.make_persistent_id("layer-stack-compact"),
        stack_height,
        300.,
    );
    let drawing_height = if compact { 28. } else { 42. };
    let thumb_size = if compact { 24. } else { 32. };
    egui::ScrollArea::vertical()
        .id_salt("scene-layer-stack")
        .max_height(stack_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3., 1.);
            use super::timing::{self, Slot};
            let drawing_ids: BTreeSet<_> = s.doc.layers.iter().map(|layer| layer.node).collect();
            let tracks: Vec<_> = s
                .doc
                .graph
                .nodes()
                .filter(|(id, _)| !drawing_ids.contains(id))
                .map(|(id, _)| id)
                .collect();
            let rows = timing::hierarchy_rows(s, &tracks, 0);
            let mut visible_path = vec![false; rows.len()];
            let mut drawing_branch = vec![false; rows.len()];
            let selected_id = selected_node(s);
            let reveal = selected_id != state.layer_last_selection && filter.is_empty();
            if filter.is_empty() {
                state.layer_last_selection = selected_id;
            }
            for (at, row) in rows.iter().enumerate().rev() {
                let Some(id) = row.key else { continue };
                let Some(node) = s.doc.graph.node(id) else {
                    continue;
                };
                let (name, kind) = match row.slot {
                    Slot::Layer(index) => (s.layer_name(index), "Drawing layer"),
                    _ => (node_name(node), kind_label(&node.kind)),
                };
                visible_path[at] |= filter.is_empty()
                    || layer_matches(&filter, name, kind, &layer_group_path(s, id));
                if reveal && selected_id == Some(id) {
                    let mut ancestor = row.parent;
                    while let Some(index) = ancestor {
                        if let Some(parent) = rows[index].key {
                            state.layer_folds.insert(parent, false);
                        }
                        ancestor = rows[index].parent;
                    }
                }
                if let Some(parent) = row.parent {
                    visible_path[parent] |= visible_path[at];
                    drawing_branch[parent] |=
                        matches!(row.slot, Slot::Layer(_)) || drawing_branch[at];
                }
            }
            let mut outputs = BTreeMap::<NodeId, Vec<Input>>::new();
            for link in s.doc.graph.links() {
                outputs
                    .entry(link.from)
                    .or_default()
                    .push((link.to, link.port));
            }
            let mut guides = vec![Pos2::ZERO; rows.len()];
            let mut blocked = vec![false; rows.len()];
            let mut shown = 0;
            for (at, row) in rows.iter().enumerate() {
                let Some(node) = row.key else { continue };
                if row.parent.is_some_and(|parent| blocked[parent]) {
                    blocked[at] = true;
                    continue;
                }
                if !visible_path[at] {
                    continue;
                }
                shown += 1;
                if selected_id == Some(node) {
                    visible_selection = Some(node);
                }
                let folded = filter.is_empty()
                    && row.has_children
                    && state.layer_folds.get(&node).copied().unwrap_or(
                        !drawing_branch[at]
                            && !matches!(
                                s.doc.graph.node(node).map(|n| &n.kind),
                                Some(NodeKind::Effect(_))
                            ),
                    );
                let mut fold = None;
                let row_indent =
                    (row.depth as f32 * 15.).min((ui.available_width() - 150.).max(0.));
                let height = match row.slot {
                    Slot::Layer(_) => drawing_height,
                    _ if compact => 24.,
                    _ => 30.,
                };
                let top = ui.cursor().top();
                if reveal && selected_id == Some(node) && state.layer_filter.is_empty() {
                    ui.scroll_to_rect(
                        Rect::from_min_size(
                            Pos2::new(ui.max_rect().left(), top),
                            Vec2::new(1., height),
                        ),
                        None,
                    );
                }
                let pivot = Pos2::new(
                    ui.max_rect().left() + theme::TOOLBAR_BUTTON + 15. + row_indent,
                    top + height * 0.5,
                );
                guides[at] = pivot;
                if let Some(parent) = row.parent {
                    let from = guides[parent];
                    if pivot.x > from.x + 6. {
                        let stroke = Stroke::new(
                            1.,
                            if selected_id == Some(node) {
                                theme::ACCENT_SELECT
                            } else {
                                theme::LINE_STRONG
                            },
                        );
                        let elbow = Pos2::new(from.x, pivot.y);
                        ui.painter()
                            .line_segment([from + Vec2::new(0., 8.), elbow], stroke);
                        ui.painter().line_segment(
                            [
                                elbow,
                                pivot - Vec2::new(if row.has_children { 6. } else { 0. }, 0.),
                            ],
                            stroke,
                        );
                    }
                }
                let destinations = outputs.get(&node).map(Vec::as_slice).unwrap_or_default();
                let Slot::Layer(index) = row.slot else {
                    if let Slot::Node(j) = row.slot {
                        let id = tracks[j];
                        if let Some(n) = s.doc.graph.node(id) {
                            let name = node_name(n).to_owned();
                            ui.horizontal(|ui| {
                                ui.add_space(theme::TOOLBAR_BUTTON + 3. + row_indent);
                                if layer_fold_button(
                                    ui,
                                    id,
                                    row.has_children,
                                    folded,
                                    filter.is_empty(),
                                ) {
                                    fold = Some(!folded);
                                }
                                ui.vertical(|ui| {
                                    layer_scene_node_row(
                                        ui,
                                        s,
                                        state,
                                        id,
                                        &name,
                                        destinations,
                                        height,
                                    )
                                });
                            });
                        }
                    }
                    if let Some(next) = fold {
                        state.layer_folds.insert(node, next);
                    }
                    blocked[at] = fold.unwrap_or(folded);
                    continue;
                };
                let layer = s.doc.layers[index];
                let selected = selected_node(s) == Some(node);
                let visible = s.layer_visible(index);
                ui.push_id(node.0, |ui| {
                    let row = ui
                        .horizontal(|ui| {
                            if icons::button(
                                ui,
                                if visible { Icon::Eye } else { Icon::EyeOff },
                                false,
                                true,
                                if visible { "Hide layer" } else { "Show layer" },
                            )
                            .clicked()
                            {
                                s.toggle_visible(index);
                            }
                            ui.add_space(row_indent);
                            if layer_fold_button(
                                ui,
                                node,
                                row.has_children,
                                folded,
                                filter.is_empty(),
                            ) {
                                fold = Some(!folded);
                            }
                            if let Some((_, text)) =
                                state.layer_rename.as_mut().filter(|(id, _)| *id == node)
                            {
                                let field = ui.add_sized(
                                    [ui.available_width(), drawing_height],
                                    egui::TextEdit::singleline(text),
                                );
                                let focus = field.id.with("rename-focus");
                                if !ui.data(|data| data.get_temp::<bool>(focus).unwrap_or(false)) {
                                    field.request_focus();
                                    ui.data_mut(|data| data.insert_temp(focus, true));
                                }
                                let (enter, escape) = ui.input(|i| {
                                    (
                                        i.key_pressed(egui::Key::Enter),
                                        i.key_pressed(egui::Key::Escape),
                                    )
                                });
                                if enter || escape || field.lost_focus() {
                                    if !escape {
                                        rename = Some((index, std::mem::take(text)));
                                    }
                                    ui.data_mut(|data| data.remove::<bool>(focus));
                                    state.layer_rename = None;
                                }
                                return;
                            }
                            let width = layer_output_width(
                                ui,
                                s,
                                state,
                                node,
                                destinations,
                                drawing_height,
                            );
                            let name = s.layer_name(index);
                            let (rect, label) = ui.allocate_exact_size(
                                Vec2::new(width, drawing_height),
                                Sense::click_and_drag(),
                            );
                            label.widget_info(|| {
                                egui::WidgetInfo::selected(egui::Role::Button, true, selected, name)
                            });
                            if ui.is_rect_visible(rect) {
                                let painter = ui.painter().with_clip_rect(rect);
                                if selected || label.hovered() {
                                    painter.rect_filled(
                                        rect,
                                        theme::RADIUS_CONTROL,
                                        if selected {
                                            theme::ACCENT_SELECT_FILL
                                        } else {
                                            theme::BG_HOVER
                                        },
                                    );
                                }
                                let thumb = Rect::from_center_size(
                                    rect.left_center() + Vec2::new(thumb_size / 2. + 4., 0.0),
                                    Vec2::splat(thumb_size),
                                );
                                let drawing = s.doc.exposed(index, s.frame);
                                painter.rect_filled(thumb, 4.0, theme::BG_RAISED);
                                if let Some(drawing) = drawing {
                                    let stale =
                                        state.layer_thumbs.get(&node).is_none_or(|cached| {
                                            cached.drawing != drawing
                                                || cached.version != s.doc.version
                                                || cached.frame != s.frame
                                        });
                                    if stale && thumbnail_budget {
                                        thumbnail_budget = false;
                                        let texture = symphony_render::render_drawing_thumbnail(
                                            &s.doc,
                                            node,
                                            layer.column,
                                            drawing,
                                            s.frame,
                                            40,
                                        )
                                        .map(|pix| {
                                            ui.ctx().load_texture(
                                                "layer-thumbnail",
                                                egui::ColorImage::from_rgba_premultiplied(
                                                    [pix.width() as usize, pix.height() as usize],
                                                    pix.data(),
                                                ),
                                                egui::TextureOptions::LINEAR,
                                            )
                                        });
                                        state.layer_thumbs.insert(
                                            node,
                                            LayerThumbnail {
                                                drawing,
                                                version: s.doc.version,
                                                frame: s.frame,
                                                texture,
                                            },
                                        );
                                        ui.ctx().request_repaint();
                                    }
                                    if let Some(texture) = state
                                        .layer_thumbs
                                        .get(&node)
                                        .filter(|cached| cached.drawing == drawing)
                                        .and_then(|cached| cached.texture.as_ref())
                                    {
                                        painter.image(
                                            texture.id(),
                                            thumb.shrink(1.0),
                                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                            egui::Color32::WHITE.gamma_multiply(if visible {
                                                1.0
                                            } else {
                                                0.45
                                            }),
                                        );
                                    }
                                }
                                painter.rect_stroke(
                                    thumb,
                                    4.0,
                                    Stroke::new(1.0, theme::LINE_SUBTLE),
                                    StrokeKind::Inside,
                                );
                                widgets::fit_text(
                                    ui,
                                    &painter,
                                    rect.left_center() + Vec2::new(thumb_size + 12., 0.0),
                                    Align2::LEFT_CENTER,
                                    name,
                                    theme::body(),
                                    if visible {
                                        theme::TEXT_PRIMARY
                                    } else {
                                        theme::TEXT_SECONDARY
                                    },
                                    (rect.width() - thumb_size - 18.).max(1.),
                                );
                            }
                            let label = label.on_hover_text(name);
                            if label.clicked()
                                || label.drag_started_by(egui::PointerButton::Primary)
                            {
                                s.select_graph_node(node, true);
                                select_nodes(state, &[node]);
                            }
                            if can_restack && label.drag_started_by(egui::PointerButton::Primary) {
                                state.layer_drag = Some(node);
                            }
                            if label.double_clicked() {
                                state.layer_rename = Some((node, s.layer_name(index).to_owned()));
                            }
                            label.context_menu(|ui| {
                                if ui.button("Rename layer").clicked() {
                                    state.layer_rename =
                                        Some((node, s.layer_name(index).to_owned()));
                                    ui.close();
                                }
                                if ui.button("Properties").clicked() {
                                    s.select_graph_node(node, true);
                                    select_nodes(state, &[node]);
                                    show_selected_properties(s, state);
                                    ui.close();
                                }
                                layer_connections_menu(ui, s, node);
                                for (enabled, title, target) in [
                                    (index > 0, "Move up", index.saturating_sub(1)),
                                    (index + 1 < s.layer_count(), "Move down", index + 1),
                                ] {
                                    let item = ui.add_enabled(
                                        can_restack && enabled,
                                        egui::Button::new(title),
                                    );
                                    if !can_restack {
                                        item.clone().on_disabled_hover_text(if filter.is_empty() {
                                            "Combine inputs determine stacking in this graph."
                                        } else {
                                            "Clear the filter to reorder layers."
                                        });
                                    }
                                    if item.clicked() {
                                        move_to = Some((node, target));
                                        ui.close();
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        s.layer_count() > 1,
                                        egui::Button::new("Delete layer"),
                                    )
                                    .clicked()
                                {
                                    remove = Some(index);
                                    ui.close();
                                }
                            });
                        })
                        .response;
                    if let Some(source) =
                        state
                            .layer_drag
                            .filter(|source| *source != node)
                            .filter(|_| {
                                pointer
                                    .is_some_and(|p| row.rect.intersect(ui.clip_rect()).contains(p))
                            })
                    {
                        let from = s.doc.layers.iter().position(|layer| layer.node == source);
                        let y = if from.is_some_and(|from| from < index) {
                            row.rect.bottom()
                        } else {
                            row.rect.top()
                        };
                        ui.painter().hline(
                            row.rect.x_range(),
                            y,
                            Stroke::new(2.0, theme::ACCENT_SELECT),
                        );
                        if released {
                            move_to = Some((source, index));
                        }
                    }
                });
                if let Some(next) = fold {
                    state.layer_folds.insert(node, next);
                }
                blocked[at] = fold.unwrap_or(folded);
            }
            if shown == 0 {
                ui.label("No matching layers or nodes");
            }
        });
    if released || !ui.input(|input| input.pointer.primary_down()) {
        state.layer_drag = None;
    }
    if let Some((node, to)) = move_to {
        if let Some(from) = s.doc.layers.iter().position(|layer| layer.node == node) {
            s.move_layer(from, to);
            s.select_graph_node(node, true);
            select_nodes(state, &[node]);
        }
    }
    let target = visible_selection.filter(|id| Some(*id) == selected_node(s));
    {
        let ui = &mut ui.new_child(
            egui::UiBuilder::new()
                .max_rect(actions)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if icons::button(ui, Icon::Plus, false, true, "New drawing layer").clicked() {
            s.add_layer();
            if let Some(node) = s.doc.layers.get(s.selected).map(|layer| layer.node) {
                s.select_graph_node(node, true);
                select_nodes(state, &[node]);
            }
        }
        // An effect or peg can be selected while s.selected still points to
        // its drawing. Only act on the highlighted, visible row.
        let reason = target.and_then(|id| undeletable(s, id));
        let trash = icons::button(
            ui,
            Icon::Trash,
            false,
            target.is_some() && reason.is_none(),
            "Delete selected node",
        )
        .on_disabled_hover_text(reason.unwrap_or("Select a visible row first"));
        if let Some(id) = target {
            if trash.clicked() {
                if let Some(index) = s.doc.layers.iter().position(|layer| layer.node == id) {
                    remove = Some(index);
                } else {
                    delete_nodes(s, &[id]);
                }
            }
        }
    }
    if let Some(id) = target.filter(|id| Some(*id) == selected_node(s)) {
        ui.horizontal(|ui| {
            if symphony_ui::adaptive::wider(ui, "layer-links-inline", 146.) {
                layer_relationships(ui, s, state, id);
            } else {
                ui.menu_button("Links", |ui| layer_relationships(ui, s, state, id));
            }
        });
    }
    if let Some((index, name)) = rename {
        s.rename_layer(index, &name);
    }
    if let Some(index) = remove {
        if let Some(layer) = s.doc.layers.get(index) {
            state.layer_thumbs.remove(&layer.node);
        }
        s.delete_layer(index);
    }
}

fn layer_fold_button(
    ui: &mut egui::Ui,
    id: NodeId,
    children: bool,
    folded: bool,
    enabled: bool,
) -> bool {
    if !children {
        ui.add_space(24.0);
        return false;
    }
    ui.push_id(("layer-fold", id.0), |ui| {
        let (rect, response) = ui.allocate_exact_size(
            Vec2::splat(24.0),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let label = if folded {
            "Expand branch"
        } else {
            "Collapse branch"
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        let points = if folded {
            [
                Vec2::new(-3.0, -4.0),
                Vec2::new(3.0, 0.0),
                Vec2::new(-3.0, 4.0),
            ]
        } else {
            [
                Vec2::new(-4.0, -3.0),
                Vec2::new(4.0, -3.0),
                Vec2::new(0.0, 3.0),
            ]
        };
        ui.painter().add(egui::Shape::convex_polygon(
            points.map(|offset| rect.center() + offset).to_vec(),
            if response.hovered() {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            },
            Stroke::NONE,
        ));
        response.on_hover_text(label).clicked()
    })
    .inner
}

fn layer_group_path(s: &Session, id: NodeId) -> String {
    let groups = &s.doc.node_groups;
    groups
        .chain(groups.group_of(id))
        .into_iter()
        .rev()
        .filter_map(|id| groups.get(id).map(|group| group.name.as_str()))
        .collect::<Vec<_>>()
        .join(" / ")
}

fn layer_matches(query: &str, name: &str, kind: &str, group: &str) -> bool {
    query.is_empty() || {
        let text = format!("{name} {kind} {group}").to_lowercase();
        query.split_whitespace().all(|term| text.contains(term))
    }
}

fn layer_scene_node_row(
    ui: &mut egui::Ui,
    s: &mut Session,
    state: &mut NodeViewState,
    id: NodeId,
    name: &str,
    destinations: &[Input],
    height: f32,
) {
    ui.push_id(id.0, |ui| {
        let width = layer_output_width(ui, s, state, id, destinations, height);
        let Some(node) = s.doc.graph.node(id) else {
            return;
        };
        let kind = kind_label(&node.kind);
        let selected = s.selected_node == Some(id);
        let (rect, row) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
        row.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        if selected || row.hovered() {
            ui.painter().rect_filled(
                rect,
                theme::RADIUS_CONTROL,
                if selected {
                    theme::ACCENT_SELECT_FILL
                } else {
                    theme::BG_HOVER
                },
            );
        }
        let painter = ui.painter().with_clip_rect(rect);
        let colour = s
            .doc
            .graph
            .node(id)
            .map(|n| kind_colour(&n.kind))
            .unwrap_or(theme::TEXT_SECONDARY);
        painter.rect_filled(
            Rect::from_center_size(rect.left_center() + Vec2::new(8., 0.), Vec2::new(4., 16.)),
            2.,
            colour,
        );
        let left = rect.left() + 17.;
        let mut end = rect.right() - 6.;
        if name != kind {
            let tag =
                painter.layout_no_wrap(kind.to_owned(), theme::dense(), theme::TEXT_SECONDARY);
            if end - left - tag.size().x > 90. {
                end -= tag.size().x;
                painter.galley(
                    Pos2::new(end, rect.center().y - tag.size().y / 2.),
                    tag,
                    theme::TEXT_SECONDARY,
                );
                end -= 8.;
            }
        }
        widgets::fit_text(
            ui,
            &painter,
            Pos2::new(left, rect.center().y),
            Align2::LEFT_CENTER,
            name,
            theme::body(),
            theme::TEXT_PRIMARY,
            (end - left).max(1.),
        );
        let row = row.on_hover_text(if name == kind {
            name.to_owned()
        } else {
            format!("{name} · {kind}")
        });
        if row.clicked() || row.secondary_clicked() || row.double_clicked() {
            s.select_graph_node(id, true);
            select_nodes(state, &[id]);
        }
        if row.double_clicked() {
            show_selected_properties(s, state);
        }
        row.context_menu(|ui| {
            if ui.button("Properties").clicked() {
                s.select_graph_node(id, true);
                select_nodes(state, &[id]);
                show_selected_properties(s, state);
                ui.close();
            }
            layer_connections_menu(ui, s, id);
            if ui
                .add_enabled(
                    undeletable(s, id).is_none(),
                    egui::Button::new("Delete node"),
                )
                .clicked()
            {
                delete_nodes(s, &[id]);
                ui.close();
            }
        });
    });
}

/// Keep the destination picker outside the row's drag and rename hit area.
fn layer_output_width(
    ui: &mut egui::Ui,
    s: &mut Session,
    state: &mut NodeViewState,
    id: NodeId,
    outputs: &[Input],
    height: f32,
) -> f32 {
    let width = ui.available_width();
    if outputs.len() < 2 || width < 154. {
        return width;
    }
    let rect = Rect::from_min_size(ui.cursor().left_top(), Vec2::new(width, height));
    if ui.is_rect_visible(rect) {
        let mut trailing = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("fan-out", id.0))
                .max_rect(rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        output_picker(
            &mut trailing,
            s,
            state,
            outputs,
            &format!("{} outputs", outputs.len()),
        );
    }
    width - 92.
}

fn output_picker(
    ui: &mut egui::Ui,
    s: &mut Session,
    state: &mut NodeViewState,
    outputs: &[Input],
    title: &str,
) {
    ui.menu_button(title, |ui| {
        for &(target, port) in outputs {
            let Some(node) = s.doc.graph.node(target) else {
                continue;
            };
            let label = if matches!(node.kind, NodeKind::Composite | NodeKind::Code(_)) {
                format!("{} · Input {}", node_name(node), port + 1)
            } else if matches!(&node.kind,NodeKind::Effect(e) if e.has_matte_port() && port==1) {
                format!("{} · Matte", node_name(node))
            } else {
                node_name(node).to_owned()
            };
            if ui.button(label).clicked() {
                state.layer_filter.clear();
                state.layer_last_selection = None;
                s.select_graph_node(target, true);
                select_nodes(state, &[target]);
                ui.close();
            }
        }
    });
}

fn layer_relationships(ui: &mut egui::Ui, s: &mut Session, state: &mut NodeViewState, id: NodeId) {
    ui.push_id(("layer-relationships", id.0), |ui| {
        layer_connections_menu(ui, s, id);
        let outputs: Vec<_> = s
            .doc
            .graph
            .links()
            .iter()
            .filter(|link| link.from == id)
            .map(|link| (link.to, link.port))
            .collect();
        if !outputs.is_empty() {
            output_picker(ui, s, state, &outputs, "Outputs");
        }
    });
}

/// A list presentation of the graph's typed input ports. The same
/// undoable connection operation serves this menu and cable gestures.
fn layer_connections_menu(ui: &mut egui::Ui, s: &mut Session, id: NodeId) {
    let graph = &s.doc.graph;
    let Some(node) = graph.node(id) else { return };
    let has_chart = graph
        .nodes()
        .any(|(_, node)| matches!(node.kind, NodeKind::Chart(_)));
    let ports = node_ports(graph, id, node, has_chart, true);
    if ports.is_empty() {
        return;
    }
    let mut change = None;
    ui.menu_button("Inputs", |ui| {
        for port in ports {
            let current = graph.input(id, port);
            let title = match &node.kind {
                NodeKind::Peg(_) if port == symphony_core::graph::MOTION_PORT => "Motion".into(),
                NodeKind::Effect(effect) if effect.has_matte_port() && port == 1 => "Matte".into(),
                NodeKind::Composite | NodeKind::Code(_) => format!("Input {}", port + 1),
                _ => "Input".into(),
            };
            let source = current
                .and_then(|id| graph.node(id))
                .map_or("Unconnected", node_name);
            ui.menu_button(format!("{title} · {source}"), |ui| {
                if ui
                    .add_enabled(current.is_some(), egui::Button::new("Disconnect"))
                    .clicked()
                {
                    change = Some((None, port));
                    ui.close();
                }
                ui.separator();
                for (source, node) in graph
                    .nodes()
                    .filter(|(source, _)| graph.can_connect_to(*source, id, port))
                {
                    if ui
                        .selectable_label(current == Some(source), node_name(node))
                        .clicked()
                        && current != Some(source)
                    {
                        change = Some((Some(source), port));
                        ui.close();
                    }
                }
            });
        }
    });
    if let Some((source, port)) = change {
        edit_link(s, source, (id, port), None);
    }
}

pub fn windows(ctx: &egui::Context, s: &mut Session, state: &mut NodeViewState) {
    properties(ctx, s, state);
    preview(ctx, s, state);
    super::code_editor::show(ctx, s);
}

fn properties(ctx: &egui::Context, s: &mut Session, state: &mut NodeViewState) {
    if !state.properties_open {
        return;
    }
    sync_properties(s, state);
    let Some(draft) = &mut state.properties else {
        return;
    };
    let bones = state.setup.selected_bones(s);
    egui::Window::new("Node Properties")
        .constrain_to(crate::floating_window_bounds(ctx))
        .default_size([328.0, 420.0])
        .id(egui::Id::unique("node-properties"))
        .collapsible(false)
        .open(&mut state.properties_open)
        .show(ctx, |ui| inspector_content(ui, s, draft, &bones));
}

fn add_bone_drawing(s: &mut Session, bone: NodeId) {
    if s.doc.graph.bone(bone).is_none() {
        return;
    }
    let at = node_position(s, bone, &default_positions(s));
    let peg = free_spot(s, [at.x, at.y + H + 28.0], W);
    let drawing = free_spot_with(
        s,
        [peg[0], peg[1] + H + 28.0],
        W,
        Some((s.doc.graph.next_id(), peg)),
    );
    s.add_layer_for_bone(bone, peg, drawing);
}

pub(super) fn bone_thumbnail(
    s: &Session,
    bone: NodeId,
    ctx: &egui::Context,
) -> Option<egui::TextureHandle> {
    let drawings: Vec<_> = s
        .doc
        .layers
        .iter()
        .enumerate()
        .filter_map(|(index, layer)| {
            if s.doc.graph.drawing_bone(layer.node, s.frame) != Some(bone) {
                return None;
            }
            s.doc
                .exposed(index, s.frame)
                .map(|drawing| (layer.node, layer.column, drawing))
        })
        .collect();
    let pix = symphony_render::render_drawing_thumbnails(&s.doc, &drawings, s.frame, 96)?;
    let image = egui::ColorImage::from_rgba_premultiplied([96, 96], pix.data());
    Some(ctx.load_texture("bone-drawings", image, egui::TextureOptions::LINEAR))
}

/// Return the input that belongs only to this drawing. An existing
/// dedicated peg stays in the path, so its keyed transforms still apply.
fn drawing_attachment_input(
    graph: &symphony_core::graph::Graph,
    layer: symphony_core::doc::Layer,
) -> NodeId {
    let mut input = layer.node;
    let mut seen = BTreeSet::new();
    while let Some(parent) = graph.input(input, 0).filter(|p| seen.insert(*p)) {
        let private = graph
            .links()
            .iter()
            .filter(|link| link.from == parent)
            .count()
            == 1;
        if !private
            || !graph
                .node(parent)
                .is_some_and(|node| matches!(node.kind, NodeKind::Peg(_) | NodeKind::MeshWarp(_)))
        {
            break;
        }
        input = parent;
    }
    input
}

fn change_bone_drawing(
    s: &mut Session,
    bone: NodeId,
    layer: symphony_core::doc::Layer,
    attach: bool,
) {
    let graph = &s.doc.graph;
    let mut input = drawing_attachment_input(graph, layer);
    if !attach {
        // A shared control belongs to other drawings too. Detach this
        // branch only rather than changing the other attachments.
        if graph.input(input, 0) != Some(bone) {
            input = layer.node;
        }
    } else if !graph.can_connect_to(bone, input, 0) {
        return;
    }
    let before = graph.links().to_vec();
    let mut after = before.clone();
    after.retain(|link| link.to != input || link.port != 0);
    if attach {
        after.push(Link {
            from: bone,
            to: input,
            port: 0,
        });
    } else if input == layer.node && graph.input(layer.peg, 0).is_none() {
        after.push(Link {
            from: layer.peg,
            to: input,
            port: 0,
        });
    }
    if before != after {
        let was_custom = s.doc.custom_wiring;
        s.history.apply(
            &mut s.doc,
            if attach {
                "Attach drawing to bone"
            } else {
                "Detach drawing from bone"
            },
            vec![Edit::RewireNodes {
                before,
                after,
                was_custom,
            }],
        );
    }
}

fn bone_drawings(
    ui: &mut egui::Ui,
    s: &mut Session,
    id: NodeId,
    thumb: &mut Option<Option<egui::TextureHandle>>,
) -> bool {
    let (attached, available): (Vec<_>, Vec<_>) = s
        .doc
        .layers
        .iter()
        .copied()
        .enumerate()
        .partition(|(_, layer)| s.doc.graph.drawing_bone(layer.node, s.frame) == Some(id));
    property_heading(ui, "Drawings");
    if !attached.is_empty() {
        if let Some(texture) = thumb.get_or_insert_with(|| bone_thumbnail(s, id, ui.ctx())) {
            egui::Frame::new()
                .fill(theme::BG_BASE)
                .corner_radius(theme::RADIUS_CARD)
                .inner_margin(8)
                .show(ui, |ui| {
                    let side = ui.available_width().clamp(24.0, 96.0);
                    ui.add(
                        egui::Image::new((texture.id(), Vec2::splat(side)))
                            .alt_text("Attached drawings at the current frame"),
                    );
                });
        } else {
            ui.label("No artwork at this frame");
        }
    }
    if attached.is_empty() {
        ui.label(egui::RichText::new("No drawings attached").color(theme::TEXT_SECONDARY));
    }
    for (index, layer) in attached {
        let remove = ui
            .horizontal(|ui| {
                let name = s.layer_name(index);
                ui.add_sized(
                    [(ui.available_width() - 64.0).max(16.0), 24.0],
                    egui::Label::new(name).truncate(),
                )
                .on_hover_text(name);
                ui.add_sized([56.0, 24.0], egui::Button::new("Detach"))
                    .clicked()
            })
            .inner;
        if remove {
            change_bone_drawing(s, id, layer, false);
            return true;
        }
    }
    let mut add = None;
    let new = ui
        .horizontal_wrapped(|ui| {
            if !available.is_empty() {
                let label = if !symphony_ui::adaptive::wider(ui, "attach-label", 220.0) {
                    "Attach…"
                } else {
                    "Attach drawing"
                };
                ui.menu_button(label, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(230.0)
                        .show(ui, |ui| {
                            for (index, layer) in available {
                                let other = s.doc.graph.drawing_bone(layer.node, s.frame);
                                let result = ui.button(s.layer_name(index));
                                let result = if other.is_some() {
                                    result.on_hover_text("Move this drawing from its current bone")
                                } else {
                                    result
                                };
                                if result.clicked() {
                                    add = Some(layer);
                                    ui.close();
                                }
                            }
                        });
                })
                .response
                .on_hover_text("Attach an existing drawing");
            }
            ui.button("New drawing").clicked()
        })
        .inner;
    if let Some(layer) = add {
        change_bone_drawing(s, id, layer, true);
        return true;
    }
    if new {
        add_bone_drawing(s, id);
        return true;
    }
    false
}

/// The peg's Shake section: off, or Shake / Quake with their settings.
/// A Shake motion's settings, as Harmony's Shake and Quake name them.
fn shake_settings(
    ui: &mut egui::Ui,
    sh: &mut symphony_core::shake::Shake,
    frame: u32,
    animate: bool,
) {
    use symphony_core::shake::ShakeStyle;
    form::choice(
        ui,
        "Style",
        None,
        &mut sh.style,
        &[(ShakeStyle::Shake, "Shake"), (ShakeStyle::Quake, "Quake")],
    );
    let number = |ui: &mut egui::Ui, label: &str, v: &mut f32, range, step: f64| {
        form::slider_row(ui, label, None, egui::Slider::new(v, range).step_by(step))
    };
    match sh.style {
        ShakeStyle::Shake => {
            let [x, y, z] = &mut sh.position;
            peg_value(ui, "Position X", x, frame, animate);
            peg_value(ui, "Position Y", y, frame, animate);
            peg_value(ui, "Position Z", z, frame, animate);
            peg_value(ui, "Rotation Z", &mut sh.rotation, frame, animate);
            number(ui, "Frequency", &mut sh.frequency, 0.0..=1.0, 0.01)
                .on_hover_text("1: a new vibration every frame. 0.5: every two frames.");
            property_row(ui, "Octaves", |ui| {
                ui.add_sized(
                    [84.0, 24.0],
                    egui::DragValue::new(&mut sh.octaves).range(0..=8),
                )
            })
            .on_hover_text("Smaller vibrations on top, for a rougher shake.");
            number(ui, "Multiplier", &mut sh.multiplier, 0.0..=1.0, 0.01)
                .on_hover_text("How strong the smaller vibrations are.");
            property_row(ui, "Steps", |ui| {
                ui.add_sized(
                    [84.0, 24.0],
                    egui::DragValue::new(&mut sh.steps).range(1..=12),
                )
            })
            .on_hover_text("Frames each position holds: 2 to match animation on twos.");
        }
        ShakeStyle::Quake => {
            peg_value(ui, "Move Amplitude", &mut sh.move_amplitude, frame, animate);
            form::row(ui, "Apply on", None, |ui| {
                widgets::checkbox(ui, &mut sh.axes[0], "X");
                widgets::checkbox(ui, &mut sh.axes[1], "Y");
                widgets::checkbox(ui, &mut sh.axes[2], "Z");
            });
            peg_value(
                ui,
                "Rotation Amplitude",
                &mut sh.rotation_amplitude,
                frame,
                animate,
            );
            property_row(ui, "Hold Time", |ui| {
                ui.add_sized(
                    [84.0, 24.0],
                    egui::DragValue::new(&mut sh.hold).range(1..=24),
                )
            })
            .on_hover_text("Frames each position holds. Camera shakes are usually 1 or 2.");
            widgets::checkbox(ui, &mut sh.interpolate, "Interpolate")
                .on_hover_text("Glide to the next position instead of jumping.");
        }
    }
    property_row(ui, "Random Seed", |ui| {
        ui.add_sized([84.0, 24.0], egui::DragValue::new(&mut sh.seed))
    })
    .on_hover_text("A different pattern. Give each shake its own.");
    property_row(ui, "Pivot offset", |ui| {
        ui.add(egui::DragValue::new(&mut sh.pivot[0]).prefix("X "));
        ui.add(egui::DragValue::new(&mut sh.pivot[1]).prefix("Y "));
    });
}

/// The peg's motions: each in its own folding section, with a switch, its
/// settings and a remove button, then **Add motion**.
/// Returns a Code motion whose code to open, by its place in the list.
fn motions_form(
    ui: &mut egui::Ui,
    motions: &mut Vec<symphony_core::motion::Motion>,
    frame: u32,
    animate: bool,
    targets: &[(NodeId, String)],
) -> Option<usize> {
    use symphony_core::motion::Motion;
    ui.add_space(8.0);
    property_heading(ui, "Motions");
    let mut remove = None;
    let mut edit = None;
    for (i, m) in motions.iter_mut().enumerate() {
        let id = format!("peg-motion-{i}");
        // A Code motion goes by its code's @name.
        let title = match &m.kind {
            MotionKind::Code(code) => symphony_core::motion::compiled(&code.source)
                .ok()
                .and_then(|p| p.meta.name.clone())
                .unwrap_or_else(|| "Code".into()),
            _ => m.name().to_owned(),
        };
        form::section(ui, &id, &title, true, |ui| {
            ui.horizontal(|ui| {
                widgets::checkbox(ui, &mut m.on, "On")
                    .on_hover_text("Off keeps its settings but holds it still.");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            });
            if motion_settings(ui, m, &id, frame, animate, targets) {
                edit = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        motions.remove(i);
    }
    ui.menu_button("Add motion", |ui| {
        for (i, m) in Motion::defaults()
            .into_iter()
            .chain(Motion::linked_defaults())
            .enumerate()
        {
            if i == Motion::defaults().len() {
                ui.separator();
            }
            let tip = motion_tip(&m);
            if ui.button(m.name()).on_hover_text(tip).clicked() {
                motions.push(m);
                ui.close();
            }
        }
        ui.separator();
        let code = Motion::code();
        if ui
            .button("Code…")
            .on_hover_text(motion_tip(&code))
            .clicked()
        {
            motions.push(code);
            // Straight into its code.
            edit = Some(motions.len() - 1);
            ui.close();
        }
    })
    .response
    .on_hover_text("Movement the peg makes by itself, on top of its keys");
    if !motions.is_empty() {
        hint(ui, "Key a motion's size to start and stop it.");
    }
    edit
}

fn motion_tip(m: &symphony_core::motion::Motion) -> &'static str {
    match m.kind {
        MotionKind::Shake(_) => "Random motion: camera shake, impacts, jitter.",
        MotionKind::Orbit { .. } => "Goes round an ellipse around where the peg is.",
        MotionKind::Bounce { .. } => "Hops and lands over and over, squashing as it lands.",
        MotionKind::Pendulum { .. } => "Swings back and forth around the pivot.",
        MotionKind::Spin { .. } => "Turns steadily around the pivot.",
        MotionKind::Spring { .. } => {
            "Lags when it's moved, then catches up and overshoots: hair, tails, antennae."
        }
        MotionKind::Follow { .. } => "Moves along with another peg, optionally frames behind it.",
        MotionKind::LookAt { .. } => "Turns to face another peg.",
        MotionKind::Code(_) => "Your own motion, written in the code-node language.",
    }
}

/// True when a Code motion's **Edit code…** was pressed.
fn motion_settings(
    ui: &mut egui::Ui,
    m: &mut symphony_core::motion::Motion,
    key: &str,
    frame: u32,
    animate: bool,
    targets: &[(NodeId, String)],
) -> bool {
    let pick = |ui: &mut egui::Ui, target: &mut Option<NodeId>| {
        let name = target
            .and_then(|t| targets.iter().find(|(id, _)| *id == t))
            .map_or("None", |(_, name)| name.as_str());
        property_row(ui, "Target", |ui| {
            egui::ComboBox::from_id_salt(ui.scope_id().with("motion-target"))
                .selected_text(name)
                .show_ui(ui, |ui| {
                    ui.selectable_value(target, None, "None");
                    for (id, name) in targets {
                        ui.selectable_value(target, Some(*id), name);
                    }
                })
                .response
        })
        .on_hover_text("A peg elsewhere in the scene. Not one this peg carries.");
    };
    let fraction = |ui: &mut egui::Ui, label: &str, v: &mut f32, tip: &str| {
        form::slider_row(
            ui,
            label,
            None,
            egui::Slider::new(v, 0.0..=1.0).step_by(0.01),
        )
        .on_hover_text(tip.to_owned());
    };
    let frames = |ui: &mut egui::Ui, label: &str, v: &mut f32, tip: &str| {
        property_row(ui, label, |ui| {
            ui.add_sized(
                [84.0, 24.0],
                egui::DragValue::new(v).speed(0.25).suffix(" f"),
            )
        })
        .on_hover_text(tip.to_owned());
    };
    let offset = "Frames to shift it by, so copies don't move together.";
    match &mut m.kind {
        MotionKind::Shake(sh) => shake_settings(ui, sh, frame, animate),
        MotionKind::Orbit {
            radius,
            period,
            offset: shift,
            turn,
        } => {
            let [rx, ry] = radius;
            peg_value(ui, "Width", rx, frame, animate);
            peg_value(ui, "Height", ry, frame, animate);
            frames(
                ui,
                "Period",
                period,
                "Frames for one turn. Negative goes the other way.",
            );
            frames(ui, "Offset", shift, offset);
            widgets::checkbox(ui, turn, "Face along the path");
        }
        MotionKind::Bounce {
            height,
            period,
            offset: shift,
            squash,
        } => {
            peg_value(ui, "Height", height, frame, animate);
            frames(ui, "Period", period, "Frames from one landing to the next.");
            frames(ui, "Offset", shift, offset);
            peg_value(ui, "Squash", squash, frame, animate);
            hint(ui, "Squash 0 to 0.9. Put the pivot at the feet.");
        }
        MotionKind::Pendulum {
            angle,
            period,
            offset: shift,
        } => {
            peg_value(ui, "Angle", angle, frame, animate);
            frames(ui, "Period", period, "Frames for a swing there and back.");
            frames(ui, "Offset", shift, offset);
            hint(
                ui,
                "It swings around the pivot: put it where it hangs from.",
            );
        }
        MotionKind::Spin { speed } => {
            peg_value(ui, "Speed", speed, frame, animate);
            hint(ui, "Degrees per frame. Key it to ease in and out.");
        }
        MotionKind::Spring { stiffness, damping } => {
            fraction(
                ui,
                "Stiffness",
                stiffness,
                "How hard it pulls back: low is loose and slow.",
            );
            fraction(ui, "Damping", damping, "How fast the wobble dies away.");
            hint(
                ui,
                "Put it on a peg under the one that moves. Chain a few, each looser, for a tail.",
            );
        }
        MotionKind::Follow {
            target,
            amount,
            delay,
        } => {
            pick(ui, target);
            peg_value(ui, "Amount", amount, frame, animate);
            property_row(ui, "Delay", |ui| {
                ui.add_sized(
                    [84.0, 24.0],
                    egui::DragValue::new(delay).range(0..=240).suffix(" f"),
                )
            })
            .on_hover_text("Frames behind the target.");
            hint(ui, "It keeps its distance from frame 1.");
        }
        MotionKind::LookAt {
            target,
            amount,
            facing,
        } => {
            pick(ui, target);
            peg_value(ui, "Amount", amount, frame, animate);
            property_row(ui, "Facing", |ui| {
                ui.add_sized(
                    [84.0, 24.0],
                    egui::DragValue::new(facing)
                        .range(-180.0..=180.0)
                        .suffix("°"),
                )
            })
            .on_hover_text("Which way the artwork faces unturned: 0 right, 90 down, -90 up.");
            hint(ui, "It turns around its pivot.");
        }
        MotionKind::Code(code) => {
            let compiled = symphony_core::motion::compiled(&code.source);
            code_settings(
                ui,
                &compiled,
                code,
                key,
                frame,
                animate,
                "Until the code runs, this motion holds still.",
            );
            return ui.button("Edit code…").clicked();
        }
    }
    false
}

/// Turn peg `id`'s shake and motions into plain keys over the scene, in
/// one undo step.
pub fn bake_motions(s: &mut Session, id: NodeId) -> bool {
    let last = s.length().max(1);
    let Some(baked) = s.doc.graph.bake_motions(id, 1..=last) else {
        return false;
    };
    let Some(before) = s.doc.graph.node(id).cloned() else {
        return false;
    };
    let mut after = before.clone();
    match &mut after.kind {
        NodeKind::Peg(p) | NodeKind::Skeleton(p) => *p = baked,
        _ => return false,
    }
    s.history.apply(
        &mut s.doc,
        "Bake motions",
        vec![Edit::SetNodeProperties { id, before, after }],
    );
    true
}

fn bone_number(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
    mixed: bool,
) -> egui::Response {
    property_row(ui, label, |ui| {
        let field = egui::DragValue::new(value).range(range).speed(0.1);
        let field = if mixed {
            field.custom_formatter(|_, _| "Mixed".into())
        } else {
            field.suffix(suffix)
        };
        ui.add_sized([84.0, 24.0], field)
    })
}

fn stretch_name(mode: symphony_core::rig::Stretch) -> &'static str {
    use symphony_core::rig::Stretch;
    match mode {
        Stretch::Rigid => "Rigid",
        Stretch::Simple => "Simple stretch",
        Stretch::SquashStretch => "Squash & stretch",
    }
}

fn stretch_picker(
    ui: &mut egui::Ui,
    mode: Option<symphony_core::rig::Stretch>,
) -> Option<symphony_core::rig::Stretch> {
    use symphony_core::rig::Stretch;
    let mut value = mode;
    form::choice(
        ui,
        if mode.is_some() {
            "Stretch mode"
        } else {
            "Stretch mode (mixed)"
        },
        None,
        &mut value,
        &[
            (Some(Stretch::Rigid), stretch_name(Stretch::Rigid)),
            (Some(Stretch::Simple), stretch_name(Stretch::Simple)),
            (
                Some(Stretch::SquashStretch),
                stretch_name(Stretch::SquashStretch),
            ),
        ],
    );
    value.filter(|value| Some(*value) != mode)
}

fn edit_bone_batch(
    s: &mut Session,
    ids: &[NodeId],
    field: &str,
    merged: bool,
    mut change: impl FnMut(NodeId, &mut symphony_core::rig::Bone),
) {
    let mut roots = BTreeSet::new();
    let edits: Vec<_> = ids
        .iter()
        .filter_map(|&id| {
            let before = s.doc.graph.node(id)?.clone();
            let mut after = before.clone();
            let NodeKind::Bone(bone) = &mut after.kind else {
                return None;
            };
            change(id, bone);
            if before == after {
                return None;
            }
            roots.insert(s.doc.graph.rig_root(id));
            Some(Edit::SetNodeProperties { id, before, after })
        })
        .collect();
    if edits.is_empty() {
        return;
    }

    let mut solutions = Vec::new();
    if roots
        .iter()
        .any(|&root| s.doc.graph.rig_has_anchors(root, s.frame))
    {
        let mut preview = s.doc.graph.clone();
        for edit in &edits {
            if let Edit::SetNodeProperties { id, after, .. } = edit {
                if let Some(node) = preview.node_mut(*id) {
                    *node = after.clone();
                }
            }
        }
        for root in roots {
            if let Some(solution) = preview.solve_rig_translation(root, [0.0; 2], s.frame) {
                if !solution.feasible {
                    s.note("This change would move a locked anchor.");
                    return;
                }
                solutions.push((root, solution));
            }
        }
    }
    let key = format!("bone-properties-{field}-{ids:?}");
    if !merged {
        s.end_gesture();
    }
    for edit in edits {
        s.history
            .apply_merged(&mut s.doc, "Change bone properties", &key, edit);
    }
    for (root, solution) in solutions {
        super::rig_edit::apply_rig_solution(s, root, &key, solution, None);
    }
    if !merged {
        s.end_gesture();
    }
}

fn bone_batch_form(ui: &mut egui::Ui, s: &mut Session, ids: &[NodeId]) {
    fn shared<T: Copy + PartialEq>(
        bones: &[symphony_core::rig::Bone],
        value: impl Fn(&symphony_core::rig::Bone) -> T,
    ) -> Option<T> {
        let first = value(bones.first()?);
        bones
            .iter()
            .all(|bone| value(bone) == first)
            .then_some(first)
    }

    use symphony_core::rig::{AnchorKind, Bone, Stretch};
    let bones: Vec<_> = ids
        .iter()
        .filter_map(|&id| s.doc.graph.bone(id).cloned())
        .collect();
    let Some(first) = bones.first() else { return };
    property_heading(ui, "Posing");
    let mut stiffness = first.spring_stiffness * 100.0;
    let mixed = shared(&bones, |bone| bone.spring_stiffness).is_none();
    let response = bone_number(
        ui,
        "Spring stiffness",
        &mut stiffness,
        0.0..=100.0,
        "%",
        mixed,
    );
    if response.changed() {
        edit_bone_batch(s, ids, "stiffness", response.dragged(), |_, bone| {
            bone.spring_stiffness = stiffness / 100.0
        });
    }
    if response.drag_stopped() {
        s.end_gesture();
    }

    let anchor = shared(&bones, |bone| {
        bone.anchor.as_ref().map(|anchor| anchor.kind)
    });
    let mut selected = anchor;
    form::choice(
        ui,
        if anchor.is_some() {
            "Anchor"
        } else {
            "Anchor (mixed)"
        },
        None,
        &mut selected,
        &[
            (Some(None), "Off"),
            (Some(Some(AnchorKind::Locked)), "Locked"),
            (Some(Some(AnchorKind::Aim)), "Aim"),
        ],
    );
    if let Some(mode) = selected.filter(|mode| Some(*mode) != anchor) {
        let tips: BTreeMap<_, _> = ids
            .iter()
            .filter_map(|&id| {
                s.doc
                    .graph
                    .bone_pose(id, s.frame)
                    .map(|pose| (id, pose.tip()))
            })
            .collect();
        edit_bone_batch(s, ids, "anchor", false, |id, bone| {
            if let Some(&tip) = tips.get(&id) {
                super::rig_edit::update_anchor_mode(bone, mode, tip);
            }
        });
    }

    ui.add_space(8.0);
    property_heading(ui, "Deformation");
    let mut radius = first.bend_radius;
    let mixed = shared(&bones, |bone| bone.bend_radius).is_none();
    let response = bone_number(
        ui,
        "Bend radius",
        &mut radius,
        0.0..=100_000.0,
        " px",
        mixed,
    );
    if response.changed() {
        edit_bone_batch(s, ids, "bend-radius", response.dragged(), |_, bone| {
            bone.bend_radius = radius
        });
    }
    if response.drag_stopped() {
        s.end_gesture();
    }

    if let Some(mode) = stretch_picker(ui, shared(&bones, |bone| bone.stretch_mode)) {
        edit_bone_batch(s, ids, "stretch-mode", false, |_, bone| {
            bone.stretch_mode = mode
        });
    }
    if bones.iter().all(|bone| bone.stretch_mode != Stretch::Rigid) {
        let limits = shared(&bones, |bone| bone.stretch_limits.is_some());
        let mut limit = limits.unwrap_or(false);
        if widgets::checkbox(
            ui,
            &mut limit,
            if limits.is_some() {
                "Limit stretch"
            } else {
                "Limit stretch · Mixed"
            },
        )
        .changed()
        {
            edit_bone_batch(s, ids, "stretch-limit", false, |_, bone| {
                bone.stretch_limits = limit.then(|| bone.stretch_limits.unwrap_or([0.5, 2.0]));
            });
        }
        if limits == Some(true) {
            for (axis, name, range) in [(0, "Shortest", 0.05..=1.0), (1, "Longest", 1.0..=20.0)] {
                let get = |bone: &Bone| {
                    bone.stretch_limits.expect("all selected bones have limits")[axis]
                };
                let mut value = get(first);
                let response = bone_number(
                    ui,
                    name,
                    &mut value,
                    range,
                    "×",
                    shared(&bones, get).is_none(),
                );
                if response.changed() {
                    edit_bone_batch(s, ids, name, response.dragged(), |_, bone| {
                        if let Some(limits) = &mut bone.stretch_limits {
                            limits[axis] = value;
                        }
                    });
                }
                if response.drag_stopped() {
                    s.end_gesture();
                }
            }
        }
    }
}

/// The manual page and section about a kind of node.
fn manual_page(kind: &NodeKind) -> (&'static str, &'static str) {
    match kind {
        NodeKind::Peg(p) if p.motions.first().is_some_and(|m| m.name() == "Shake") => {
            ("animating", "Shake")
        }
        NodeKind::Peg(p) if !p.motions.is_empty() => ("animating", "Motions"),
        NodeKind::Peg(_) => ("animating", "Pegs"),
        NodeKind::Skeleton(_) => ("rigging", "Build a skeleton"),
        NodeKind::Bone(_) => ("rigging", "Pose the rig"),
        NodeKind::MeshWarp(_) => ("rigging", "Mesh Warp"),
        NodeKind::Composite => ("nodes", "Combine order"),
        NodeKind::Write => ("nodes", "Write output"),
        NodeKind::Display => ("animating", "The camera"),
        NodeKind::Chart(_) => ("smart-charts", "Smart Charts"),
        NodeKind::Effect(Effect::Mask { .. }) => ("nodes", "Masks and mattes"),
        NodeKind::Effect(Effect::Blur { .. }) => ("nodes", "Blur"),
        NodeKind::Effect(Effect::Time { .. }) => ("nodes", "Time"),
        NodeKind::Effect(Effect::Filter { filter, .. }) => match filter {
            Filter::HeightMap(_) => ("nodes", "Height Map"),
            Filter::Distort(_) => ("nodes", "Distort"),
            _ => ("nodes", "Filters"),
        },
        _ => ("nodes", "Node settings"),
    }
}

fn combine_properties(ui: &mut egui::Ui, s: &mut Session, id: NodeId) {
    property_heading(ui, "Stack order");
    let mut inputs: Vec<_> = s
        .doc
        .graph
        .links()
        .iter()
        .copied()
        .filter(|link| link.to == id)
        .collect();
    inputs.sort_by_key(|link| link.port);
    if inputs.is_empty() {
        hint(ui, "Connect images using Inputs.");
    } else {
        hint(ui, "The top input draws in front.");
    }
    let mut swap = None;
    for (index, link) in inputs.iter().enumerate() {
        ui.push_id(link.port, |ui| {
            ui.horizontal(|ui| {
                if ui.add_enabled(index > 0, egui::Button::new("Up")).clicked() {
                    swap = Some((link.port, inputs[index - 1].port));
                }
                if ui
                    .add_enabled(index + 1 < inputs.len(), egui::Button::new("Down"))
                    .clicked()
                {
                    swap = Some((link.port, inputs[index + 1].port));
                }
                ui.label(
                    s.doc
                        .graph
                        .node(link.from)
                        .map_or("Missing node", node_name),
                );
            });
        });
    }
    if let Some((a, b)) = swap {
        let before = s.doc.graph.links().to_vec();
        let mut after = before.clone();
        for link in after.iter_mut().filter(|link| link.to == id) {
            if link.port == a {
                link.port = b;
            } else if link.port == b {
                link.port = a;
            }
        }
        let was_custom = s.doc.custom_wiring;
        s.history.apply(
            &mut s.doc,
            "Reorder Combine inputs",
            vec![Edit::RewireNodes {
                before,
                after,
                was_custom,
            }],
        );
    }
    layer_connections_menu(ui, s, id);
}

fn property_identity(ui: &mut egui::Ui, draft: &mut PropertyDraft, bones: &[NodeId]) {
    if bones.len() > 1 {
        ui.label(
            egui::RichText::new(format!("{} bones selected", bones.len()))
                .size(theme::SIZE_HEADING)
                .strong(),
        );
        return;
    }
    ui.add_sized(
        [ui.available_width(), 28.0],
        egui::TextEdit::singleline(&mut draft.node.name)
            .font(egui::FontId::proportional(theme::SIZE_HEADING))
            .hint_text("Node name"),
    )
    .on_hover_text("Node name");
}

fn blend_controls(ui: &mut egui::Ui, mode: &mut symphony_core::graph::BlendMode, amount: &mut f32) {
    egui::ComboBox::from_label("Mode")
        .selected_text(mode.title())
        .show_ui(ui, |ui| {
            for m in BlendMode::ALL {
                ui.selectable_value(mode, m, m.title());
            }
        });
    let mut percent = *amount * 100.0;
    if form::slider_row(
        ui,
        "Opacity",
        None,
        egui::Slider::new(&mut percent, 0.0..=100.0)
            .step_by(1.0)
            .suffix("%"),
    )
    .changed()
    {
        *amount = percent / 100.0;
    }
}
fn property_form(ui: &mut egui::Ui, s: &mut Session, draft: &mut PropertyDraft) {
    let mut build_mesh_now = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(kind_label(&draft.node.kind))
                .font(theme::dense())
                .color(theme::TEXT_SECONDARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // The manual on this kind of node (D3.25).
            if ui
                .add(egui::Button::new("?").min_size(Vec2::splat(theme::TOOLBAR_BUTTON)))
                .on_hover_text(format!(
                    "Open the manual at {}",
                    kind_label(&draft.node.kind)
                ))
                .clicked()
            {
                let (page, heading) = manual_page(&draft.node.kind);
                s.manual_request = Some((page, Some(symphony_manual::anchor(heading))));
            }
            widgets::checkbox(ui, &mut draft.node.enabled, "Enabled");
        });
    });

    let skeleton_anchored = matches!(draft.node.kind, NodeKind::Skeleton(_))
        && s.doc.graph.rig_has_anchors(draft.id, s.frame);
    match &mut draft.node.kind {
        NodeKind::Peg(peg) | NodeKind::Skeleton(peg) => {
            property_heading(ui, "Transform");
            let x = peg_value(ui, "Position X", &mut peg.x, s.frame, s.animate);
            let y = peg_value(ui, "Position Y", &mut peg.y, s.frame, s.animate);
            if skeleton_anchored {
                if x || y {
                    super::rig_edit::translate_skeleton(
                        s,
                        draft.id,
                        [peg.x.at(s.frame), peg.y.at(s.frame)],
                    );
                    if let Some(current) = PropertyDraft::new(s, draft.id) {
                        *draft = current;
                    }
                    return;
                }
            } else {
                peg_value(ui, "Rotation", &mut peg.rotation, s.frame, s.animate);
                form::section(ui, "peg-scale", "Scale, pivot and depth", false, |ui| {
                    peg_value(ui, "Depth Z", &mut peg.z, s.frame, s.animate);
                    for (label, value) in
                        [("Scale X", &mut peg.scale_x), ("Scale Y", &mut peg.scale_y)]
                    {
                        let mut draft = value
                            .clone()
                            .unwrap_or(symphony_core::anim::Value::Constant(1.0));
                        if peg_value(ui, label, &mut draft, s.frame, s.animate) {
                            *value = Some(draft);
                        }
                    }
                    form::row(ui, "Pivot", None, |ui| {
                        ui.add(egui::DragValue::new(&mut peg.pivot.0).prefix("X "));
                        ui.add(egui::DragValue::new(&mut peg.pivot.1).prefix("Y "));
                    });
                });
                let targets: Vec<(NodeId, String)> = s
                    .doc
                    .graph
                    .nodes()
                    .filter(|(id, n)| {
                        *id != draft.id
                            && matches!(n.kind, NodeKind::Peg(_) | NodeKind::Skeleton(_))
                            && !s.doc.graph.carries(draft.id, *id)
                    })
                    .map(|(id, n)| (id, n.name.clone()))
                    .collect();
                if let Some(i) = motions_form(ui, &mut peg.motions, s.frame, s.animate, &targets) {
                    s.code_editor = Some(crate::session::CodeTarget::Motion(draft.id, i));
                }
                if peg.moves_by_itself() {
                    ui.add_space(4.0);
                    if ui
                        .button("Bake to keys")
                        .on_hover_text(
                            "Turn the motions into plain keys on every frame, \
                             to tweak by hand or export to Harmony",
                        )
                        .clicked()
                    {
                        bake_motions(s, draft.id);
                        if let Some(current) = PropertyDraft::new(s, draft.id) {
                            *draft = current;
                        }
                        return;
                    }
                }
            }
            if let Some((chart, _)) = s.doc.graph.followed_chart(draft.id) {
                ui.add_space(8.0);
                property_heading(ui, "Motion");
                let name = s.doc.graph.node(chart).map_or("", |n| n.name.as_str());
                ui.label(format!("Follows {name}"));
                ui.horizontal(|ui| {
                    widgets::checkbox(ui, &mut peg.follow.rotation, "Rotation")
                        .on_hover_text("Turn with the chart's rotation.");
                    widgets::checkbox(ui, &mut peg.follow.scale, "Scale")
                        .on_hover_text("Grow and shrink with the chart's scale.");
                    widgets::checkbox(ui, &mut peg.follow.tilt, "Tilt")
                        .on_hover_text("Turn in 3D with the chart's tilt.");
                });
            }
        }
        NodeKind::Bone(bone) => {
            if bone_drawings(ui, s, draft.id, &mut draft.bone_thumb) {
                if let Some(current) = PropertyDraft::new(s, draft.id) {
                    *draft = current;
                }
                return;
            }
            ui.add_space(8.0);
            property_heading(ui, "Posing");
            let mut percent = bone.spring_stiffness * 100.0;
            if bone_number(
                ui,
                "Spring stiffness",
                &mut percent,
                0.0..=100.0,
                "%",
                false,
            )
            .on_hover_text("Resists rotating away from the rest angle.")
            .changed()
            {
                bone.spring_stiffness = percent / 100.0;
            }
            use symphony_core::rig::AnchorKind;
            let parent = s.doc.graph.parent_bone(draft.id);
            let root = s.doc.graph.rig_root(draft.id);
            let anchored = s.doc.graph.rig_has_anchors(root, s.frame);
            let mut kind = bone.anchor.as_ref().map(|anchor| anchor.kind);
            form::choice(
                ui,
                "Anchor",
                None,
                &mut kind,
                &[
                    (None, "Off"),
                    (Some(AnchorKind::Locked), "Locked"),
                    (Some(AnchorKind::Aim), "Aim"),
                ],
            );
            if let Some(kind) = kind {
                hint(
                    ui,
                    match kind {
                        AnchorKind::Locked => "This tip stays planted while you pose the rig.",
                        AnchorKind::Aim => "The rig reaches toward this target.",
                    },
                );
            }
            if kind != bone.anchor.as_ref().map(|anchor| anchor.kind) {
                super::rig_edit::set_anchor_mode(s, draft.id, kind);
                if let Some(current) = PropertyDraft::new(s, draft.id) {
                    *draft = current;
                }
                return;
            }
            if let Some(anchor) = &bone.anchor {
                let mut target = anchor.target.each_ref().map(|value| value.at(s.frame));
                let changed = ui
                    .horizontal(|ui| {
                        let x = ui
                            .add(egui::DragValue::new(&mut target[0]).prefix("Target X "))
                            .changed();
                        let y = ui
                            .add(egui::DragValue::new(&mut target[1]).prefix("Y "))
                            .changed();
                        x || y
                    })
                    .inner;
                if changed {
                    super::rig_edit::pose_to(s, draft.id, target, false);
                    if let Some(current) = PropertyDraft::new(s, draft.id) {
                        *draft = current;
                    }
                    return;
                }
            } else if !anchored {
                let controller = s.doc.graph.smart_controller(draft.id, s.frame);
                if let Some(joint) = bone.smart.as_mut().filter(|_| parent.is_some()) {
                    peg_value(ui, "Target X", &mut joint.target[0], s.frame, s.animate);
                    peg_value(ui, "Target Y", &mut joint.target[1], s.frame, s.animate);
                    ui.checkbox(&mut joint.flip, "Flip bend");
                } else if let Some(owner) = controller.filter(|&id| id != draft.id) {
                    if ui.button("Select smart joint target").clicked() {
                        s.select_graph_node(owner, true);
                    }
                } else {
                    peg_value(ui, "Rotation", &mut bone.rotation, s.frame, s.animate);
                }
                if let Some(label) = smart_joint_label(s, draft.id) {
                    if ui.button(label).clicked() {
                        toggle_smart_joint(s, draft.id);
                        if let Some(current) = PropertyDraft::new(s, draft.id) {
                            *draft = current;
                        }
                        return;
                    }
                }
            }
            form::section(ui, "bone-rest", "Rest pose and deformation", false, |ui| {
                if parent.is_none() {
                    form::row(ui, "Root origin", None, |ui| {
                        ui.add(egui::DragValue::new(&mut bone.origin[0]).prefix("X "));
                        ui.add(egui::DragValue::new(&mut bone.origin[1]).prefix("Y "));
                    });
                }
                ui.add(
                    egui::DragValue::new(&mut bone.length)
                        .range(1.0..=100_000.0)
                        .prefix("Length "),
                );
                ui.add(
                    egui::DragValue::new(&mut bone.rest_angle)
                        .prefix("Rest angle ")
                        .suffix("°"),
                );
                if parent.is_some() {
                    ui.add(
                        egui::DragValue::new(&mut bone.bend_radius)
                            .range(0.0..=100_000.0)
                            .prefix("Bend radius "),
                    )
                    .on_hover_text("How softly the artwork bends at this joint.");
                }
            });
            form::section(ui, "bone-stretch", "Stretch", false, |ui| {
                use symphony_core::rig::Stretch;
                if let Some(mode) = stretch_picker(ui, Some(bone.stretch_mode)) {
                    bone.stretch_mode = mode;
                }
                if bone.stretch_mode != Stretch::Rigid {
                    if !anchored {
                        peg_value(ui, "Stretch", &mut bone.stretch, s.frame, s.animate);
                    }
                    let mut limited = bone.stretch_limits.is_some();
                    widgets::checkbox(ui, &mut limited, "Limit")
                        .on_hover_text("Resistance grows as it nears its shortest or longest.");
                    if limited != bone.stretch_limits.is_some() {
                        bone.stretch_limits = limited.then_some([0.5, 2.0]);
                    }
                    if let Some([lo, hi]) = &mut bone.stretch_limits {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(lo)
                                    .range(0.05..=1.0)
                                    .speed(0.01)
                                    .prefix("Shortest ×"),
                            );
                            ui.add(
                                egui::DragValue::new(hi)
                                    .range(1.0..=20.0)
                                    .speed(0.01)
                                    .prefix("Longest ×"),
                            );
                        });
                    }
                }
            });
        }
        NodeKind::MeshWarp(warp) => {
            use symphony_core::warp::{WarpKind, WarpLines};
            form::choice(
                ui,
                "Kind",
                None,
                &mut warp.kind,
                &[(WarpKind::Grid, "Grid"), (WarpKind::Points, "Points")],
            );
            form::choice(
                ui,
                "Lines",
                None,
                &mut warp.lines,
                &[
                    (WarpLines::Paths, "Paths"),
                    (WarpLines::Shape, "Whole shape"),
                ],
            );
            hint(
                ui,
                match warp.lines {
                    WarpLines::Paths => "Lines bend but keep their thickness.",
                    WarpLines::Shape => {
                        "Lines thicken where the warp stretches and thin where it squeezes, \
                         as if seen in perspective."
                    }
                },
            );
            match warp.kind {
                WarpKind::Grid => {
                    let (mut rows, mut columns) = (warp.rows, warp.columns);
                    form::row(ui, "Grid", Some("Rows × columns"), |ui| {
                        ui.add(
                            egui::DragValue::new(&mut rows)
                                .range(1..=symphony_core::warp::MAX_CELLS)
                                .suffix(" rows"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut columns)
                                .range(1..=symphony_core::warp::MAX_CELLS)
                                .suffix(" columns"),
                        );
                    });
                    if (rows, columns) != (warp.rows, warp.columns) {
                        warp.resize(rows, columns);
                    }
                    peg_value(ui, "(x) Axis", &mut warp.x, s.frame, s.animate);
                    peg_value(ui, "(y) Axis", &mut warp.y, s.frame, s.animate);
                    peg_value(ui, "Width", &mut warp.width, s.frame, s.animate);
                    peg_value(ui, "Height", &mut warp.height, s.frame, s.animate);
                    egui::ComboBox::from_label("Deformation Quality")
                        .selected_text(warp.quality.title())
                        .show_ui(ui, |ui| {
                            for q in symphony_core::warp::WarpQuality::ALL {
                                ui.selectable_value(&mut warp.quality, q, q.title());
                            }
                        });
                    ui.label(
                        "Drag the grid's points in the Camera view (Transform tool) to bend the \
                         artwork under it.",
                    );
                    if ui
                        .button("Reset points")
                        .on_hover_text("Flatten the grid (removes the points' keys too).")
                        .clicked()
                    {
                        warp.points.fill([
                            symphony_core::anim::Value::Constant(0.0),
                            symphony_core::anim::Value::Constant(0.0),
                        ]);
                    }
                }
                WarpKind::Points => {
                    ui.label(format!(
                        "{} point{}{}",
                        warp.pins.len(),
                        if warp.pins.len() == 1 { "" } else { "s" },
                        if warp.mesh.is_some() {
                            ", mesh built"
                        } else {
                            ""
                        }
                    ));
                    ui.add_enabled_ui(warp.mesh.is_none(), |ui| {
                        form::slider_row(
                            ui,
                            "Mesh detail",
                            None,
                            egui::Slider::new(&mut warp.density, 6.0..=120.0).suffix(" px"),
                        )
                        .on_hover_text("Smaller triangles bend more finely.");
                    });
                    ui.label(if warp.mesh.is_none() {
                        "In the Camera view (Transform tool), click the artwork to place points \
                         at the joints and ends you'll move; Alt-click removes one. Then build \
                         the mesh."
                    } else {
                        "Drag the points in the Camera view: the artwork bends as rigidly as it \
                         can, and only what's connected to a point follows it."
                    });
                    ui.horizontal(|ui| {
                        if warp.mesh.is_none() {
                            if ui
                                .add_enabled(!warp.pins.is_empty(), egui::Button::new("Build mesh"))
                                .clicked()
                            {
                                build_mesh_now = true;
                            }
                        } else if ui.button("Edit points").clicked() {
                            warp.mesh = None;
                        }
                        if ui
                            .add_enabled(!warp.pins.is_empty(), egui::Button::new("Clear points"))
                            .clicked()
                        {
                            warp.pins.clear();
                            warp.pin_moves.clear();
                            warp.mesh = None;
                        }
                    });
                }
            }
        }
        NodeKind::Drawing { column } => {
            if let Some(source) = s.doc.xsheet.column(*column) {
                property_heading(ui, "Exposure");
                form::value(ui, "Column", &source.name);
                form::value(
                    ui,
                    "Current drawing",
                    s.doc
                        .layer_of(*column)
                        .and_then(|layer| s.drawing_name(layer, s.frame))
                        .unwrap_or("Empty"),
                );
            }
        }
        NodeKind::Composite => combine_properties(ui, s, draft.id),
        NodeKind::Write => {
            property_heading(ui, "Write output");
            let input = s
                .doc
                .graph
                .input(draft.id, 0)
                .and_then(|id| s.doc.graph.node(id))
                .map(node_name);
            form::value(ui, "Source", input.unwrap_or("Disconnected"));
            let connected = input.is_some();
            layer_connections_menu(ui, s, draft.id);
            ui.add_enabled_ui(connected, |ui| {
                ui.menu_button("Export…", |ui| {
                    use symphony_render::Format;
                    for (label, format) in [
                        ("PNG sequence", Format::PngSequence),
                        ("Animated GIF", Format::AnimatedGif),
                        ("Movie (H.264 MP4)", Format::Mp4Movie),
                    ] {
                        if ui.button(label).clicked() {
                            ui.data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("write-export"),
                                    (draft.id, format),
                                )
                            });
                            ui.close();
                        }
                    }
                });
            });
            if !connected {
                hint(ui, "Connect an image to export this branch.");
            }
        }
        NodeKind::Display => {
            let input = s
                .doc
                .graph
                .input(draft.id, 0)
                .and_then(|from| s.doc.graph.node(from));
            property_heading(ui, "Camera");
            form::value(ui, "Input", input.map_or("Disconnected", node_name));
            form::value(
                ui,
                "Stage",
                &format!("{} × {}", s.doc.settings.width, s.doc.settings.height),
            );
            if let (Some(fov), Some(camera)) = (&mut draft.fov, &mut draft.camera) {
                lens_settings(ui, fov, &mut camera.lens);
            }
            if let Some(motion) = &mut draft.motion {
                form::section(ui, "camera-movement", "Camera movement", false, |ui| {
                    peg_value(ui, "Camera X", &mut motion.x, s.frame, s.animate);
                    peg_value(ui, "Camera Y", &mut motion.y, s.frame, s.animate);
                    peg_value(ui, "Dolly Z", &mut motion.dolly, s.frame, s.animate);
                });
            }
            if let Some(camera) = &mut draft.camera {
                let layers: Vec<(NodeId, String)> = s
                    .doc
                    .layers
                    .iter()
                    .filter_map(|l| Some((l.node, node_name(s.doc.graph.node(l.node)?).to_owned())))
                    .collect();
                camera_settings(ui, camera, &layers, s.frame, s.animate);
            }
        }
        NodeKind::Effect(Effect::Blur { radius, mode }) => {
            egui::ComboBox::from_label("Blur type")
                .selected_text(mode.title())
                .show_ui(ui, |ui| {
                    for choice in BlurMode::ALL {
                        if ui
                            .selectable_label(mode.title() == choice.title(), choice.title())
                            .clicked()
                            && mode.title() != choice.title()
                        {
                            *mode = choice;
                        }
                    }
                });
            let (label, suffix) = match mode {
                BlurMode::Motion { .. } => ("Distance", " px"),
                BlurMode::RadialSpin => ("Rotation", "°"),
                BlurMode::RadialZoom => ("Zoom amount", "%"),
                BlurMode::Variable { .. } => ("White Radius", " px"),
                _ => ("Radius", " px"),
            };
            // A motion trail has no radius: it blends earlier poses.
            if !matches!(mode, BlurMode::Trail { .. }) {
                form::slider_row(
                    ui,
                    label,
                    None,
                    egui::Slider::new(radius, 0.0..=128.0)
                        .step_by(0.1)
                        .suffix(suffix),
                );
            }
            blur_mode_form(ui, mode);
        }
        NodeKind::Effect(Effect::Time { step, offset }) => {
            property_row(ui, "Hold", |ui| {
                ui.add_sized(
                    [84.0, 24.0],
                    egui::DragValue::new(step).range(1..=24).suffix(" frames"),
                )
            })
            .on_hover_text("2 holds each pose for two frames (on twos), 3 on threes.");
            property_row(ui, "Offset", |ui| {
                ui.add_sized(
                    [84.0, 24.0],
                    egui::DragValue::new(offset)
                        .range(-10_000..=10_000)
                        .suffix(" frames"),
                )
            })
            .on_hover_text("Positive shows later frames, negative earlier ones.");
            hint(
                ui,
                "Retimes everything connected above it: drawings, pegs and effects.",
            );
        }
        NodeKind::Effect(Effect::Grain { amount, seed }) => {
            form::slider_row(
                ui,
                "Amount",
                None,
                egui::Slider::new(amount, 0.0..=1.0).step_by(0.01),
            );
            property_row(ui, "Seed", |ui| {
                ui.add_sized([84.0, 24.0], egui::DragValue::new(seed))
            });
        }
        NodeKind::Effect(Effect::Filter {
            filter,
            invert_matte,
        }) => filter_form(ui, filter, invert_matte),
        NodeKind::Effect(Effect::Mask { inverted }) => {
            ui.checkbox(inverted, "Invert matte")
                .on_hover_text("Cut away pixels covered by the matte.");
        }
        NodeKind::Effect(Effect::Texture {
            pattern,
            size,
            mode,
            amount,
        }) => {
            use symphony_core::graph::Surface::*;
            form::choice(
                ui,
                "Surface",
                None,
                pattern,
                &[(Paper, "Paper"), (Linen, "Linen"), (Dots, "Dots")],
            );
            if ui
                .button(if matches!(pattern, Image(_)) {
                    "Replace image…"
                } else {
                    "Load image…"
                })
                .on_hover_text("Tile a greyscale image over the input.")
                .clicked()
            {
                match crate::brush_import::choose_mask(false) {
                    Ok(Some(key)) => {
                        crate::brush_import::ensure_texture(&mut s.doc, key);
                        *pattern = Image(key);
                        *size = 1.;
                    }
                    Err(e) => s.note(e),
                    _ => {}
                }
            }
            form::slider_row(
                ui,
                "Scale",
                None,
                egui::Slider::new(size, 0.1..=64.0).logarithmic(true),
            );
            blend_controls(ui, mode, amount);
        }
        NodeKind::Effect(Effect::Blend { mode, amount }) => {
            blend_controls(ui, mode, amount);
            ui.label(
                egui::RichText::new("Blends what's connected above onto everything behind it.")
                    .font(theme::dense())
                    .color(theme::TEXT_SECONDARY),
            );
        }
        NodeKind::Effect(Effect::Opacity { amount }) => {
            let mut percent = *amount * 100.0;
            if form::slider_row(
                ui,
                "Opacity",
                None,
                egui::Slider::new(&mut percent, 0.0..=100.0)
                    .step_by(1.0)
                    .suffix("%"),
            )
            .changed()
            {
                *amount = percent / 100.0;
            }
        }
        NodeKind::Gradient(gradient) => {
            form::row(ui, "Start", None, |ui| {
                super::colour_picker::swatch(ui, &mut gradient.start)
            });
            form::row(ui, "End", None, |ui| {
                super::colour_picker::swatch(ui, &mut gradient.end)
            });
            form::slider_row(
                ui,
                "Angle",
                None,
                egui::Slider::new(&mut gradient.angle, 0.0..=360.0)
                    .step_by(0.1)
                    .suffix("°"),
            );
        }
        NodeKind::Chart(chart) => chart_form(ui, s, chart, draft.id),
        NodeKind::Code(code) => code_form(ui, s, code, draft.id, &draft.node.name),
    }
    // Pegs apply live, so the drawing moves as you drag a value: their
    // values carry their own keys (Auto-key writes them as you edit), so
    // the node itself is what changes. One drag is one undo step.
    if matches!(
        draft.node.kind,
        NodeKind::Peg(_)
            | NodeKind::Skeleton(_)
            | NodeKind::Bone(_)
            | NodeKind::MeshWarp(_)
            | NodeKind::Chart(_)
    ) && draft.node.kind != draft.initial.kind
        && draft.node.enabled == draft.initial.enabled
    {
        if let Some(before) = s.doc.graph.node(draft.id).cloned() {
            let mut after = before.clone();
            after.kind = draft.node.kind.clone();
            let key = format!("node-props-{}", draft.id.0);
            let root = s.doc.graph.rig_root(draft.id);
            let mut anchored_solution = None;
            if matches!(after.kind, NodeKind::Bone(_)) && s.doc.graph.rig_has_anchors(root, s.frame)
            {
                let mut preview = s.doc.graph.clone();
                if let Some(node) = preview.node_mut(draft.id) {
                    *node = after.clone();
                }
                anchored_solution = preview.solve_rig_translation(root, [0.0; 2], s.frame);
                if anchored_solution
                    .as_ref()
                    .is_some_and(|solution| !solution.feasible)
                {
                    s.note("This change would move a locked anchor.");
                    if let Some(current) = PropertyDraft::new(s, draft.id) {
                        *draft = current;
                    }
                    return;
                }
            }
            let name = if matches!(after.kind, NodeKind::Chart(_)) {
                "Change chart"
            } else {
                "Change transform"
            };
            s.history.apply_merged(
                &mut s.doc,
                name,
                &key,
                Edit::SetNodeProperties {
                    id: draft.id,
                    before,
                    after,
                },
            );
            if let Some(solution) = anchored_solution {
                super::rig_edit::apply_rig_solution(s, root, &key, solution, None);
                if let Some(current) = PropertyDraft::new(s, draft.id) {
                    *draft = current;
                }
                return;
            }
            draft.initial.kind = draft.node.kind.clone();
        }
    }
    // Building a mesh needs the artwork under the node: done on the
    // scene, then the form catches up.
    if build_mesh_now {
        if let Err(e) = super::warp_edit::build_mesh(s, draft.id) {
            s.note(e);
        }
        if let Some(current) = PropertyDraft::new(s, draft.id) {
            *draft = current;
        }
        return;
    }
    let camera_changed = draft.fov != draft.initial_fov
        || draft.motion != draft.initial_motion
        || draft.camera != draft.initial_camera;
    let changed =
        (draft.node != draft.initial || camera_changed) && !draft.node.name.trim().is_empty();
    let keyed = s.doc.graph.has_key(draft.id, s.frame);
    // A chart's timing lives in its points, not in node keys.
    let keyable = !matches!(draft.node.kind, NodeKind::Chart(_));
    // Every node applies its edits as you make them (D3.15): once the
    // pointer is up and no field is being typed in, so a drag or a typed
    // name is one undo step.
    let pointer_down = ui.input(|i| i.pointer.any_down());
    let busy = pointer_down || ui.memory(|m| m.focused().is_some());
    let animatable_changed = draft.node.enabled != draft.initial.enabled
        || draft.node.kind != draft.initial.kind
        || camera_changed;
    let use_key = animatable_changed && (s.animate || s.doc.graph.keys(draft.id).is_some());
    // A live drag keeps one undo step open until the pointer lets go.
    let live_id = egui::Id::unique(("node-properties-live", draft.id.0));
    let mut live_open = ui.data(|d| d.get_temp::<bool>(live_id)).unwrap_or(false);
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        match s.apply_mode {
            // Every moment: the scene (and the Camera view) follow the drag.
            ApplyMode::Live if changed && animatable_changed => {
                apply_properties_as(s, draft, use_key, false, Some("node-properties-live"));
                live_open = true;
            }
            ApplyMode::Live | ApplyMode::Release if changed && !busy => {
                if !animatable_changed {
                    apply_name(s, draft);
                } else {
                    apply_properties(s, draft, use_key, false);
                }
            }
            ApplyMode::Button if changed => {
                if symphony_ui::widgets::primary_button(ui, "Apply", true).clicked() {
                    if animatable_changed {
                        apply_properties(s, draft, use_key, false);
                    } else {
                        apply_name(s, draft);
                    }
                }
                if ui.button("Revert").clicked() {
                    if let Some(current) = PropertyDraft::new(s, draft.id) {
                        *draft = current;
                    }
                }
            }
            _ => {}
        }
        if live_open && !pointer_down {
            s.end_gesture();
            live_open = false;
        }
        if !keyable {
            return;
        }
        use symphony_ui::icons::{self, Icon};
        if icons::button(
            ui,
            if keyed {
                Icon::RemoveKeyframe
            } else {
                Icon::AddKeyframe
            },
            false,
            keyed || !draft.node.name.trim().is_empty(),
            &format!(
                "{} keyframe at frame {}",
                if keyed { "Delete" } else { "Set" },
                s.frame
            ),
        )
        .clicked()
        {
            apply_properties(s, draft, !keyed, keyed);
        }
        if keyed
            && ui
                .add_enabled(
                    !draft.node.name.trim().is_empty(),
                    egui::Button::new("Update key"),
                )
                .clicked()
        {
            apply_properties(s, draft, true, false);
        }
        ui.label(
            egui::RichText::new(format!("Frame {}", s.frame))
                .font(theme::dense())
                .color(theme::TEXT_SECONDARY),
        );
    });
    ui.data_mut(|d| d.insert_temp(live_id, live_open));
    if s.apply_mode == ApplyMode::Button && changed {
        hint(ui, "Not applied yet: press Apply to change the scene.");
    }
}

/// A Smart Chart's own properties: how it shows, and what's on it. The
/// points themselves are edited on the canvas.
fn chart_form(
    ui: &mut egui::Ui,
    s: &mut Session,
    chart: &mut symphony_core::chart::Chart,
    id: NodeId,
) {
    use symphony_core::chart::Role;
    property_row(ui, "Colour", |ui| {
        let shown = super::chart_edit::colour(chart, id);
        let mut rgb = [shown.r(), shown.g(), shown.b()];
        let before = rgb;
        super::colour_picker::rgb(ui, &mut rgb);
        if rgb != before {
            chart.colour = Some(rgb);
        }
    });
    super::chart_edit::colour_swatches(ui, chart, id);
    widgets::checkbox(ui, &mut chart.visible, "Show on the canvas")
        .on_hover_text("Hiding only hides the guide; what it drives is unchanged.");
    widgets::checkbox(ui, &mut chart.locked, "Lock")
        .on_hover_text("Shown, but its points can't be moved.");
    ui.add_space(6.0);
    let keys = chart.points.iter().filter(|p| p.role == Role::Key).count();
    let breakdowns = chart.points.len() - keys;
    let summary = match chart.range() {
        Some((a, b)) if a != b => format!(
            "Frames {a} to {b} · {keys} key{} · {breakdowns} breakdown{}",
            if keys == 1 { "" } else { "s" },
            if breakdowns == 1 { "" } else { "s" },
        ),
        Some((a, _)) => format!("One point, on frame {a}"),
        None => "No points yet".to_owned(),
    };
    ui.label(summary);
    super::chart_edit::follow_toggle(ui, s, id);
    // The point on this frame, with every setting the canvas bar has.
    if let Some(pid) = chart.point_on(s.frame).map(|p| p.id) {
        ui.add_space(8.0);
        property_heading(ui, &format!("Point on frame {}", s.frame));
        super::chart_edit::point_controls(ui, chart, pid);
    } else {
        ui.label(
            egui::RichText::new(
                "With the Transform tool, click the canvas to place the chart on the \
                 current frame; drag a point to move it.",
            )
            .font(theme::dense())
            .color(theme::TEXT_SECONDARY),
        );
    }
}

fn apply_name(s: &mut Session, draft: &mut PropertyDraft) {
    if let Some(before) = s.doc.graph.node(draft.id).cloned() {
        let mut after = before.clone();
        after.name.clone_from(&draft.node.name);
        if before != after {
            s.history.apply(
                &mut s.doc,
                "Rename node",
                vec![Edit::SetNodeProperties {
                    id: draft.id,
                    before,
                    after,
                }],
            );
        }
        if let Some(current) = PropertyDraft::new(s, draft.id) {
            *draft = current;
        }
    }
}

fn apply_properties(s: &mut Session, draft: &mut PropertyDraft, key: bool, delete: bool) {
    apply_properties_as(s, draft, key, delete, None);
}

/// [`apply_properties`], into the open undo step `merge` when given (a
/// live drag: one undo step however many moments it changed).
fn apply_properties_as(
    s: &mut Session,
    draft: &mut PropertyDraft,
    key: bool,
    delete: bool,
    merge: Option<&str>,
) {
    let id = draft.id;
    let Some(before) = s.doc.graph.node(id).cloned() else {
        return;
    };
    let mut after = if key || delete {
        before.clone()
    } else {
        draft.node.clone()
    };
    let mut edits = Vec::new();
    if key {
        after.name.clone_from(&draft.node.name);
    }
    if key || delete {
        let before_keys = s.doc.graph.keys(id).cloned().unwrap_or_default();
        let mut after_keys = before_keys.clone();
        if delete {
            after_keys.remove(&s.frame);
        } else {
            after_keys.insert(s.frame, NodeKey::from_node(&draft.node));
        }
        if before_keys != after_keys {
            edits.push(Edit::SetNodeKeys {
                id,
                before: before_keys,
                after: after_keys,
            });
        }
        if let NodeKind::Peg(peg) | NodeKind::Skeleton(peg) = if delete {
            &before.kind
        } else {
            &draft.node.kind
        } {
            use symphony_core::anim::Value;
            let mut peg = peg.clone();
            if !delete {
                peg.scale_x.get_or_insert(Value::Constant(1.0));
                peg.scale_y.get_or_insert(Value::Constant(1.0));
            }
            for value in [&mut peg.x, &mut peg.y, &mut peg.z, &mut peg.rotation]
                .into_iter()
                .chain(peg.scale_x.iter_mut())
                .chain(peg.scale_y.iter_mut())
                .chain(peg.tilt.iter_mut().flat_map(|angles| angles.iter_mut()))
            {
                if delete {
                    value.remove_key(s.frame);
                } else {
                    value.set_key(s.frame, value.at(s.frame));
                }
            }
            after.kind = if matches!(before.kind, NodeKind::Skeleton(_)) {
                NodeKind::Skeleton(peg)
            } else {
                NodeKind::Peg(peg)
            };
        }
        if let NodeKind::Bone(bone) = if delete {
            &before.kind
        } else {
            &draft.node.kind
        } {
            let mut bone = bone.clone();
            for value in bone.values_mut() {
                if delete {
                    value.remove_key(s.frame);
                } else {
                    value.set_key(s.frame, value.at(s.frame));
                }
            }
            after.kind = NodeKind::Bone(bone);
        }
        if let NodeKind::Code(code) = if delete {
            &before.kind
        } else {
            &draft.node.kind
        } {
            let mut code = code.clone();
            if delete {
                code.remove_keys(s.frame);
            } else {
                code.key_all(s.frame, &code_defaults(&code.source));
            }
            after.kind = NodeKind::Code(code);
        }
        if let NodeKind::MeshWarp(warp) = if delete {
            &before.kind
        } else {
            &draft.node.kind
        } {
            let mut warp = warp.clone();
            for value in [&mut warp.x, &mut warp.y, &mut warp.width, &mut warp.height]
                .into_iter()
                .chain(warp.points.iter_mut().flatten())
            {
                if delete {
                    value.remove_key(s.frame);
                } else {
                    value.set_key(s.frame, value.at(s.frame));
                }
            }
            after.kind = NodeKind::MeshWarp(warp);
        }
    }
    if let Some(fov) = draft.fov {
        use symphony_core::anim::Value;
        let before = s.doc.camera_fov.clone();
        let mut after = before.clone();
        if delete {
            after.remove_key(s.frame);
        } else if key
            || (fov != draft.initial_fov.unwrap_or(fov) && matches!(before, Value::Keys(_)))
        {
            after.set_key(s.frame, fov);
        } else if fov != draft.initial_fov.unwrap_or(fov) {
            after = Value::Constant(fov);
        }
        if let Some(motion) = &draft.motion {
            let before = s.doc.camera_motion.clone();
            let mut after = if delete {
                before.clone()
            } else {
                motion.clone()
            };
            for value in [&mut after.x, &mut after.y, &mut after.dolly] {
                if delete {
                    value.remove_key(s.frame);
                } else if key {
                    value.set_key(s.frame, value.at(s.frame));
                }
            }
            if before != after {
                edits.push(Edit::SetCameraMotion { before, after });
            }
        }
        if before != after {
            edits.push(Edit::SetCameraFov { before, after });
        }
    }
    if let Some(camera) = &draft.camera {
        let before = s.doc.camera.clone();
        let mut after = if delete {
            before.clone()
        } else {
            camera.clone()
        };
        for (_, value) in after.values_mut() {
            if delete {
                value.remove_key(s.frame);
            } else if key {
                value.set_key(s.frame, value.at(s.frame));
            }
        }
        if before != after {
            edits.push(Edit::SetCamera {
                before: Box::new(before),
                after: Box::new(after),
            });
        }
    }
    if before != after {
        edits.push(Edit::SetNodeProperties { id, before, after });
    }
    let action = if delete {
        "Delete node key"
    } else if key {
        "Set node key"
    } else {
        "Change node properties"
    };
    match merge {
        Some(gesture) => {
            for edit in edits {
                s.history.apply_merged(&mut s.doc, action, gesture, edit);
            }
        }
        None => s.history.apply(&mut s.doc, action, edits),
    }
    if let Some(current) = PropertyDraft::new(s, id) {
        *draft = current;
    }
}

fn peg_value(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut symphony_core::anim::Value,
    frame: u32,
    animate: bool,
) -> bool {
    use symphony_core::anim::Value;
    let mut number = value.at(frame);
    let changed = property_row(ui, label, |ui| {
        ui.add_sized([84.0, 24.0], egui::DragValue::new(&mut number).speed(0.1))
            .changed()
    });
    if changed {
        match value {
            Value::Constant(current) if !animate => *current = number,
            _ => value.set_key(frame, number),
        }
    }
    changed
}

/// One of the Camera's numbers, as a slider. Whole steps of `decimals`
/// places, and a short number: egui sizes the number's box by its text,
/// and a box wider than a slider row leaves makes the window grow.
fn camera_slider(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
    (prefix, suffix): (&str, &str),
) -> bool {
    let step = 10f64.powi(-(decimals as i32));
    form::slider_row(
        ui,
        label,
        Some(help),
        egui::Slider::new(value, range)
            .step_by(step)
            .fixed_decimals(decimals)
            .prefix(prefix)
            .suffix(suffix),
    )
    .changed()
}

/// A setting that can have keys, as a slider: in Animate mode (or once it
/// has keys) a change keys this frame.
#[expect(
    clippy::too_many_arguments,
    reason = "a slider's label, help, range and text, plus the frame"
)]
fn keyed_slider(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    value: &mut symphony_core::anim::Value,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
    text: (&str, &str),
    (frame, animate): (u32, bool),
) {
    use symphony_core::anim::Value;
    let mut number = value.at(frame);
    if camera_slider(ui, label, help, &mut number, range, decimals, text) {
        match value {
            Value::Constant(current) if !animate => *current = number,
            _ => value.set_key(frame, number),
        }
    }
}

/// A 0-to-1 amount, as a slider.
fn amount(ui: &mut egui::Ui, label: &str, help: &str, value: &mut f32) {
    camera_slider(ui, label, help, value, 0.0..=1.0, 2, ("", ""));
}

/// The Camera's lens: one from the kit, its length, and its kind with
/// that kind's own settings.
pub(crate) fn lens_settings(
    ui: &mut egui::Ui,
    fov: &mut f32,
    lens: &mut symphony_core::camera::Lens,
) {
    use symphony_core::camera::{fov_of_mm, mm_of_fov, Lens, KIT};
    let mm = mm_of_fov(*fov);
    let current = KIT
        .iter()
        .find(|(_, length, kind)| (mm - length).abs() < 0.5 && kind == lens)
        .map_or_else(
            || format!("{mm:.0} mm {}", lens.title().to_lowercase()),
            |(name, _, _)| (*name).to_owned(),
        );
    form::row(
        ui,
        "Lens",
        Some("A lens from the camera bag: picks its length and kind."),
        |ui| {
            egui::ComboBox::from_id_salt("camera-lens-kit")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (name, length, kind) in KIT {
                        if ui.selectable_label(false, name).clicked() {
                            *fov = fov_of_mm(length);
                            *lens = kind;
                        }
                    }
                });
        },
    );
    let mut length = mm;
    if form::slider_row(
        ui,
        "Focal length",
        Some("As on a full-frame camera: short is wide, long is close and flat."),
        // Whole millimetres: a stepped logarithmic slider's number keeps
        // growing its box, and the window with it.
        egui::Slider::new(&mut length, 8.0..=300.0)
            .logarithmic(true)
            .fixed_decimals(0)
            .suffix(" mm"),
    )
    .changed()
    {
        *fov = fov_of_mm(length);
    }
    egui::CollapsingHeader::new(format!("Field of view · {:.1}°", *fov))
        .id_salt("camera-lens")
        .show(ui, |ui| {
            form::choice(
                ui,
                "Framing",
                None,
                fov,
                &[(35.0, "Tight"), (60.0, "Standard"), (90.0, "Wide")],
            );
            form::slider_row(
                ui,
                "Horizontal FOV",
                None,
                egui::Slider::new(fov, 6.0..=150.0)
                    .step_by(0.1)
                    .fixed_decimals(1)
                    .suffix("°"),
            );
        });
    form::row(
        ui,
        "Lens type",
        Some("Special lenses bend the picture or blur parts of it by where they are."),
        |ui| {
            egui::ComboBox::from_id_salt("camera-lens-kind")
                .selected_text(lens.title())
                .show_ui(ui, |ui| {
                    for kind in Lens::KINDS {
                        if ui
                            .selectable_label(kind.title() == lens.title(), kind.title())
                            .clicked()
                            && kind.title() != lens.title()
                        {
                            *lens = kind;
                        }
                    }
                });
        },
    );
    let signed = |ui: &mut egui::Ui, label: &str, help: &str, v: &mut f32| {
        camera_slider(ui, label, help, v, -1.0..=1.0, 2, ("", ""));
    };
    let pixels = |ui: &mut egui::Ui, label: &str, help: &str, v: &mut f32| {
        camera_slider(ui, label, help, v, 0.0..=60.0, 0, ("", " px"));
    };
    match lens {
        Lens::Standard { distortion } => signed(
            ui,
            "Distortion",
            "Below 0 straight lines bow out (barrel), above 0 in (pincushion).",
            distortion,
        ),
        Lens::Fisheye {
            amount: bend,
            circular,
        } => {
            amount(
                ui,
                "Bend",
                "How far the picture bends around its middle.",
                bend,
            );
            form::toggle(
                ui,
                circular,
                "Circular",
                Some("The round picture a full fisheye makes, black around it."),
            );
        }
        Lens::Anamorphic { squeeze, streaks } => {
            form::choice(
                ui,
                "Squeeze",
                Some("How much taller than wide out-of-focus blur is."),
                squeeze,
                &[(1.33, "1.33×"), (1.5, "1.5×"), (2.0, "2×")],
            );
            amount(
                ui,
                "Streaks",
                "Long blue streaks from bright lights.",
                streaks,
            );
            hint(
                ui,
                "Pair it with Cinematic 2.39 in the Camera toolbar's Bars, and with Depth of \
                 field for oval bokeh.",
            );
        }
        Lens::TiltShift {
            angle,
            position,
            width,
            blur,
        } => {
            camera_slider(
                ui,
                "Angle",
                "The sharp band's angle.",
                angle,
                -90.0..=90.0,
                0,
                ("", "°"),
            );
            signed(
                ui,
                "Position",
                "Where the sharp band is: top to bottom.",
                position,
            );
            amount(ui, "Sharp band", "How wide the sharp band is.", width);
            pixels(
                ui,
                "Blur",
                "How soft the picture gets away from the band.",
                blur,
            );
        }
        Lens::SweetSpot { centre, size, blur } => {
            signed(
                ui,
                "Spot across",
                "Where the sharp spot is, left to right.",
                &mut centre[0],
            );
            signed(
                ui,
                "Spot down",
                "Where the sharp spot is, top to bottom.",
                &mut centre[1],
            );
            amount(ui, "Spot size", "How big the sharp spot is.", size);
            pixels(
                ui,
                "Blur",
                "How soft the picture gets around the spot.",
                blur,
            );
        }
        Lens::Swirl { amount: swirl } => amount(
            ui,
            "Swirl",
            "The picture swirls around the middle, more toward the edges.",
            swirl,
        ),
        Lens::Pinhole { softness, falloff } => {
            amount(ui, "Softness", "No lens: nothing is quite sharp.", softness);
            amount(ui, "Falloff", "Light falls off toward the edges.", falloff);
        }
    }
}

/// The Camera node's depth of field, light and look
/// (symphony_core::camera), each in its own folding section.
fn camera_settings(
    ui: &mut egui::Ui,
    camera: &mut symphony_core::camera::CameraSettings,
    layers: &[(NodeId, String)],
    frame: u32,
    animate: bool,
) {
    use symphony_core::camera::{FocusOn, Medium, Preset};
    use symphony_core::graph::{Bokeh, BokehShape};
    let keys = (frame, animate);
    let dof = &mut camera.focus;
    let title = if dof.on {
        format!("Depth of field · f/{}", dof.aperture.at(frame))
    } else {
        "Depth of field".to_owned()
    };
    form::section(ui, "camera-focus", &title, dof.on, |ui| {
        form::toggle(
            ui,
            &mut dof.on,
            "Blur by depth",
            Some("Artwork nearer or farther than the focus blurs, by its depth (a peg's Z)."),
        );
        if !dof.on {
            return;
        }
        let focus_name = match dof.focus {
            FocusOn::Stage => "The stage".to_owned(),
            FocusOn::Depth => "A distance".to_owned(),
            FocusOn::Layer(node) => layers
                .iter()
                .find(|(id, _)| *id == node)
                .map_or("A removed layer".to_owned(), |(_, name)| name.clone()),
        };
        form::row(
            ui,
            "Focus on",
            Some("What stays sharp. A layer keeps focus as it moves in depth."),
            |ui| {
                egui::ComboBox::from_id_salt("camera-focus-on")
                    .selected_text(focus_name)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut dof.focus, FocusOn::Stage, "The stage");
                        for (node, name) in layers {
                            ui.selectable_value(&mut dof.focus, FocusOn::Layer(*node), name);
                        }
                        ui.selectable_value(&mut dof.focus, FocusOn::Depth, "A distance");
                    });
            },
        );
        if dof.focus == FocusOn::Depth {
            keyed_slider(
                ui,
                "Focus distance",
                "The depth in focus, as a peg's Z: more is farther. Key it for a focus pull.",
                &mut dof.depth,
                -1000.0..=4000.0,
                0,
                ("", ""),
                keys,
            );
        }
        keyed_slider(
            ui,
            "Aperture",
            "The f-number. Lower blurs more (f/1.4); higher keeps more sharp (f/16).",
            &mut dof.aperture,
            1.0..=22.0,
            1,
            ("f/", ""),
            keys,
        );
        let mut lens = match dof.bokeh {
            None => 0,
            Some(Bokeh {
                shape: BokehShape::Blades,
                ..
            }) => 2,
            Some(_) => 1,
        };
        if form::choice(
            ui,
            "Blur",
            Some("Soft, or in the lens's shape: bright spots become disks or polygons."),
            &mut lens,
            &[(0, "Soft"), (1, "Round"), (2, "Blades")],
        ) {
            dof.bokeh = match lens {
                0 => None,
                1 => Some(Bokeh::default()),
                _ => Some(Bokeh {
                    shape: BokehShape::Blades,
                    ..Bokeh::default()
                }),
            };
        }
    });

    let light = &mut camera.light;
    form::section(ui, "camera-light", "Light", false, |ui| {
        form::toggle(
            ui,
            &mut light.on,
            "Use these",
            Some("Off leaves the picture's light as it is, keeping the settings."),
        );
        keyed_slider(
            ui,
            "Exposure",
            "In stops: +1 doubles the light, -1 halves it.",
            &mut light.exposure,
            -4.0..=4.0,
            1,
            ("", ""),
            keys,
        );
        camera_slider(
            ui,
            "Temperature",
            "Cooler (blue) to warmer (orange).",
            &mut light.temperature,
            -1.0..=1.0,
            2,
            ("", ""),
        );
        camera_slider(
            ui,
            "Tint",
            "Greener to more magenta.",
            &mut light.tint,
            -1.0..=1.0,
            2,
            ("", ""),
        );
        camera_slider(
            ui,
            "Saturation",
            "0 is grey, 1 as it is.",
            &mut light.saturation,
            0.0..=2.0,
            2,
            ("", ""),
        );
        amount(
            ui,
            "Glow",
            "Bright parts glow into what's around them.",
            &mut light.glow,
        );
        if light.glow > 0.0 {
            amount(
                ui,
                "Glow from",
                "How bright a part must be to glow.",
                &mut light.glow_threshold,
            );
            camera_slider(
                ui,
                "Glow size",
                "How far the glow spreads.",
                &mut light.glow_size,
                1.0..=120.0,
                0,
                ("", " px"),
            );
        }
        amount(
            ui,
            "Halation",
            "Film's red-orange halo around bright edges.",
            &mut light.halation,
        );
        amount(ui, "Vignette", "Darker corners.", &mut light.vignette);
        amount(
            ui,
            "Lens flare",
            "Coloured ghosts of bright lights, across the middle.",
            &mut light.flare,
        );
    });

    let matching = Preset::matching(camera);
    let title = match matching {
        Some(Preset::Clean) | None => "Look".to_owned(),
        Some(p) => format!("Look · {}", p.title()),
    };
    form::section(ui, "camera-look", &title, false, |ui| {
        let mut chosen = matching;
        let options: Vec<(Option<Preset>, &str)> =
            Preset::ALL.iter().map(|p| (Some(*p), p.title())).collect();
        if form::choice(
            ui,
            "Start from",
            Some("Sets the light and look together. Exposure and focus stay."),
            &mut chosen,
            &options,
        ) {
            if let Some(p) = chosen {
                p.apply(camera);
            }
        }
        let look = &mut camera.look;
        form::toggle(
            ui,
            &mut look.on,
            "Use these",
            Some("Off records a clean picture, keeping the settings."),
        );
        form::choice(
            ui,
            "Records on",
            Some("Film and tape each add their own flaws, below."),
            &mut look.medium,
            &Medium::ALL.map(|m| (m, m.title())),
        );
        amount(
            ui,
            "Softness",
            "A softer lens, or fewer lines of resolution.",
            &mut look.softness,
        );
        camera_slider(
            ui,
            "Colour fringes",
            "Red and blue part toward the corners, as in a cheap lens.",
            &mut look.fringe,
            0.0..=8.0,
            1,
            ("", " px"),
        );
        amount(ui, "Grain", "New on every frame.", &mut look.grain);
        match look.medium {
            Medium::Film => {
                amount(
                    ui,
                    "Gate weave",
                    "The picture shifts a little each frame.",
                    &mut look.weave,
                );
                amount(
                    ui,
                    "Flicker",
                    "Brightness changes from frame to frame.",
                    &mut look.flicker,
                );
                amount(ui, "Dust", "Specks and the odd hair.", &mut look.dust);
            }
            Medium::Vhs => {
                amount(
                    ui,
                    "Colour bleed",
                    "Colour smears sideways past the edges.",
                    &mut look.bleed,
                );
                amount(
                    ui,
                    "Scanlines",
                    "Dark lines across the picture.",
                    &mut look.scanlines,
                );
                amount(
                    ui,
                    "Tracking",
                    "Rows jitter, a band of noise rolls through and the bottom tears.",
                    &mut look.tracking,
                );
            }
            Medium::Digital => {}
        }
    });
}

fn preview(ctx: &egui::Context, s: &Session, state: &mut NodeViewState) {
    if !state.preview_open {
        return;
    }
    egui::Window::new("Display render")
        .constrain_to(crate::floating_window_bounds(ctx))
        .default_size([640., 420.])
        .open(&mut state.preview_open)
        .collapsible(false)
        .show(ctx, |ui| {
            let refresh = ui.button("Render current frame").clicked();
            if refresh || state.preview.is_none() {
                let w = s.doc.settings.width.max(1);
                let h = s.doc.settings.height.max(1);
                let scale = (640.0 / w.max(h) as f32).min(1.0);
                let (w, h) = (
                    (w as f32 * scale).round().max(1.0) as u32,
                    (h as f32 * scale).round().max(1.0) as u32,
                );
                if let Some(image) = symphony_render::render_frame(&s.doc, s.frame, w, h) {
                    state.preview = Some(ctx.load_texture(
                        "node-display-preview",
                        egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            image.as_raw(),
                        ),
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
            if let Some(texture) = &state.preview {
                ui.add(
                    egui::Image::new(texture).max_size(ui.available_size().max(Vec2::splat(1.))),
                );
            } else {
                ui.label("Couldn’t render the current frame.");
            }
        });
}

/// The space kept between node cards.
const NODE_GAP: f32 = 18.0;

/// Where nodes sit before they're moved: pegs over their drawings in a
/// row, then the Composite and the Camera.
fn default_positions(s: &Session) -> BTreeMap<NodeId, Vec2> {
    let mut positions = BTreeMap::new();
    let middle = s.doc.layers.len().saturating_sub(1) as f32 / 2.0;
    for (index, layer) in s.doc.layers.iter().enumerate() {
        let x = (index as f32 - middle) * (W + 26.0);
        positions.insert(layer.peg, Vec2::new(x, 43.0));
        positions.insert(layer.node, Vec2::new(x, 120.0));
    }
    positions.insert(s.doc.composite, Vec2::new(0.0, 209.0));
    positions.insert(s.doc.display, Vec2::new(0.0, 291.0));
    positions
}

/// A node's centre in graph space: stored, else its default place.
fn node_position(s: &Session, id: NodeId, defaults: &BTreeMap<NodeId, Vec2>) -> Vec2 {
    s.doc
        .node_positions
        .get(&id)
        .map(|p| Vec2::new(p[0], p[1]))
        .or_else(|| defaults.get(&id).copied())
        .unwrap_or_else(|| Vec2::new(W + 36.0, 43.0 + id.0 as f32 * 58.0))
}

/// Push overlapping cards apart (along whichever way they overlap less)
/// until none overlap, with a gap. `fixed` cards stay; a pair with one
/// fixed card moves only the other.
fn relax(
    positions: &mut BTreeMap<NodeId, Vec2>,
    width: impl Fn(NodeId) -> f32,
    fixed: &BTreeSet<NodeId>,
) {
    let ids: Vec<NodeId> = positions.keys().copied().collect();
    let widths: Vec<f32> = ids.iter().map(|&id| width(id)).collect();
    for _ in 0..80 {
        let mut moved = false;
        for i in 0..ids.len() {
            for j in i + 1..ids.len() {
                let (a, b) = (positions[&ids[i]], positions[&ids[j]]);
                let d = b - a;
                let ox = (widths[i] + widths[j]) / 2.0 + NODE_GAP - d.x.abs();
                let oy = H + NODE_GAP - d.y.abs();
                if ox <= 0.0 || oy <= 0.0 {
                    continue;
                }
                // Out along the smaller overlap (ties go sideways).
                let push = if ox <= oy * 1.2 {
                    let side = if d.x != 0.0 {
                        d.x.signum()
                    } else if i < j {
                        1.0
                    } else {
                        -1.0
                    };
                    Vec2::new(ox * side, 0.0)
                } else {
                    let side = if d.y != 0.0 { d.y.signum() } else { 1.0 };
                    Vec2::new(0.0, oy * side)
                };
                let (fa, fb) = (fixed.contains(&ids[i]), fixed.contains(&ids[j]));
                let (ka, kb) = match (fa, fb) {
                    (true, true) => continue,
                    (true, false) => (0.0, 1.0),
                    (false, true) => (1.0, 0.0),
                    (false, false) => (0.5, 0.5),
                };
                *positions.get_mut(&ids[i]).unwrap() -= push * ka;
                *positions.get_mut(&ids[j]).unwrap() += push * kb;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    // A card squeezed between others can bounce between them: give any
    // free card still overlapping the nearest clear spot, trying sideways
    // first (the graph flows top to bottom).
    let clear = |positions: &BTreeMap<NodeId, Vec2>, k: usize, at: Vec2| {
        ids.iter().enumerate().all(|(j, id)| {
            if j == k {
                return true;
            }
            let d = positions[id] - at;
            d.x.abs() >= (widths[k] + widths[j]) / 2.0 + NODE_GAP - 0.01
                || d.y.abs() >= H + NODE_GAP - 0.01
        })
    };
    for k in 0..ids.len() {
        if fixed.contains(&ids[k]) {
            continue;
        }
        let here = positions[&ids[k]];
        if clear(positions, k, here) {
            continue;
        }
        let step = 12.0;
        let spot = (1..200)
            .flat_map(|n| {
                let d = n as f32 * step;
                [
                    Vec2::new(d, 0.0),
                    Vec2::new(-d, 0.0),
                    Vec2::new(0.0, d),
                    Vec2::new(0.0, -d),
                ]
            })
            .map(|offset| here + offset)
            .find(|&at| clear(positions, k, at));
        if let Some(at) = spot {
            positions.insert(ids[k], at);
        }
    }
}

/// The moves (as edits) that clear every overlap, with `overrides`
/// standing in for those nodes' positions and `fixed` nodes staying put.
fn make_room(
    s: &Session,
    fixed: &BTreeSet<NodeId>,
    overrides: &BTreeMap<NodeId, Vec2>,
) -> Vec<Edit> {
    let defaults = default_positions(s);
    let before: BTreeMap<NodeId, Vec2> = s
        .doc
        .graph
        .nodes()
        .map(|(id, _)| (id, node_position(s, id, &defaults)))
        .collect();
    let mut after = before.clone();
    after.extend(overrides.iter().map(|(&id, &p)| (id, p)));
    relax(&mut after, |id| card_width(&s.doc.graph, id), fixed);
    after
        .into_iter()
        .filter(|(id, p)| !overrides.contains_key(id) && (before[id] - *p).length() > 0.5)
        .map(|(id, p)| Edit::MoveNode {
            id,
            before: s.doc.node_positions.get(&id).copied(),
            after: [p.x, p.y],
        })
        .collect()
}

/// The nearest place to `at` where a new card of `width` overlaps none
/// of the existing ones (it moves; they don't).
fn free_spot(s: &Session, at: [f32; 2], width: f32) -> [f32; 2] {
    free_spot_with(s, at, width, None)
}

fn free_spot_with(
    s: &Session,
    at: [f32; 2],
    width: f32,
    pending: Option<(NodeId, [f32; 2])>,
) -> [f32; 2] {
    let defaults = default_positions(s);
    let mut positions: BTreeMap<NodeId, Vec2> = s
        .doc
        .graph
        .nodes()
        .map(|(id, _)| (id, node_position(s, id, &defaults)))
        .collect();
    if let Some((id, [x, y])) = pending {
        positions.insert(id, Vec2::new(x, y));
    }
    let fixed: BTreeSet<NodeId> = positions.keys().copied().collect();
    let new = NodeId(usize::MAX);
    positions.insert(new, Vec2::new(at[0], at[1]));
    relax(
        &mut positions,
        |id| {
            if id == new {
                width
            } else {
                card_width(&s.doc.graph, id)
            }
        },
        &fixed,
    );
    let p = positions[&new];
    [p.x, p.y]
}

mod crossings;
mod layout;

/// The first row a node can occupy. Connections can push it later, so
/// effects on a composite and nested composites retain top-down flow.
fn arrange_band(kind: &NodeKind) -> usize {
    match kind {
        NodeKind::Peg(_)
        | NodeKind::Skeleton(_)
        | NodeKind::Bone(_)
        | NodeKind::MeshWarp(_)
        | NodeKind::Chart(_) => 0,
        NodeKind::Drawing { .. } | NodeKind::Gradient(_) => 1,
        NodeKind::Effect(_) | NodeKind::Code(_) => 2,
        NodeKind::Composite => 3,
        NodeKind::Display | NodeKind::Write => 4,
    }
}

pub fn arrange(s: &mut Session, state: &mut NodeViewState) {
    layout::arrange(s, state);
}

fn card_width(graph: &symphony_core::graph::Graph, id: NodeId) -> f32 {
    if graph
        .node(id)
        .is_some_and(|node| matches!(node.kind, NodeKind::Composite))
    {
        let count = graph.links().iter().filter(|link| link.to == id).count() + 1;
        W.max(count as f32 * 16.0 + 16.0)
    } else {
        W
    }
}

/// Every node type has its own colour, the same everywhere: card tint,
/// edge and the cables leaving it. Blue (selection), amber (time) and red
/// (danger) are kept for their meanings. Types beyond the table reuse a
/// table colour shifted lighter or darker, so they read as related.
pub fn kind_colour(kind: &NodeKind) -> egui::Color32 {
    const TABLE: [(&str, (u8, u8, u8)); 20] = [
        ("Drawing", (111, 194, 168)),
        ("Peg", (186, 150, 222)),
        ("Skeleton", (181, 139, 196)),
        ("Bone", (215, 180, 215)),
        ("Mesh Warp", (214, 168, 232)),
        ("Combine", (128, 182, 214)),
        ("Camera", (214, 214, 220)),
        ("Write", (168, 172, 180)),
        ("Blur", (222, 143, 160)),
        ("Grain", (196, 176, 128)),
        ("Opacity", (150, 206, 222)),
        ("Blend Modes", (232, 156, 122)),
        ("Gradient", (172, 204, 118)),
        ("Smart Chart", (240, 122, 160)),
        ("Time", (120, 200, 180)),
        ("Shake", (236, 186, 96)),
        // Motions are one family with Shake: golds a shade apart.
        ("Orbit", (226, 196, 110)),
        ("Bounce", (244, 176, 88)),
        ("Pendulum", (216, 178, 104)),
        ("Spin", (240, 200, 128)),
    ];
    // Filters are one family: a mauve, a shade lighter or darker each.
    if let NodeKind::Effect(Effect::Filter { filter, .. }) = kind {
        let i = Filter::ALL
            .iter()
            .position(|f| f.title() == filter.title())
            .unwrap_or(0);
        let shift = 0.72 + 0.56 * i as f32 / (Filter::ALL.len() - 1) as f32;
        let f = |v: f32| (v * shift).round().clamp(0.0, 255.0) as u8;
        return egui::Color32::from_rgb(f(204.0), f(158.0), f(206.0));
    }
    let label = kind_label(kind);
    if let Some((_, (r, g, b))) = TABLE.iter().find(|(name, _)| *name == label) {
        return egui::Color32::from_rgb(*r, *g, *b);
    }
    // Out of colours: a stable cousin of one in the table.
    let hash = label.bytes().fold(2166136261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16777619)
    });
    let (_, (r, g, b)) = TABLE[hash as usize % TABLE.len()];
    let shift = if hash & 0x100 == 0 { 0.82 } else { 1.12 };
    let f = |v: u8| ((f32::from(v) * shift).round().clamp(0.0, 255.0)) as u8;
    egui::Color32::from_rgb(f(r), f(g), f(b))
}

fn peg_colour(graph: &symphony_core::graph::Graph, id: NodeId) -> Option<egui::Color32> {
    graph.node(id).map(|n| kind_colour(&n.kind))
}

fn minimap(painter: &egui::Painter, viewport: Rect, bounds: Rect) {
    if !bounds.is_finite()
        || viewport.contains_rect(bounds)
        || viewport.width() <= 16.0
        || viewport.height() <= 16.0
    {
        return;
    }
    let full = bounds.union(viewport);
    let size = (viewport.size() * 0.35).min(Vec2::new(116.0, 68.0));
    let scale = (size.x / full.width()).min(size.y / full.height());
    let map = Rect::from_min_size(
        viewport.right_bottom() - full.size() * scale - Vec2::splat(12.0),
        full.size() * scale,
    );
    let visible = Rect::from_min_size(
        map.min + (viewport.min - full.min) * scale,
        viewport.size() * scale,
    );
    let softness = egui::Shadow {
        offset: [0, 1],
        blur: 8,
        spread: 0,
        color: theme::SHADOW.gamma_multiply(0.62),
    };
    painter.add(softness.as_shape(map, 4));
    painter.rect(
        map,
        4.0,
        theme::BG_RAISED.gamma_multiply(0.86),
        Stroke::new(1.0, theme::LINE_STRONG.gamma_multiply(0.8)),
        StrokeKind::Inside,
    );
    painter.rect_stroke(
        visible,
        2.0,
        Stroke::new(1.0, theme::ACCENT_SELECT),
        StrokeKind::Inside,
    );
}

fn select_in_graph(s: &mut Session, state: &mut NodeViewState, id: NodeId, extend: bool) {
    if !extend {
        state.selection.clear();
    }
    state.selection.insert(id);
    s.select_graph_node(id, true);
}

pub fn zoom_by_keyboard(state: &mut NodeViewState, zoom_in: bool) {
    state.keyboard_zoom = Some(if zoom_in { 1.2 } else { 1.0 / 1.2 });
}

/// What a node is grouped and placed as: a bone goes with its skeleton.
fn owner(graph: &symphony_core::graph::Graph, id: NodeId) -> NodeId {
    if graph.bone(id).is_some() {
        graph.rig_root(id)
    } else {
        id
    }
}

/// The input ports a node's card shows. A Composite gets one empty port
/// past its used ones when `free` is set.
fn node_ports(
    graph: &symphony_core::graph::Graph,
    id: NodeId,
    node: &Node,
    has_chart: bool,
    free: bool,
) -> Vec<usize> {
    if matches!(node.kind, NodeKind::Composite) {
        let mut used: Vec<_> = graph
            .links()
            .iter()
            .filter(|l| l.to == id)
            .map(|l| l.port)
            .collect();
        used.sort_unstable();
        used.dedup();
        if free {
            let next = (0..)
                .find(|port| used.binary_search(port).is_err())
                .unwrap_or(0);
            used.push(next);
            used.sort_unstable();
        }
        used
    } else if matches!(node.kind, NodeKind::Gradient(_) | NodeKind::Chart(_)) {
        vec![]
    } else if let NodeKind::Code(code) = &node.kind {
        (0..code_inputs(code).len()).collect()
    } else if matches!(&node.kind, NodeKind::Effect(e) if e.has_matte_port())
        || (matches!(node.kind, NodeKind::Peg(_)) && has_chart)
    {
        vec![0, 1]
    } else {
        vec![0]
    }
}

/// A group's open ends, which its card shows as ports: inputs inside it
/// that are fed from outside or still empty, and nodes inside it whose
/// output goes outside or nowhere yet.
fn group_ports(
    graph: &symphony_core::graph::Graph,
    groups: &NodeGroups,
    group: GroupId,
    has_chart: bool,
) -> (Vec<Input>, Vec<NodeId>) {
    let inside = |id: NodeId| groups.contains(group, owner(graph, id));
    let mut leaving = BTreeSet::new();
    let mut feeding = BTreeSet::new();
    for link in graph.links() {
        let from = owner(graph, link.from);
        feeding.insert(from);
        if inside(from) && !inside(link.to) {
            leaving.insert(from);
        }
    }
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    for (id, node) in graph.nodes() {
        if graph.bone(id).is_some() || !inside(id) {
            continue;
        }
        for port in node_ports(graph, id, node, has_chart, false) {
            if !graph.input(id, port).is_some_and(inside) {
                inputs.push((id, port));
            }
        }
        if !matches!(node.kind, NodeKind::Display | NodeKind::Write)
            && (leaving.contains(&id) || !feeding.contains(&id))
        {
            outputs.push(id);
        }
    }
    (inputs, outputs)
}

/// Everything shown at `level`, in graph space (with room for the edge
/// stubs inside a group), to fit the view to.
fn level_bounds(s: &Session, level: Option<GroupId>) -> Option<Rect> {
    let defaults = default_positions(s);
    let graph = &s.doc.graph;
    let groups = &s.doc.node_groups;
    let mut bounds = Rect::NOTHING;
    for (id, _) in graph.nodes() {
        if graph.bone(id).is_none() && groups.place(id, level) == Place::Here {
            let p = node_position(s, id, &defaults);
            bounds = bounds.union(Rect::from_center_size(
                p.to_pos2(),
                Vec2::new(card_width(graph, id), H),
            ));
        }
    }
    for g in groups.children(level) {
        if let Some(group) = groups.get(g) {
            let p = Pos2::new(group.position[0], group.position[1]);
            bounds = bounds.union(Rect::from_center_size(p, Vec2::new(W, H)));
        }
    }
    let stubs = if level.is_some() { STUB_GAP + H } else { 0.0 };
    bounds
        .is_finite()
        .then(|| bounds.expand2(Vec2::new(0.0, stubs)))
}

/// Inside a group, how far above and below its nodes the stubs for nodes
/// outside sit.
const STUB_GAP: f32 = 64.0;

fn set_groups(s: &mut Session, name: &str, after: NodeGroups) {
    if s.doc.node_groups == after {
        return;
    }
    let before = Box::new(s.doc.node_groups.clone());
    s.history.apply(
        &mut s.doc,
        name,
        vec![Edit::SetNodeGroups {
            before,
            after: Box::new(after),
        }],
    );
}

/// Group the selected nodes and groups at the level being looked at
/// (Harmony's Group, Ctrl+G). A skeleton takes its bones along.
pub fn group_selection(s: &mut Session, state: &mut NodeViewState) {
    let level = state.group;
    let graph = &s.doc.graph;
    let groups = &s.doc.node_groups;
    let mut nodes: Vec<NodeId> = state
        .selection
        .iter()
        .copied()
        .filter(|&id| {
            graph.node(id).is_some()
                && graph.bone(id).is_none()
                && groups.place(id, level) == Place::Here
        })
        .collect();
    nodes.sort_unstable();
    nodes.dedup();
    let chosen: Vec<GroupId> = state
        .group_selection
        .iter()
        .copied()
        .filter(|&g| groups.get(g).is_some_and(|group| group.parent == level))
        .collect();
    if nodes.is_empty() && chosen.is_empty() {
        return;
    }
    let bones = graph
        .nodes()
        .map(|(id, _)| id)
        .filter(|&id| graph.bone(id).is_some() && nodes.contains(&graph.rig_root(id)));
    let members: Vec<NodeId> = nodes.iter().copied().chain(bones).collect();
    let defaults = default_positions(s);
    let points: Vec<Vec2> = nodes
        .iter()
        .map(|&id| node_position(s, id, &defaults))
        .chain(
            chosen
                .iter()
                .filter_map(|&g| groups.get(g))
                .map(|g| Vec2::new(g.position[0], g.position[1])),
        )
        .collect();
    let centre = points.iter().fold(Vec2::ZERO, |sum, p| sum + *p) / points.len() as f32;
    let mut after = groups.clone();
    let id = after.group(&members, &chosen, level, [centre.x, centre.y]);
    set_groups(s, "Group nodes", after);
    state.selection.clear();
    state.group_selection = BTreeSet::from([id]);
    s.selected_node = None;
}

/// Take the selected groups apart (or the one being looked at).
pub fn ungroup_selected(s: &mut Session, state: &mut NodeViewState) {
    let chosen: Vec<GroupId> = if state.group_selection.is_empty() {
        state.group.into_iter().collect()
    } else {
        state.group_selection.iter().copied().collect()
    };
    if chosen.is_empty() {
        return;
    }
    let mut after = s.doc.node_groups.clone();
    for &g in &chosen {
        if state.group == Some(g) {
            state.group = after.get(g).and_then(|group| group.parent);
        }
        after.ungroup(g);
    }
    set_groups(s, "Ungroup", after);
    state.group_selection.clear();
    state.fit_next = level_bounds(s, state.group);
}

/// Look inside `group` (Harmony's Enter Group).
pub fn enter_group(s: &Session, state: &mut NodeViewState, group: GroupId) {
    if s.doc.node_groups.get(group).is_none() {
        return;
    }
    state.group = Some(group);
    state.selection.clear();
    state.group_selection.clear();
    state.drag = None;
    state.fit_next = level_bounds(s, state.group);
}

/// Select these nodes in the Node view (screenshots).
pub fn select_nodes(state: &mut NodeViewState, ids: &[NodeId]) {
    state.selection = ids.iter().copied().collect();
    state.group_selection.clear();
}

pub fn enter_selected_group(s: &Session, state: &mut NodeViewState) {
    if let Some(&g) = state.group_selection.iter().next() {
        enter_group(s, state, g);
    }
}

/// Back out to the level around the group being looked at (Exit Group),
/// with that group's card selected.
pub fn exit_group(s: &Session, state: &mut NodeViewState) {
    let Some(g) = state.group else {
        return;
    };
    state.group = s.doc.node_groups.get(g).and_then(|group| group.parent);
    state.selection.clear();
    state.group_selection = BTreeSet::from([g]);
    state.drag = None;
    state.fit_next = level_bounds(s, state.group);
}

fn canvas(ui: &mut egui::Ui, s: &mut Session, state: &mut NodeViewState, add: Option<NodeKind>) {
    // Another scene (not the first frame, which has seen none yet).
    if !state.selection_scene.is_empty() && state.selection_scene != s.key {
        state.group = None;
        state.group_selection.clear();
        state.renaming = None;
    }
    if state
        .group
        .is_some_and(|g| s.doc.node_groups.get(g).is_none())
    {
        // Undone or taken apart while inside it.
        state.group = None;
    }
    {
        let groups = &s.doc.node_groups;
        state.group_selection.retain(|&g| {
            groups
                .get(g)
                .is_some_and(|group| group.parent == state.group)
        });
    }
    // A node picked elsewhere (the Timeline, Camera) inside a group opens
    // that group, so the selection is never hidden.
    if s.selected_node != state.followed {
        state.followed = s.selected_node;
        if let Some(id) = s.selected_node.filter(|&id| s.doc.graph.node(id).is_some()) {
            let id = owner(&s.doc.graph, id);
            if s.doc.node_groups.place(id, state.group) != Place::Here {
                state.group = s.doc.node_groups.group_of(id);
                state.group_selection.clear();
                state.fit_next = level_bounds(s, state.group);
            }
        }
    }
    let level = state.group;
    let groups = s.doc.node_groups.clone();
    let primary = selected_node(s);
    if state.selection_scene != s.key
        || s.selected_node
            .is_some_and(|id| !state.selection.contains(&id))
    {
        state.selection_scene.clone_from(&s.key);
        state.selection.clear();
        state.selection.extend(primary);
    }
    state.selection.retain(|&id| s.doc.graph.node(id).is_some());
    // Leave room for the navigation bar below.
    let room = ui.available_size() - Vec2::new(0.0, theme::TAB_ROW);
    let (resp, painter) = ui.allocate_painter(room, Sense::click_and_drag());
    let viewport = resp.rect;
    // Only frame a small, clipped graph on entry or explicit Reset.
    // A resize must never change the world point under the user's hand.
    if state.anchor_x.is_none() && state.fit_next.is_none() && state.zoom.is_none() {
        let origin = Vec2::new(viewport.width() / 2., 0.);
        state.fit_next = level_bounds(s, level).filter(|bounds| {
            let room = viewport.size() - Vec2::splat(36.);
            let readable = room.x >= bounds.width() * 0.65 && room.y >= bounds.height() * 0.65;
            readable
                && !Rect::from_min_size(Pos2::ZERO, viewport.size())
                    .shrink(8.)
                    .contains_rect(bounds.translate(origin))
        });
    }
    let anchor =
        viewport.left_top() + Vec2::X * *state.anchor_x.get_or_insert(viewport.width() / 2.0);
    let mut zoom = state.zoom.unwrap_or(1.0);
    if let Some(bounds) = state.fit_next.take() {
        let room = (viewport.size() - Vec2::splat(36.0)).max(Vec2::splat(1.0));
        zoom = (room.x / bounds.width())
            .min(room.y / bounds.height())
            .clamp(0.25, 1.0);
        state.zoom = Some(zoom);
        state.pan = viewport.center() - anchor - bounds.center().to_vec2() * zoom;
    }
    let keyboard_zoom = state.keyboard_zoom.take();
    if state.drag.is_none() {
        let pointer = resp.hover_pos();
        let scroll = pointer.map_or(0.0, |_| ui.input(|i| i.smooth_scroll_delta.y));
        let factor = keyboard_zoom.unwrap_or(1.0) * (scroll * 0.004).exp();
        let new_zoom = (zoom * factor).clamp(0.25, 2.5);
        if new_zoom != zoom {
            let point = pointer.unwrap_or(viewport.center());
            let local = (point - anchor - state.pan) / zoom;
            state.pan = point - anchor - local * new_zoom;
            state.zoom = Some(new_zoom);
            zoom = new_zoom;
            if scroll != 0.0 {
                ui.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
            }
        }
    }
    let origin = anchor + state.pan;
    if let Some(item) = resp.dnd_release_payload::<LibraryItem>() {
        if let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) {
            let at = (pointer - origin) / zoom;
            add_library_item(s, state, &item, Some([at.x, at.y]));
        }
    } else if resp.dnd_hover_payload::<LibraryItem>().is_some() {
        painter.rect_stroke(
            viewport.shrink(2.0),
            theme::RADIUS_CONTROL,
            Stroke::new(1.5, theme::ACCENT_SELECT),
            StrokeKind::Inside,
        );
    }
    let grid = GRID * zoom * if zoom < 0.5 { 2.0 } else { 1.0 };
    let grid_origin = viewport.min
        + Vec2::new(
            (origin.x - viewport.left()).rem_euclid(grid),
            state.pan.y.rem_euclid(grid),
        );
    let radius = f32::from(theme::BODY_RADIUS);
    painter.rect_filled(viewport, radius, theme::BG_INPUT);
    let inset = viewport.shrink(radius);
    let rounded_contains = |point: Pos2| {
        let closest = point.clamp(inset.min, inset.max);
        point.distance_sq(closest) < radius * radius
    };
    let mut y = grid_origin.y;
    while y < viewport.bottom() {
        let mut x = grid_origin.x;
        while x < viewport.right() {
            let dot = Pos2::new(x, y);
            if inset.is_positive() && rounded_contains(dot) {
                painter.circle_filled(dot, 0.65, theme::LINE_SUBTLE);
            }
            x += grid;
        }
        y += grid;
    }

    // Where every node sits: stored, or the default layout. Dragged nodes
    // follow the pointer; the others make room (they push apart so no two
    // cards overlap) and glide to where they're going.
    let defaults = default_positions(s);
    let mut placed: BTreeMap<NodeId, Vec2> = s
        .doc
        .graph
        .nodes()
        .filter(|(id, node)| {
            !matches!(node.kind, NodeKind::Bone(_)) && groups.place(*id, level) == Place::Here
        })
        .map(|(id, _)| (id, node_position(s, id, &defaults)))
        .collect();
    state.selection.retain(|id| placed.contains_key(id));
    let mut held = BTreeSet::new();
    if let Some(Drag::Node(moving, delta)) = state.drag {
        for (id, position) in placed.iter_mut() {
            if *id == moving || state.selection.contains(id) {
                *position += delta;
                held.insert(*id);
            }
        }
        relax(&mut placed, |id| card_width(&s.doc.graph, id), &held);
    }
    for (id, position) in placed.iter_mut() {
        let key = resp.id.with(("node-glide", *id));
        if held.contains(id) {
            // Carried by the pointer: its glide stays where it is, so on
            // release it doesn't swoop in from where the drag began.
            symphony_ui::motion::jump(ui.ctx(), key.with(0), position.x);
            symphony_ui::motion::jump(ui.ctx(), key.with(1), position.y);
        } else {
            *position = Vec2::new(
                symphony_ui::motion::value(
                    ui.ctx(),
                    key.with(0),
                    position.x,
                    symphony_ui::motion::Motion::Select,
                ),
                symphony_ui::motion::value(
                    ui.ctx(),
                    key.with(1),
                    position.y,
                    symphony_ui::motion::Motion::Select,
                ),
            );
        }
    }

    // Pegs show their Motion port only in scenes that have a chart, so
    // the usual graph looks as it always has.
    let has_chart = s
        .doc
        .graph
        .nodes()
        .any(|(_, n)| matches!(n.kind, NodeKind::Chart(_)));
    let mut cards = BTreeMap::new();
    let mut inputs = BTreeMap::<Input, Pos2>::new();
    let mut outputs = BTreeMap::new();
    for (id, node) in s.doc.graph.nodes() {
        let Some(&position) = placed.get(&id) else {
            continue;
        };
        let center = origin + position * zoom;
        let ports = node_ports(&s.doc.graph, id, node, has_chart, true);
        let width = card_width(&s.doc.graph, id) * zoom;
        let card = Rect::from_center_size(center, Vec2::new(width, H * zoom));
        cards.insert(id, (card, position));
        let count = ports.len() as f32;
        for (index, port) in ports.into_iter().enumerate() {
            let x = card.left() + width * ((index as f32 + 0.5) / count);
            inputs.insert((id, port), Pos2::new(x, card.top()));
        }
        if !matches!(node.kind, NodeKind::Display | NodeKind::Write) {
            outputs.insert(id, card.center_bottom());
        }
    }

    // Groups at this level are one card each; their ports are the real
    // nodes' ports inside, so cables to and from them are ordinary links.
    let mut group_cards: BTreeMap<GroupId, (Rect, Vec2)> = BTreeMap::new();
    for g in groups.children(level) {
        let Some(group) = groups.get(g) else {
            continue;
        };
        let mut position = Vec2::new(group.position[0], group.position[1]);
        if let Some(Drag::Group(moving, delta)) = state.drag {
            if moving == g || state.group_selection.contains(&g) {
                position += delta;
            }
        }
        let (ins, outs) = group_ports(&s.doc.graph, &groups, g, has_chart);
        let ports = ins.len().max(outs.len()) as f32;
        let width = W.max(ports * 16.0 + 16.0 + GROUP_ARROW) * zoom;
        let card = Rect::from_center_size(origin + position * zoom, Vec2::new(width, H * zoom));
        let span = card.width() - GROUP_ARROW * zoom;
        for (i, input) in ins.iter().enumerate() {
            let x = card.left() + span * ((i as f32 + 0.5) / ins.len() as f32);
            inputs.insert(*input, Pos2::new(x, card.top()));
        }
        for (i, id) in outs.iter().enumerate() {
            let x = card.left() + span * ((i as f32 + 0.5) / outs.len() as f32);
            outputs.insert(*id, Pos2::new(x, card.bottom()));
        }
        group_cards.insert(g, (card, position));
    }
    // Inside a group, nodes outside it that cables lead to or come from
    // show as stubs above and below. Their ports are the real ones too:
    // drag from a stub above to bring that node's output in, or onto a
    // stub below to send something out.
    let mut stubs: Vec<(Rect, String, Option<NodeId>)> = Vec::new();
    if level.is_some() {
        let graph = &s.doc.graph;
        let under = |id: NodeId| groups.place(owner(graph, id), level) != Place::Outside;
        let mut sources = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for link in graph.links() {
            let from = owner(graph, link.from);
            if graph.bone(link.to).is_some() {
                continue;
            }
            match (under(from), under(link.to)) {
                (false, true) => {
                    sources.insert(from);
                }
                (true, false) => {
                    targets.insert((link.to, link.port));
                }
                _ => {}
            }
        }
        let content = cards
            .values()
            .chain(group_cards.values())
            .fold(Rect::NOTHING, |b, (card, _)| b.union(*card));
        let content = if content.is_finite() {
            content
        } else {
            Rect::from_center_size(origin, Vec2::new(W, H) * zoom)
        };
        let size = Vec2::new(W * 0.85, H * 0.8) * zoom;
        let row = |count: usize, y: f32| {
            let step = size.x + 16.0 * zoom;
            let first = content.center().x - step * (count as f32 - 1.0) / 2.0;
            (0..count)
                .map(move |i| Rect::from_center_size(Pos2::new(first + step * i as f32, y), size))
        };
        let top = content.top() - STUB_GAP * zoom;
        for (rect, source) in row(sources.len(), top).zip(&sources) {
            outputs.insert(*source, rect.center_bottom());
            let name = graph.node(*source).map_or("", node_name);
            stubs.push((rect, format!("From {name}"), Some(*source)));
        }
        let bottom = content.bottom() + STUB_GAP * zoom;
        for (rect, target) in row(targets.len(), bottom).zip(&targets) {
            inputs.insert(*target, rect.center_top());
            let name = graph.node(target.0).map_or("", node_name);
            stubs.push((rect, format!("To {name}"), None));
        }
    }
    let group_at = |p: Pos2| {
        group_cards
            .iter()
            .rev()
            .find(|(_, (card, _))| card.contains(p))
            .map(|(&g, _)| g)
    };
    // The arrow at a group card's right end opens it, as in Harmony.
    let arrow_at = |p: Pos2| {
        group_cards
            .iter()
            .find(|(_, (card, _))| card.contains(p) && p.x >= card.right() - GROUP_ARROW * zoom)
            .map(|(&g, _)| g)
    };

    let alt = ui.input(|i| i.modifiers.alt);
    if let Some(Drag::Node(id, _)) = state.drag {
        if !alt && state.selection.len() <= 1 && ui.input(|i| i.modifiers.shift) {
            let connected = s
                .doc
                .graph
                .links()
                .iter()
                .filter_map(|link| {
                    let from = outputs.get(&link.from)?;
                    let to = inputs.get(&(link.to, link.port))?;
                    let y = to.y - from.y;
                    if !(0.0..=160.0).contains(&y) {
                        return None;
                    }
                    let dx = if link.from == id {
                        to.x - from.x
                    } else if link.to == id {
                        from.x - to.x
                    } else {
                        return None;
                    };
                    (dx.abs() <= 20.0).then_some(dx)
                })
                .min_by(|a, b| a.abs().total_cmp(&b.abs()));
            if let Some(dx) = connected {
                if let Some((card, position)) = cards.get_mut(&id) {
                    let offset = Vec2::X * dx;
                    *card = card.translate(offset);
                    *position += offset / zoom;
                    if let Some(out) = outputs.get_mut(&id) {
                        *out += offset;
                    }
                    for ((node, _), input) in &mut inputs {
                        if *node == id {
                            *input += offset;
                        }
                    }
                }
            }
        }
    }

    if let Some(kind) = add {
        let mut center = viewport.center() + Vec2::new(W * 0.65 * zoom, 0.0);
        while cards.values().any(|(card, _)| {
            card.expand(12.0)
                .intersects(Rect::from_center_size(center, Vec2::new(W, H) * zoom))
        }) {
            center.y += (H + 20.0) * zoom;
        }
        let position = (center - origin) / zoom;
        add_node(s, kind, [position.x, position.y]);
        ui.ctx().request_repaint();
    }

    // Generous targets: ports are small, hands aren't.
    let hit_radius = 16.0 * zoom.clamp(0.6, 1.0);
    let input_at = |p: Pos2| {
        inputs
            .iter()
            .filter_map(|(&key, &at)| {
                let distance = at.distance(p);
                (distance <= hit_radius).then_some((key, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(key, _)| key)
    };
    // Every input, by node, in port order (for picking a free one).
    let cards_inputs: Vec<Input> = inputs.keys().copied().collect();
    let output_at = |p: Pos2| {
        outputs
            .iter()
            .find(|(_, at)| at.distance(p) <= hit_radius)
            .map(|(&key, _)| key)
    };
    let node_at = |p| {
        cards
            .iter()
            .rev()
            .find(|(_, (card, _))| card.contains(p))
            .map(|(&id, _)| id)
    };
    // Where a cable from `source` dropped at `p` connects: the port under
    // it, else the nearest fitting input of the node under it (empty ports
    // first), else the nearest fitting input within reach.
    let drop_target = |graph: &symphony_core::graph::Graph,
                       source: NodeId,
                       old_input: Option<Input>,
                       p: Pos2|
     -> Option<Input> {
        let node = node_at(p);
        let fits = |input: &Input| {
            input.0 != source
                && graph.can_connect_to(source, input.0, input.1)
                && (Some(*input) != old_input
                    || node == Some(input.0)
                    || inputs
                        .get(input)
                        .is_some_and(|at| at.distance(p) <= hit_radius))
        };
        if let Some(input) = input_at(p).filter(fits) {
            return Some(input);
        }
        let near = |only: Option<NodeId>, reach: f32| {
            inputs
                .iter()
                .filter(|(input, _)| fits(input) && only.is_none_or(|n| input.0 == n))
                .map(|(&input, &at)| {
                    let taken = graph.input(input.0, input.1).is_some();
                    (input, at.distance(p) + if taken { 1000.0 } else { 0.0 })
                })
                .filter(|(_, d)| *d <= reach)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(input, _)| input)
        };
        match node {
            Some(node) if node != source => near(Some(node), f32::INFINITY),
            Some(_) => None,
            None => near(None, 40.0 * zoom.clamp(0.6, 1.0)),
        }
    };
    state
        .routes
        .update(s.doc.graph.links().iter().filter_map(|link| {
            let key = (link.to, link.port);
            let from = if s.doc.graph.bone(link.from).is_some() {
                s.doc.graph.rig_root(link.from)
            } else {
                link.from
            };
            Some((key, *outputs.get(&from)?, *inputs.get(&key)?))
        }));
    let wire_at = |routes: &crossings::Routes, graph: &symphony_core::graph::Graph, point: Pos2| {
        if let Some(input) = input_at(point) {
            return graph.input(input.0, input.1).map(|from| Link {
                from,
                to: input.0,
                port: input.1,
            });
        }
        if node_at(point).is_some()
            || group_at(point).is_some()
            || output_at(point)
                .and_then(|id| outputs.get(&id))
                .is_some_and(|p| p.distance(point) <= hit_radius * 0.5)
        {
            return None;
        }
        graph
            .links()
            .iter()
            .filter_map(|&link| {
                let from = *outputs.get(&link.from)?;
                let to = *inputs.get(&(link.to, link.port))?;
                let distance =
                    near_cable(point, from, to, routes.path((link.to, link.port), from, to));
                (distance <= 8.0).then_some((distance, link))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, link)| link)
    };
    let space = ui.input(|i| i.key_down(egui::Key::Space));
    let middle = resp.drag_started_by(egui::PointerButton::Middle);
    if space && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if middle || resp.drag_started_by(egui::PointerButton::Primary) {
        if let Some(point) = ui.input(|i| i.pointer.press_origin()) {
            state.drag = if space || middle {
                Some(Drag::Pan)
            } else if let Some(link) = wire_at(&state.routes, &s.doc.graph, point)
                .filter(|link| outputs.contains_key(&link.from))
            {
                Some(Drag::Cable {
                    source: link.from,
                    old_input: Some((link.to, link.port)),
                })
            } else if let Some(source) = output_at(point) {
                Some(Drag::Cable {
                    source,
                    old_input: None,
                })
            } else if let Some(node) = node_at(point) {
                let extend = state.selection.contains(&node);
                select_in_graph(s, state, node, extend);
                Some(Drag::Node(node, Vec2::ZERO))
            } else if let Some(g) = group_at(point) {
                if !state.group_selection.contains(&g) {
                    state.selection.clear();
                    state.group_selection = BTreeSet::from([g]);
                }
                Some(Drag::Group(g, Vec2::ZERO))
            } else if cards.values().chain(group_cards.values()).all(|(card, _)| {
                !card
                    .expand(MARQUEE_CLEARANCE * zoom.clamp(0.6, 1.0))
                    .contains(point)
            }) {
                Some(Drag::Marquee {
                    start: point,
                    extend: ui.input(|i| i.modifiers.shift),
                })
            } else {
                None
            };
        }
    }
    if resp.dragged() {
        match state.drag.as_mut() {
            Some(Drag::Pan) => {
                state.pan += resp.drag_delta();
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            Some(Drag::Node(_, delta)) | Some(Drag::Group(_, delta)) => {
                *delta += resp.drag_delta() / zoom
            }
            _ => {}
        }
        ui.ctx().request_repaint();
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.drag = None;
    }
    // Delete or Backspace over the Node view deletes the selected nodes.
    let delete_key = resp.hovered()
        && state.drag.is_none()
        && !ui.ctx().egui_wants_keyboard_input()
        && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace));
    if delete_key {
        let chosen: Vec<NodeId> = state
            .selection
            .iter()
            .copied()
            .chain(s.selected_node.filter(|id| cards.contains_key(id)))
            .collect();
        if delete_nodes(s, &chosen) > 0 {
            state.selection.clear();
        }
    }
    let mut auto_wire = match state.drag {
        Some(Drag::Node(id, delta))
            if alt && state.selection.len() <= 1 && delta.length_sq() > 0.0 =>
        {
            cards.get(&id).and_then(|(card, _)| {
                nearby_wiring(&state.routes, &s.doc.graph, id, *card, &inputs, &outputs)
            })
        }
        _ => None,
    };
    let detach = match state.drag {
        Some(Drag::Node(id, delta))
            if alt
                && state.selection.len() <= 1
                && auto_wire.is_none()
                && delta.length() * zoom >= 48.0
                && s.doc
                    .graph
                    .links()
                    .iter()
                    .any(|link| link.from == id || link.to == id) =>
        {
            Some(id)
        }
        _ => None,
    };
    let now = ui.input(|i| i.time);
    let animated = symphony_ui::motion::enabled(ui.ctx());
    let marquee = |start| {
        resp.interact_pointer_pos()
            .map(|end| Rect::from_two_pos(start, end))
    };
    if let Some(Drag::Marquee { start, .. }) = state.drag {
        if let Some(rect) = marquee(start) {
            painter.rect(
                rect,
                2.0,
                theme::ACCENT_SELECT.gamma_multiply(0.16),
                Stroke::new(1.0, theme::ACCENT_SELECT),
                StrokeKind::Inside,
            );
        }
    }
    if resp.drag_stopped() {
        match state.drag.take() {
            Some(Drag::Marquee { start, extend }) => {
                if let Some(rect) = marquee(start) {
                    let hits = cards
                        .iter()
                        .filter(|(_, (card, _))| rect.intersects(*card))
                        .map(|(&id, _)| id);
                    if !extend {
                        state.selection.clear();
                        state.group_selection.clear();
                    }
                    state.selection.extend(hits);
                    state.group_selection.extend(
                        group_cards
                            .iter()
                            .filter(|(_, (card, _))| rect.intersects(*card))
                            .map(|(&g, _)| g),
                    );
                    if !s
                        .selected_node
                        .is_some_and(|id| state.selection.contains(&id))
                    {
                        if let Some(&id) = state.selection.iter().next() {
                            s.select_graph_node(id, true);
                        } else {
                            s.selected_node = None;
                        }
                    }
                }
            }
            Some(Drag::Node(id, delta)) if delta.length_sq() > 0.0 => {
                if cards.contains_key(&id) {
                    // Keep every selected node's relative position during a group move.
                    let mut edits: Vec<_> = cards
                        .iter()
                        .filter(|(moving, _)| **moving == id || state.selection.contains(moving))
                        .map(|(&id, (_, position))| Edit::MoveNode {
                            id,
                            before: s.doc.node_positions.get(&id).copied(),
                            after: [position.x, position.y],
                        })
                        .collect();
                    // Neighbours it pushed aside move in the same step.
                    let overrides: BTreeMap<NodeId, Vec2> = cards
                        .iter()
                        .filter(|(moving, _)| **moving == id || state.selection.contains(moving))
                        .map(|(&id, (_, position))| (id, *position))
                        .collect();
                    let fixed: BTreeSet<NodeId> = overrides.keys().copied().collect();
                    edits.extend(make_room(s, &fixed, &overrides));
                    let action = if let Some(wiring) = auto_wire.take() {
                        edits.push(wiring.edit(s));
                        "Move and connect node"
                    } else if detach == Some(id) {
                        // Pulled out of its chain: the chain closes up
                        // behind it.
                        let before = s.doc.graph.links().to_vec();
                        let after = detached_links(&s.doc.graph, id);
                        edits.push(Edit::RewireNodes {
                            before,
                            after,
                            was_custom: s.doc.custom_wiring,
                        });
                        "Move and disconnect node"
                    } else {
                        "Move node"
                    };
                    s.history.apply(&mut s.doc, action, edits);
                }
            }
            Some(Drag::Group(id, delta)) if delta.length_sq() > 0.0 => {
                let mut after = groups.clone();
                for (g, (_, position)) in &group_cards {
                    if *g == id || state.group_selection.contains(g) {
                        if let Some(group) = after.groups.get_mut(g) {
                            group.position = [position.x, position.y];
                        }
                    }
                }
                set_groups(s, "Move group", after);
            }
            Some(Drag::Cable { source, old_input }) => {
                let release = resp
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos()));
                let target = release
                    .filter(|p| viewport.contains(*p))
                    .and_then(|p| drop_target(&s.doc.graph, source, old_input, p));
                if old_input.is_none() && target.is_none() {
                    let end = release.or_else(|| state.drag_cable.map(|cable| cable.end));
                    if animated {
                        if let (Some(&from), Some(end)) = (outputs.get(&source), end) {
                            state.link_anims.push(LinkAnim::retract(
                                None,
                                source,
                                (from, end),
                                state.drag_cable.take(),
                                now,
                            ));
                        }
                    }
                } else if let Some(point) = release {
                    state.released = Some((point, now));
                    state.released_cable = state.drag_cable.take();
                    // A cable lifted off an input and let go close to where
                    // it was (a slip, or grabbing the port while aiming for
                    // the node) snaps back instead of disconnecting.
                    let slipped = old_input
                        .and_then(|input| inputs.get(&input))
                        .is_some_and(|&at| at.distance(point) <= hit_radius);
                    if let Some(input) = target.filter(|&i| old_input != Some(i)) {
                        connect_smart(s, source, input, old_input, &cards_inputs);
                    } else if !slipped && node_at(point).is_none() && output_at(point).is_none() {
                        // Pulled clearly away into empty space: disconnect.
                        if let Some(input) = old_input {
                            edit_link(s, None, input, None);
                        }
                    } else if let Some(input) = old_input {
                        // Kept: the cable springs back onto its port.
                        let link = Link {
                            from: source,
                            to: input.0,
                            port: input.1,
                        };
                        state.link_anims.retain(|a| a.link != Some(link));
                        state.link_anims.push(LinkAnim {
                            link: Some(link),
                            start: now,
                            motion: CableMotion::Move { from_end: point },
                            curve: state.released_cable.take().unwrap_or_else(|| {
                                Cable::new(outputs.get(&source).copied().unwrap_or(point), point)
                            }),
                        });
                    }
                }
            }
            _ => {}
        }
        ui.ctx().request_repaint();
    }
    let cut = if alt && state.drag.is_none() {
        resp.interact_pointer_pos()
            .or_else(|| resp.hover_pos())
            .and_then(|point| wire_at(&state.routes, &s.doc.graph, point))
    } else {
        None
    };
    if !space && (resp.clicked() || resp.double_clicked()) {
        if let Some(link) = cut.filter(|_| resp.clicked()) {
            edit_link(s, None, (link.to, link.port), None);
        } else if let Some(g) = resp
            .interact_pointer_pos()
            .filter(|_| resp.clicked())
            .and_then(arrow_at)
        {
            enter_group(s, state, g);
        } else if let Some(g) = resp
            .interact_pointer_pos()
            .filter(|&p| node_at(p).is_none())
            .and_then(group_at)
        {
            if resp.double_clicked() {
                enter_group(s, state, g);
            } else if ui.input(|i| i.modifiers.shift) {
                if !state.group_selection.remove(&g) {
                    state.group_selection.insert(g);
                }
            } else {
                state.selection.clear();
                state.group_selection = BTreeSet::from([g]);
            }
        } else if let Some(id) = resp.interact_pointer_pos().and_then(node_at) {
            let extend = ui.input(|i| i.modifiers.shift);
            if !extend {
                state.group_selection.clear();
            }
            select_in_graph(s, state, id, extend);
            ui.ctx().request_repaint();
            if resp.double_clicked() {
                // A Skeleton opens in its setup view; other nodes show
                // their properties.
                if matches!(
                    s.doc.graph.node(id).map(|n| &n.kind),
                    Some(NodeKind::Skeleton(_))
                ) {
                    state.setup.open = Some(id);
                } else {
                    open_properties(s, state, id);
                }
            }
        }
    }

    let dt = state.cable_time.map_or(0.0, |last| (now - last) as f32);
    state.cable_time = Some(now);
    let graph = &s.doc.graph;
    let mut ends: Vec<(Link, Pos2, Pos2)> = Vec::new();
    for &actual in graph.links() {
        let mut link = actual;
        if graph.bone(link.from).is_some() {
            link.from = graph.rig_root(link.from);
        }
        if let (Some(&from), Some(&to)) =
            (outputs.get(&link.from), inputs.get(&(link.to, link.port)))
        {
            ends.push((link, from, to));
        }
    }
    // Where a cable was just let go, and its rope (a fraction of a second).
    let recent = state.released.is_some_and(|(_, at)| now - at < 0.25);
    let released = state.released.filter(|_| recent).map(|(p, _)| p);
    if !recent {
        state.released_cable = None;
    }
    if state.drawn_scene != s.key {
        // A different scene: nothing to animate from.
        state.drawn_scene = s.key.clone();
        state.link_anims.clear();
    } else if animated
        && state
            .drawn_links
            .iter()
            .map(|(link, ..)| link)
            .ne(ends.iter().map(|(link, ..)| link))
    {
        let appeared: Vec<(Link, Pos2, Pos2)> = ends
            .iter()
            .copied()
            .filter(|(l, ..)| !state.drawn_links.iter().any(|(d, ..)| d == l))
            .collect();
        let mut gone: Vec<(Link, Pos2, Pos2)> = state
            .drawn_links
            .iter()
            .copied()
            .filter(|(l, ..)| !ends.iter().any(|(e, ..)| e == l))
            .collect();
        for (link, from, _) in appeared {
            // The same output lost a link this frame: it moved (or swapped).
            let (motion, start_end) = match gone.iter().position(|(g, ..)| g.from == link.from) {
                Some(i) => {
                    let old_end = gone.remove(i).2;
                    let start = released.unwrap_or(old_end);
                    (CableMotion::Move { from_end: start }, Some(start))
                }
                None => (CableMotion::Connect { from_end: released }, released),
            };
            let curve = state
                .released_cable
                .take()
                .unwrap_or_else(|| Cable::new(from, start_end.unwrap_or(from)));
            state.link_anims.retain(|a| a.link != Some(link));
            state.link_anims.push(LinkAnim {
                link: Some(link),
                start: now,
                motion,
                curve,
            });
        }
        for (link, from, to) in gone {
            state.link_anims.retain(|a| a.link != Some(link));
            state.link_anims.push(LinkAnim::retract(
                Some(link),
                link.from,
                (from, released.unwrap_or(to)),
                state.released_cable.take(),
                now,
            ));
        }
    }
    if !animated {
        state.link_anims.clear();
        state.drag_cable = None;
        state.released_cable = None;
    }
    state.drawn_links = ends;
    state
        .link_anims
        .retain(|a| now - a.start < a.motion.seconds());
    if !state.link_anims.is_empty() {
        ui.ctx().request_repaint();
    }
    let link_selected =
        |link: Link| state.selection.contains(&link.from) || state.selection.contains(&link.to);
    let selected_outputs: BTreeSet<_> = s
        .doc
        .graph
        .links()
        .iter()
        .filter(|link| link_selected(**link))
        .map(|link| link.from)
        .collect();
    let cable_style = |link: Link, removing: bool| {
        let colour = peg_colour(&s.doc.graph, link.from).unwrap_or(theme::LINE_CONTROL);
        if removing {
            Stroke::new(ACTIVE_CABLE_WIDTH, theme::STATE_DANGER)
        } else if link_selected(link) {
            Stroke::new(
                ACTIVE_CABLE_WIDTH,
                colour.lerp_to_gamma(theme::ACCENT_SELECT, 0.7),
            )
        } else {
            Stroke::new(CABLE_WIDTH, colour)
        }
    };
    // Step and draw every moving cable.
    let mut moving: Vec<Link> = Vec::new();
    for a in &state.link_anims {
        let progress = ((now - a.start) / a.motion.seconds()).clamp(0.0, 1.0) as f32;
        match a.motion {
            CableMotion::Retract { source, from } => {
                let ink = peg_colour(&s.doc.graph, source).unwrap_or(theme::LINE_CONTROL);
                let from = outputs.get(&source).copied().unwrap_or(from);
                a.curve.retract(from, progress).paint_moving(
                    &painter,
                    Stroke::new(CABLE_WIDTH, ink.gamma_multiply(1.0 - 0.5 * progress)),
                    progress,
                    -8.,
                );
            }
            CableMotion::Connect { .. } | CableMotion::Move { .. } => {
                let Some(link) = a.link else { continue };
                let (Some(&from), Some(&to)) =
                    (outputs.get(&link.from), inputs.get(&(link.to, link.port)))
                else {
                    continue;
                };
                moving.push(link);
                let start = match a.motion {
                    CableMotion::Move { from_end } => Some(from_end),
                    CableMotion::Connect { from_end } => from_end,
                    CableMotion::Retract { .. } => None,
                };
                // Seat the tip first, then let the slack settle behind it.
                let travel = if start.is_some_and(|p| p.distance(to) < 8.) {
                    0.
                } else {
                    0.48
                };
                let remaining = if travel == 0. {
                    0.
                } else {
                    (1. - progress / travel).max(0.).powi(3)
                };
                let phase = ((progress - travel) / (1. - travel)).clamp(0., 1.);
                let settle = (progress / 0.86).min(1.);
                let routed = settle * settle * (3. - 2. * settle);
                let cable = if let Some(start) = start {
                    Cable::new(from, to.lerp(start, remaining))
                        .shape_for_ports(routed)
                        .with_offset(a.curve.offset() * (1. - progress).powi(3))
                } else {
                    Cable::new(from, to)
                        .shape_for_ports(1.0)
                        .prefix(1.0 - remaining)
                };
                let span = to - from;
                let side = Vec2::new(-span.y, span.x).normalized();
                let momentum = a.curve.offset().dot(side);
                let kick = if momentum.abs() > 2. {
                    momentum.signum() * (7. + momentum.abs() * 0.3).min(13.)
                } else if span.x < 0. {
                    -9.
                } else {
                    9.
                };
                let style = cable_style(link, false);
                cable.paint_moving(&painter, style, phase, kick);
                // One soft contact accent in the cable's own colour.
                let contact = (phase * 1.8).min(1.);
                if contact > 0. && contact < 1. {
                    let strength = (1. - contact).powi(2) * (contact * 7.).min(1.);
                    painter.circle_filled(
                        to,
                        (6. + 6. * contact) * zoom.min(1.2),
                        style.color.gamma_multiply(0.34 * strength),
                    );
                }
            }
        }
    }
    let mut glass_ink = BTreeMap::new();
    for &(link, from, to) in &state.drawn_links {
        if auto_wire.and_then(AutoWire::replaced) == Some(link) || moving.contains(&link) {
            continue;
        }
        let input = (link.to, link.port);
        if matches!(state.drag, Some(Drag::Cable { old_input: Some(old), .. }) if old == input) {
            continue;
        }
        let removing =
            cut == Some(link) || detach.is_some_and(|id| link.from == id || link.to == id);
        let style = cable_style(link, removing);
        glass_ink.insert(input, style.color);
        state.routes.paint_shadow(&painter, input);
        let border = Stroke::new(style.width + 4., theme::BG_BASE);
        if let Some(path) = state.routes.path(input, from, to) {
            if state.routes.outlined.contains(&input) {
                painter.add(egui::Shape::line(path.to_vec(), border));
            }
            painter.add(egui::Shape::line(path.to_vec(), style));
        } else {
            if state.routes.outlined.contains(&input) {
                curve(&painter, from, to, border);
            }
            curve(&painter, from, to, style);
        }
    }
    if let Some(Drag::Cable { source, old_input }) = state.drag {
        if let (Some(&from), Some(pointer)) =
            (outputs.get(&source), ui.input(|i| i.pointer.latest_pos()))
        {
            // The cable jumps to the input it would connect to.
            let to = drop_target(&s.doc.graph, source, old_input, pointer)
                .and_then(|input| inputs.get(&input).copied())
                .unwrap_or(pointer);
            let ink = peg_colour(&s.doc.graph, source).unwrap_or(theme::ACCENT_SELECT);
            if animated {
                let previous = state.drag_cable.unwrap_or_else(|| {
                    let picked = match state.drag {
                        Some(Drag::Cable {
                            old_input: Some(input),
                            ..
                        }) => inputs.get(&input).copied(),
                        _ => None,
                    };
                    Cable::new(from, picked.unwrap_or(from))
                });
                let cable = previous.follow(from, to, dt);
                state.drag_cable = Some(cable);
                cable.paint(&painter, Stroke::new(ACTIVE_CABLE_WIDTH, ink));
                if cable.offset().length_sq() > 0.01 {
                    ui.ctx().request_repaint();
                }
            } else {
                curve(&painter, from, to, Stroke::new(ACTIVE_CABLE_WIDTH, ink));
            }
        }
    } else {
        state.drag_cable = None;
    }
    // While pulling a node out, show the chain closing up behind it.
    if let Some(id) = detach {
        let before = s.doc.graph.links();
        for link in detached_links(&s.doc.graph, id) {
            if before.contains(&link) {
                continue;
            }
            if let (Some(&from), Some(&to)) =
                (outputs.get(&link.from), inputs.get(&(link.to, link.port)))
            {
                curve(&painter, from, to, Stroke::new(2.0, theme::ACCENT_SELECT));
            }
        }
    }
    if let Some(wiring) = auto_wire {
        for link in wiring.links().into_iter().flatten() {
            if let (Some(&from), Some(&to)) =
                (outputs.get(&link.from), inputs.get(&(link.to, link.port)))
            {
                curve(&painter, from, to, Stroke::new(2.0, theme::ACCENT_SELECT));
            }
        }
    }
    // Selected nodes draw last, so their lift and shadow sit above the rest.
    let mut order: Vec<(&NodeId, &(Rect, _))> = cards.iter().collect();
    order.sort_by_key(|(id, _)| state.selection.contains(id));
    for (id, (card, _)) in order {
        let Some(node) = s.doc.graph.node(*id) else {
            continue;
        };
        let selected = state.selection.contains(id);
        // Selecting eases the card up a little, with a shadow under it and
        // a thicker rim (Motion presence, so it eases out again too).
        let lift = symphony_ui::motion::presence(ui.ctx(), resp.id.with(("lift", *id)), selected);
        let card = &Rect::from_center_size(card.center(), card.size() * (1.0 + 0.12 * lift));
        // Rounded, and the same shape at any zoom: corners scale with the card.
        let radius = NODE_RADIUS * zoom;
        let peg = peg_colour(&s.doc.graph, *id);
        let matte = s.doc.graph.is_drawing_matte(*id);
        let title = if matte {
            format!("{} · Matte", node_name(node))
        } else {
            node_name(node).to_owned()
        };
        // Selection keeps the node's own colour; the rim just thickens.
        let edge = peg.unwrap_or(theme::LINE_STRONG);
        let face = peg.map_or(theme::BG_RAISED, |colour| {
            theme::BG_RAISED.lerp_to_gamma(colour, 0.12)
        });
        // Unselected nodes sit a little darker, so the selected one stands
        // out; a disabled node is grey with no border.
        let face = if !node.enabled {
            theme::BG_INPUT
        } else {
            face.lerp_to_gamma(theme::BG_BASE, 0.35 * (1.0 - lift))
        };
        let edge = if node.enabled {
            edge
        } else {
            egui::Color32::TRANSPARENT
        };
        if lift > 0.0 {
            let shadow = egui::epaint::Shadow {
                offset: [0, (6.0 * zoom * lift) as i8],
                blur: (16.0 * zoom * lift).min(255.0) as u8,
                spread: 0,
                color: egui::Color32::from_black_alpha((110.0 * lift) as u8),
            };
            painter.add(shadow.as_shape(*card, radius));
        }
        painter.rect(
            *card,
            radius,
            face.gamma_multiply(0.94),
            Stroke::new(1.0 + 2.0 * lift, edge),
            StrokeKind::Inside,
        );
        state.routes.frost(&painter, *card, &glass_ink);
        let mut font = theme::body();
        font.size *= zoom;
        widgets::fitted_text(
            ui,
            &painter,
            card.center(),
            Align2::CENTER_CENTER,
            &title,
            font,
            if node.enabled {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_DISABLED
            },
            card.width() - 16.0 * zoom,
        );
    }

    // Group cards: a card with a second rim (it holds more inside) and the
    // arrow that opens it at its right end.
    for (g, (card, _)) in &group_cards {
        let Some(group) = groups.get(*g) else {
            continue;
        };
        let selected = state.group_selection.contains(g);
        let lift =
            symphony_ui::motion::presence(ui.ctx(), resp.id.with(("group-lift", *g)), selected);
        let card = Rect::from_center_size(card.center(), card.size() * (1.0 + 0.12 * lift));
        let radius = NODE_RADIUS * zoom;
        if lift > 0.0 {
            let shadow = egui::epaint::Shadow {
                offset: [0, (6.0 * zoom * lift) as i8],
                blur: (16.0 * zoom * lift).min(255.0) as u8,
                spread: 0,
                color: egui::Color32::from_black_alpha((110.0 * lift) as u8),
            };
            painter.add(shadow.as_shape(card, radius));
        }
        let face = theme::BG_RAISED.lerp_to_gamma(theme::BG_BASE, 0.35 * (1.0 - lift));
        painter.rect(
            card,
            radius,
            face.gamma_multiply(0.94),
            Stroke::new(1.0 + 2.0 * lift, theme::LINE_STRONG),
            StrokeKind::Inside,
        );
        state.routes.frost(&painter, card, &glass_ink);
        let inset = 3.0 * zoom;
        painter.rect_stroke(
            card.shrink(inset),
            // Concentric, as theme::inside, at this zoom.
            (radius - inset).max(0.0),
            Stroke::new(1.0, theme::LINE_SUBTLE),
            StrokeKind::Inside,
        );
        let arrow = Rect::from_min_max(
            Pos2::new(card.right() - GROUP_ARROW * zoom, card.top()),
            card.right_bottom(),
        );
        let over_arrow =
            resp.hover_pos().is_some_and(|p| arrow.contains(p)) && state.drag.is_none();
        painter.text(
            arrow.center(),
            Align2::CENTER_CENTER,
            "›",
            egui::FontId::proportional(18.0 * zoom),
            if over_arrow {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            },
        );
        if over_arrow {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let mut font = theme::body();
        font.size *= zoom;
        widgets::fitted_text(
            ui,
            &painter,
            Pos2::new(card.center().x - GROUP_ARROW * zoom / 2.0, card.center().y),
            Align2::CENTER_CENTER,
            &group.name,
            font,
            theme::TEXT_PRIMARY,
            card.width() - (16.0 + GROUP_ARROW) * zoom,
        );
    }
    for (rect, label, _) in &stubs {
        painter.rect(
            *rect,
            NODE_RADIUS * zoom,
            theme::BG_INPUT,
            Stroke::new(1.0, theme::LINE_SUBTLE),
            StrokeKind::Inside,
        );
        let mut font = theme::dense();
        font.size *= zoom;
        widgets::fitted_text(
            ui,
            &painter,
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            theme::TEXT_SECONDARY,
            rect.width() - 12.0 * zoom,
        );
    }

    let menu_group_id = resp.id.with("menu-group");
    if resp.secondary_clicked() {
        let target = resp
            .interact_pointer_pos()
            .filter(|&p| node_at(p).is_none())
            .and_then(group_at);
        ui.data_mut(|data| data.insert_temp(menu_group_id, target));
        if let Some(g) = target {
            if !state.group_selection.contains(&g) {
                state.selection.clear();
                state.group_selection = BTreeSet::from([g]);
            }
        }
    }
    let menu_group = ui
        .data(|data| data.get_temp::<Option<GroupId>>(menu_group_id))
        .flatten()
        .filter(|&g| groups.get(g).is_some());
    let mut group_action: Option<(&'static str, GroupId)> = None;
    let mut make_group = false;
    let mut open_as_code: Option<(NodeId, &'static str)> = None;

    let hover = resp.hover_pos();
    let menu_id = resp.id.with("menu-target");
    if resp.secondary_clicked() {
        let targets = resp
            .interact_pointer_pos()
            .map(|point| {
                (
                    wire_at(&state.routes, &s.doc.graph, point)
                        .map(|link| (link.to, link.port))
                        .or_else(|| input_at(point)),
                    node_at(point),
                )
            })
            .unwrap_or_default();
        ui.data_mut(|data| data.insert_temp(menu_id, targets));
    }
    let mut disconnect = None;
    let mut convert = None;
    let mut smart_joint = None;
    let mut delete: Option<Vec<NodeId>> = None;
    let mut unlink = None;
    let mut open_setup = None;
    let mut bake = None;
    if let Some((input, node)) =
        ui.data(|data| data.get_temp::<(Option<Input>, Option<NodeId>)>(menu_id))
    {
        let input = input.filter(|&(node, port)| s.doc.graph.input(node, port).is_some());
        let drawing = node.filter(|&id| {
            s.doc
                .graph
                .node(id)
                .is_some_and(|node| matches!(node.kind, NodeKind::Drawing { .. }))
        });
        let joint = node
            .or(input.map(|(id, _)| id))
            .and_then(|id| smart_joint_label(s, id).map(|label| (id, label)));
        let node = node.filter(|&id| s.doc.graph.node(id).is_some());
        if input.is_some() || node.is_some() || joint.is_some() || menu_group.is_some() {
            resp.context_menu(|ui| {
                if let Some(g) = menu_group.filter(|_| node.is_none()) {
                    if ui.button("Enter group").clicked() {
                        group_action = Some(("enter", g));
                        ui.close();
                    }
                    if ui.button("Rename group").clicked() {
                        group_action = Some(("rename", g));
                        ui.close();
                    }
                    if ui.button("Group").clicked() {
                        make_group = true;
                        ui.close();
                    }
                    if ui.button("Ungroup").clicked() {
                        group_action = Some(("ungroup", g));
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button("Save as extra…")
                        .on_hover_text(
                            "Save this group to share on GitHub (Preferences → Extra tools)",
                        )
                        .clicked()
                    {
                        group_action = Some(("share", g));
                        ui.close();
                    }
                    return;
                }
                if let Some(input) = input {
                    if ui.button("Disconnect input").clicked() {
                        disconnect = Some(input);
                        ui.close();
                    }
                }
                if let Some((id, label)) = joint {
                    if ui.button(label).clicked() {
                        smart_joint = Some(id);
                        ui.close();
                    }
                }
                if let Some(id) = drawing {
                    if let Some(label) = drawing_conversion_label(s, id) {
                        if ui.button(label).clicked() {
                            convert = Some(id);
                            ui.close();
                        }
                    }
                }
                if let Some(id) = node.filter(|&id| {
                    matches!(
                        s.doc.graph.node(id).map(|n| &n.kind),
                        Some(NodeKind::Skeleton(_))
                    )
                }) {
                    if ui.button("Open skeleton setup").clicked() {
                        open_setup = Some(id);
                        ui.close();
                    }
                }
                if let Some(id) = node.filter(|&id| {
                    matches!(
                        s.doc.graph.node(id).map(|n| &n.kind),
                        Some(NodeKind::Peg(p) | NodeKind::Skeleton(p)) if p.moves_by_itself()
                    )
                }) {
                    if ui
                        .button("Bake motions to keys")
                        .on_hover_text("Plain keys on every frame, moving just as it does now")
                        .clicked()
                    {
                        bake = Some(id);
                        ui.close();
                    }
                }
                if let Some(id) = node {
                    let linked = s
                        .doc
                        .graph
                        .links()
                        .iter()
                        .any(|l| l.from == id || l.to == id);
                    if ui
                        .add_enabled(linked, egui::Button::new("Disconnect all"))
                        .clicked()
                    {
                        unlink = Some(id);
                        ui.close();
                    }
                    let code = s
                        .doc
                        .graph
                        .node(id)
                        .and_then(|n| code_equivalent(&n.kind));
                    if let Some(source) = code {
                        if ui
                            .button("Open as code")
                            .on_hover_text("Turn this node into a code node doing the same, to read and change")
                            .clicked()
                        {
                            open_as_code = Some((id, source));
                            ui.close();
                        }
                    }
                    if ui.button("Group").clicked() {
                        if !state.selection.contains(&id) {
                            state.selection.clear();
                            state.group_selection.clear();
                            state.selection.insert(id);
                        }
                        make_group = true;
                        ui.close();
                    }
                    ui.separator();
                    // The whole selection when the node is part of it.
                    let group: Vec<NodeId> = if state.selection.contains(&id) {
                        state.selection.iter().copied().collect()
                    } else {
                        vec![id]
                    };
                    let label = if group.len() > 1 {
                        format!("Delete {} nodes", group.len())
                    } else {
                        "Delete node".to_owned()
                    };
                    let why = (group.len() == 1).then(|| undeletable(s, id)).flatten();
                    let button = ui.add_enabled(why.is_none(), egui::Button::new(label));
                    let button = match why {
                        Some(why) => button.on_disabled_hover_text(why),
                        None => button,
                    };
                    if button.clicked() {
                        delete = Some(group);
                        ui.close();
                    }
                }
            });
        }
    }
    if let Some(id) = open_setup {
        state.setup.open = Some(id);
    }
    if let Some(id) = bake {
        bake_motions(s, id);
        state.properties = PropertyDraft::new(s, id);
    }
    if make_group {
        group_selection(s, state);
    }
    if let Some((id, source)) = open_as_code {
        set_code(s, id, "Open as code", |kind| *kind = code_node(source));
        s.code_editor = Some(crate::session::CodeTarget::Node(id));
    }
    match group_action {
        Some(("enter", g)) => enter_group(s, state, g),
        Some(("rename", g)) => {
            let name = groups
                .get(g)
                .map(|group| group.name.clone())
                .unwrap_or_default();
            state.renaming = Some((g, name));
        }
        Some(("ungroup", g)) => {
            state.group_selection = BTreeSet::from([g]);
            ungroup_selected(s, state);
        }
        Some(("share", g)) => save_group_as_extra(s, g),
        _ => {}
    }
    if let Some(ids) = delete {
        if delete_nodes(s, &ids) > 0 {
            state.selection.clear();
        }
    }
    if let Some(id) = unlink {
        let before = s.doc.graph.links().to_vec();
        let after: Vec<Link> = before
            .iter()
            .copied()
            .filter(|l| l.from != id && l.to != id)
            .collect();
        let was_custom = s.doc.custom_wiring;
        s.history.apply(
            &mut s.doc,
            "Disconnect node",
            vec![Edit::RewireNodes {
                before,
                after,
                was_custom,
            }],
        );
    }
    if let Some(input) = disconnect {
        edit_link(s, None, input, None);
    }
    if let Some(id) = smart_joint {
        toggle_smart_joint(s, id);
    }
    if let Some(id) = convert {
        convert_drawing(s, id);
        ui.ctx().request_repaint();
    }

    for (&input, &point) in &inputs {
        let node = s.doc.graph.node(input.0);
        let peg = node.is_some_and(|n| matches!(n.kind, NodeKind::Peg(_)));
        let motion = peg && input.1 == symphony_core::graph::MOTION_PORT;
        let port_name = match node.map(|n| &n.kind) {
            Some(NodeKind::Effect(e)) if e.has_matte_port() => {
                Some(if input.1 == 0 { "Image" } else { "Matte" }.to_owned())
            }
            Some(NodeKind::Code(code)) => code_inputs(code).get(input.1).cloned(),
            _ => None,
        };
        if let Some(port_name) = port_name.filter(|_| zoom >= 0.75) {
            painter.text(
                point - Vec2::Y * 8.0,
                Align2::CENTER_BOTTOM,
                port_name,
                theme::dense(),
                theme::TEXT_SECONDARY,
            );
        }
        // Named while a chart's cable is looking for it.
        let chart_cable = matches!(state.drag, Some(Drag::Cable { source, .. })
            if matches!(s.doc.graph.node(source).map(|n| &n.kind), Some(NodeKind::Chart(_))));
        if motion && zoom >= 0.75 && chart_cable {
            painter.text(
                point - Vec2::Y * 8.0,
                Align2::CENTER_BOTTOM,
                "Motion",
                theme::dense(),
                theme::TEXT_SECONDARY,
            );
        }
        let shape = if motion {
            Socket::Motion
        } else if node.is_some_and(|n| {
            matches!(
                n.kind,
                NodeKind::Peg(_)
                    | NodeKind::Drawing { .. }
                    | NodeKind::Skeleton(_)
                    | NodeKind::Bone(_)
            )
        }) {
            Socket::Transform
        } else {
            Socket::Image
        };
        let compatible = match state.drag {
            Some(Drag::Cable { source, .. }) => {
                s.doc.graph.can_connect_to(source, input.0, input.1)
            }
            _ => true,
        };
        let filled = s.doc.graph.input(input.0, input.1).is_some();
        let target = match state.drag {
            Some(Drag::Cable { source, old_input }) => {
                hover.and_then(|p| drop_target(&s.doc.graph, source, old_input, p)) == Some(input)
            }
            _ => hover.is_some_and(|p| p.distance(point) <= hit_radius),
        };
        let highlighted = (target && compatible)
            || state.selection.contains(&input.0)
            || s.doc
                .graph
                .input(input.0, input.1)
                .is_some_and(|source| state.selection.contains(&source));
        let ink = s
            .doc
            .graph
            .input(input.0, input.1)
            .and_then(|from| peg_colour(&s.doc.graph, from));
        socket(&painter, point, shape, filled, highlighted, ink, zoom);
    }
    for (id, point) in outputs {
        let shape = match s.doc.graph.node(id).map(|n| &n.kind) {
            Some(NodeKind::Chart(_)) => Socket::Motion,
            Some(NodeKind::Peg(_) | NodeKind::Skeleton(_) | NodeKind::Bone(_)) => Socket::Transform,
            _ => Socket::Image,
        };
        let highlighted = hover.is_some_and(|p| p.distance(point) <= hit_radius)
            || state.selection.contains(&id)
            || selected_outputs.contains(&id);
        socket(
            &painter,
            point,
            shape,
            true,
            highlighted,
            peg_colour(&s.doc.graph, id),
            zoom,
        );
    }
    let bounds = cards
        .values()
        .chain(group_cards.values())
        .fold(Rect::NOTHING, |bounds, (card, _)| bounds.union(*card));
    minimap(&painter, viewport, bounds);
    // Renaming a group: a field over its card.
    if let Some((g, mut name)) = state.renaming.take() {
        if let Some((card, _)) = group_cards.get(&g) {
            let field = ui.put(
                card.shrink2(Vec2::new(8.0, 4.0) * zoom),
                egui::TextEdit::singleline(&mut name).align(Align2::CENTER_CENTER),
            );
            if !field.has_focus() && !field.lost_focus() {
                field.request_focus();
            }
            let done = field.lost_focus();
            let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if done && !cancel && !name.trim().is_empty() {
                let mut after = groups.clone();
                if let Some(group) = after.groups.get_mut(&g) {
                    group.name = name.trim().to_owned();
                }
                set_groups(s, "Rename group", after);
            } else if !done {
                state.renaming = Some((g, name));
            }
        }
    }
    // Where you are: the top, then each group down to this one.
    if level.is_some() {
        let path = groups.path(level);
        let strip = Rect::from_min_size(
            viewport.min + Vec2::splat(8.0),
            Vec2::new(viewport.width() - 16.0, 28.0),
        );
        let mut go: Option<Option<GroupId>> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button("Top")
                    .on_hover_text("Back to the top of the graph")
                    .clicked()
                {
                    go = Some(None);
                }
                for (i, &g) in path.iter().enumerate() {
                    ui.label(egui::RichText::new("›").color(theme::TEXT_SECONDARY));
                    let name = groups.get(g).map_or("", |group| group.name.as_str());
                    let here = i + 1 == path.len();
                    if ui.add_enabled(!here, egui::Button::new(name)).clicked() {
                        go = Some(Some(g));
                    }
                }
            });
        });
        if let Some(target) = go {
            let from = state.group;
            state.group = target;
            state.selection.clear();
            // The group just left shows selected on the way out.
            state.group_selection = path
                .iter()
                .copied()
                .find(|&g| groups.get(g).is_some_and(|group| group.parent == target))
                .into_iter()
                .collect();
            let _ = from;
            state.drag = None;
            state.fit_next = level_bounds(s, target);
        }
    }
    let hovered = if state.drag.is_none() {
        hover.and_then(node_at)
    } else {
        None
    };
    hover_thumbnail(
        ui,
        s,
        state,
        hovered.and_then(|id| Some((id, cards.get(&id)?.0))),
    );
}

/// Hovering a drawing node shows a small picture of its current drawing
/// beside it, fading in and out.
fn hover_thumbnail(
    ui: &egui::Ui,
    s: &Session,
    state: &mut NodeViewState,
    hovered: Option<(NodeId, Rect)>,
) {
    const SIDE: u32 = 112;
    let target = hovered.and_then(|(id, card)| {
        let NodeKind::Drawing { column } = s.doc.graph.node(id)?.kind else {
            return None;
        };
        let col = s.doc.xsheet.column(column)?;
        let drawing = col.get(s.frame);
        Some((id, card, column, drawing, col.name.clone()))
    });
    if let Some((id, card, column, drawing, name)) = &target {
        let label = match drawing.and_then(|d| s.doc.drawings.get(&d)) {
            Some(d) => format!("{name}, drawing {}", d.name),
            None => format!("{name}: no drawing on this frame"),
        };
        state.thumb_at = Some((*card, label));
        if let Some(d) = drawing {
            let key = (*d, s.doc.version, s.frame);
            if state.thumb.as_ref().is_none_or(|(k, _)| *k != key) {
                let texture = symphony_render::render_drawing_thumbnail(
                    &s.doc, *id, *column, *d, s.frame, SIDE,
                )
                .map(|pix| {
                    ui.ctx().load_texture(
                        "node-hover-thumbnail",
                        egui::ColorImage::from_rgba_premultiplied(
                            [pix.width() as usize, pix.height() as usize],
                            pix.data(),
                        ),
                        egui::TextureOptions::LINEAR,
                    )
                });
                state.thumb = Some((key, texture));
            }
        } else {
            state.thumb = None;
        }
    }
    let shown = symphony_ui::motion::presence(
        ui.ctx(),
        egui::Id::unique("node-hover-thumbnail"),
        target.is_some(),
    );
    let Some((card, label)) = state.thumb_at.clone().filter(|_| shown > 0.0) else {
        return;
    };
    let stage = crate::session::CanvasColours::get(s.colours.stage);
    let texture = state.thumb.as_ref().and_then(|(_, t)| t.clone());
    egui::Area::new(egui::Id::unique("node-hover-thumbnail-area"))
        .order(egui::Order::Tooltip)
        .fixed_pos(card.right_top() + Vec2::new(10.0, 0.0))
        .interactable(false)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.multiply_opacity(shown);
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let size = Vec2::splat(SIDE as f32);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                ui.painter().rect_filled(rect, theme::RADIUS_CONTROL, stage);
                if let Some(t) = texture {
                    ui.painter().image(
                        t.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                ui.label(
                    egui::RichText::new(label)
                        .font(theme::dense())
                        .color(theme::TEXT_SECONDARY),
                );
            });
        });
}

/// A port's shape says what it carries: images are round, transforms
/// square, a chart's motion a diamond.
#[derive(Clone, Copy, PartialEq)]
enum Socket {
    Image,
    Transform,
    Motion,
}

fn socket(
    painter: &egui::Painter,
    point: Pos2,
    shape: Socket,
    filled: bool,
    hover: bool,
    ink: Option<egui::Color32>,
    zoom: f32,
) {
    let radius = if hover { 5.0 } else { 3.5 } * zoom.clamp(0.25, 1.4);
    let color = if hover {
        theme::ACCENT_SELECT
    } else {
        ink.unwrap_or(theme::LINE_CONTROL)
    };
    let fill = if filled { color } else { theme::BG_INPUT };
    let stroke = Stroke::new(1.0, color);
    match shape {
        Socket::Transform => {
            painter.rect(
                Rect::from_center_size(point, Vec2::splat(radius * 2.0)),
                1.0,
                fill,
                stroke,
                StrokeKind::Inside,
            );
        }
        Socket::Motion => {
            let r = radius * 1.3;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    point - Vec2::Y * r,
                    point + Vec2::X * r,
                    point + Vec2::Y * r,
                    point - Vec2::X * r,
                ],
                fill,
                stroke,
            ));
        }
        Socket::Image => {
            painter.circle(point, radius, fill, stroke);
        }
    }
}

#[derive(Clone)]
enum LibraryItem {
    Drawing,
    // Boxed: a node kind is much bigger than the other item.
    Node(Box<NodeKind>),
}

fn add_library_item(
    s: &mut Session,
    state: &mut NodeViewState,
    item: &LibraryItem,
    at: Option<[f32; 2]>,
) {
    match item {
        LibraryItem::Drawing => {
            let at = at.map(|at| free_spot(s, at, W));
            s.add_layer_at(at);
            if let Some(id) = s.doc.layers.get(s.selected).map(|layer| layer.node) {
                s.select_graph_node(id, true);
            }
        }
        LibraryItem::Node(kind) => match at {
            Some(at) => add_node(s, fit_to_stage(s, (**kind).clone()), at),
            None => add_from_search(s, state, (**kind).clone()),
        },
    }
}

/// The Node Library's headings, in order. Insert shows the same groups in
/// the same order (docs/DESIGN.md D3.22).
pub const LIBRARY_GROUPS: [&str; 11] = [
    "Artwork",
    "Rigging",
    "Motion",
    "Compositing",
    "Effects",
    "Colour",
    "Light and Detail",
    "Matte",
    "Stylize",
    "Code",
    "Output",
];

/// The Node Library heading `kind` is under.
pub fn library_group(kind: &NodeKind) -> &'static str {
    library_details(kind).0
}

/// The nodes Insert offers under `group`, in the library's order. The
/// drawing layer has its own line (Insert → Add drawing layer).
pub fn insertable(group: &str) -> Vec<NodeKind> {
    addable_nodes()
        .chain([smart_chart()])
        .filter(|kind| library_group(kind) == group)
        .collect()
}

fn library_details(kind: &NodeKind) -> (&'static str, &'static str) {
    match kind {
        NodeKind::Code(_) => (
            "Code",
            "Your own effect, written in code: it decides the colour of every pixel.",
        ),
        NodeKind::Drawing { .. } => (
            "Artwork",
            "Exposes a drawing from the Timeline and sends it into the composite.",
        ),
        NodeKind::Peg(p) if p.motions.first().is_some_and(is_library_motion) => (
            "Motion",
            match p.motions[0].kind {
                MotionKind::Shake(_) => {
                    "A peg that shakes: camera shake, impacts and jitter, smooth or in \
                         jumps (Harmony's Shake and Quake)."
                }
                MotionKind::Orbit { .. } => "A peg that goes round and round by itself.",
                MotionKind::Bounce { .. } => {
                    "A peg that hops and lands by itself, squashing as it lands."
                }
                MotionKind::Pendulum { .. } => "A peg that swings back and forth by itself.",
                MotionKind::Spin { .. } => "A peg that turns steadily by itself.",
                _ => "A peg that moves by itself.",
            },
        ),
        NodeKind::Peg(_) => (
            "Rigging",
            "Moves, rotates, scales, or changes the depth of connected artwork.",
        ),
        NodeKind::Skeleton(_) => (
            "Rigging",
            "Moves the whole bone rig. A new skeleton starts with a connected bone.",
        ),
        NodeKind::Bone(_) => (
            "Rigging",
            "Poses attached drawings and bends vector artwork around a joint.",
        ),
        NodeKind::MeshWarp(_) => (
            "Rigging",
            "Deforms artwork with a grid or points placed on the drawing.",
        ),
        NodeKind::Composite => (
            "Compositing",
            "Stacks image inputs in port order, with the leftmost in front. Also called Composite.",
        ),
        NodeKind::Effect(Effect::Mask { .. }) => (
            "Compositing",
            "Uses a matte to reveal or hide parts of an image.",
        ),
        NodeKind::Effect(Effect::Blend { .. }) => {
            ("Compositing", "Blends an image with the artwork behind it.")
        }
        NodeKind::Effect(Effect::Opacity { .. }) => (
            "Compositing",
            "Adjusts the transparency of the input image.",
        ),
        NodeKind::Gradient(_) => (
            "Artwork",
            "Generates a two-colour gradient for a background or effect.",
        ),
        NodeKind::Effect(Effect::Blur { .. }) => (
            "Effects",
            "Box, Gaussian, directional, radial, motion trail, bokeh or matte-driven blur.",
        ),
        NodeKind::Effect(Effect::Time { .. }) => (
            "Motion",
            "Holds the input on twos or threes, or shifts it earlier or later in time.",
        ),
        NodeKind::Effect(Effect::Texture { .. }) => (
            "Effects",
            "Blend paper, linen or halftone dots into the input, preserving transparency.",
        ),
        NodeKind::Effect(Effect::Grain { .. }) => (
            "Effects",
            "Adds an adjustable grain texture to the input image.",
        ),
        NodeKind::Effect(Effect::Filter { filter, .. }) => (filter.group(), filter.description()),
        NodeKind::Display => (
            "Output",
            "Shows the final composite in Camera. Every scene starts with one.",
        ),
        NodeKind::Write => (
            "Output",
            "Exports the connected branch as an image sequence, GIF or movie.",
        ),
        NodeKind::Chart(_) => (
            "Motion",
            "A timing and spacing chart: points on key poses, a smooth path and \
             frame spacing. A guide on its own; changes no artwork.",
        ),
    }
}

pub fn library(ui: &mut egui::Ui, s: &mut Session, state: &mut NodeViewState) {
    let mut add = None;
    egui::Frame::new()
        .inner_margin(egui::Margin::same(theme::CARD_PAD))
        .show(ui, |ui| {
            ui.add_sized(
                [ui.available_width(), theme::ROW],
                egui::TextEdit::singleline(&mut state.library_search).hint_text("Find a node"),
            );
            let query = state.library_search.trim().to_lowercase();
            let drawing = NodeKind::Drawing {
                column: symphony_core::id::Id(0),
            };
            egui::ScrollArea::vertical().show(ui, |ui| {
                // Build each template once. Several include mesh or code data.
                let mut groups = BTreeMap::<_, Vec<_>>::new();
                for kind in std::iter::once(drawing)
                    .chain(addable_nodes())
                    .chain([smart_chart(), NodeKind::Display])
                {
                    let (category, description) = library_details(&kind);
                    let alias = if matches!(kind, NodeKind::Composite) {
                        "composite"
                    } else {
                        ""
                    };
                    if query.is_empty()
                        || [kind_label(&kind), category, description, alias]
                            .iter()
                            .any(|t| t.to_lowercase().contains(&query))
                    {
                        groups.entry(category).or_default().push(kind);
                    }
                }
                if groups.is_empty() {
                    ui.label("No matching Symphony nodes");
                }
                for group in LIBRARY_GROUPS {
                    let Some(items) = groups.remove(group) else {
                        continue;
                    };
                    ui.heading(group);
                    for kind in items {
                        let title = kind_label(&kind);
                        let (_, description) = library_details(&kind);
                        let item = match kind {
                            NodeKind::Drawing { .. } => Some(LibraryItem::Drawing),
                            NodeKind::Display => None,
                            _ => Some(LibraryItem::Node(Box::new(kind))),
                        };
                        ui.horizontal(|ui| {
                            if let Some(item) = item {
                                let width = (ui.available_width() - 52.).max(28.);
                                let label = ui
                                    .allocate_ui_with_layout(
                                        Vec2::new(width, theme::TOOLBAR_BUTTON),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_width(width);
                                            ui.add(
                                                egui::Label::new(title).wrap().sense(Sense::drag()),
                                            )
                                        },
                                    )
                                    .inner;
                                label.dnd_set_drag_payload(item.clone());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let button = ui.add(
                                            egui::Button::new("Add")
                                                .min_size(Vec2::new(40., theme::TOOLBAR_BUTTON)),
                                        );
                                        button.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::Role::Button,
                                                true,
                                                format!("Add {title}"),
                                            )
                                        });
                                        if button.on_hover_text(format!("Add {title}")).clicked() {
                                            add = Some(item);
                                        }
                                    },
                                );
                            } else {
                                ui.label(title);
                            }
                        });
                        ui.label(egui::RichText::new(description).color(theme::TEXT_SECONDARY));
                        ui.add_space(5.0);
                    }
                }
                if !s.doc.harmony_nodes.is_empty() {
                    ui.collapsing("Imported scene", |ui| {
                        for (name, count) in &s.doc.harmony_nodes {
                            if name.to_lowercase().contains(&query) {
                                ui.label(format!("{name} × {count}"));
                            }
                        }
                        for link in &s.doc.harmony_connections {
                            if [link.group.as_str(), link.from.as_str(), link.to.as_str()]
                                .iter()
                                .any(|name| name.to_lowercase().contains(&query))
                            {
                                ui.label(format!(
                                    "{} [{}] → {} [{}]",
                                    link.from, link.output, link.to, link.input
                                ));
                            }
                        }
                    });
                }
                ui.collapsing("Harmony reference", |ui| {
                    for row in
                        include_str!("../../../../docs/reference/harmony-27-nodes.tsv").lines()
                    {
                        let mut fields = row.split('\t');
                        let (Some(category), Some(name), Some(path)) =
                            (fields.next(), fields.next(), fields.next())
                        else {
                            continue;
                        };
                        if category.to_lowercase().contains(&query)
                            || name.to_lowercase().contains(&query)
                        {
                            ui.hyperlink_to(
                                name,
                                format!("https://docs.toonboom.com/help/harmony-27/premium/{path}"),
                            )
                            .on_hover_text(category);
                        }
                    }
                });
            });
        });
    if let Some(item) = add {
        add_library_item(s, state, &item, None);
    }
}

pub fn drawing_conversion_label(s: &Session, id: NodeId) -> Option<&'static str> {
    let node = s.doc.graph.node(id)?;
    matches!(node.kind, NodeKind::Drawing { .. }).then(|| {
        if s.doc.graph.is_drawing_matte(id) {
            "Convert to Drawing"
        } else {
            "Convert to Mask Drawing"
        }
    })
}

pub fn convert_drawing(s: &mut Session, id: NodeId) {
    let Some(label) = drawing_conversion_label(s, id) else {
        return;
    };
    let before = s.doc.graph.is_drawing_matte(id);
    s.history.apply(
        &mut s.doc,
        label,
        vec![Edit::SetDrawingMatte {
            id,
            before,
            after: !before,
        }],
    );
}

/// Save a group as a node group extra, in a folder ready to put on GitHub
/// (docs/plans/extra-tools.md).
fn save_group_as_extra(s: &mut Session, group: symphony_core::node_group::GroupId) {
    use crate::extras;
    let file = match extras::from_group(s, group) {
        Ok(file) => file,
        Err(e) => return s.note(e),
    };
    let Some(folder) = rfd::FileDialog::new()
        .set_title("Save the group as an extra in…")
        .pick_folder()
    else {
        return;
    };
    let manifest = extras::Manifest {
        name: file.name.clone(),
        kind: extras::NODE_GROUP.into(),
        version: "1.0.0".into(),
        description: String::new(),
        author: String::new(),
        licence: String::new(),
        uses_ai: false,
        symphony: env!("CARGO_PKG_VERSION").into(),
        files: vec![extras::GROUP_FILE.into()],
    };
    match extras::save(&folder, &manifest, &file) {
        Ok(at) => s.note(format!(
            "Saved {} to {}. Put that folder on GitHub with the topic {} to share it.",
            file.name,
            at.display(),
            extras::TOPIC
        )),
        Err(e) => s.note(e),
    }
}

/// Add a code node named `name` (an installed node extra), placed as
/// Search places nodes.
pub fn add_code_node(s: &mut Session, state: &mut NodeViewState, name: &str, source: &str) {
    let id = s.doc.graph.next_id();
    add_from_search(s, state, code_node(source));
    let Some(before) = s.doc.graph.node(id).cloned() else {
        return;
    };
    if before.name != name {
        let mut after = before.clone();
        after.name = name.to_owned();
        s.history.apply(
            &mut s.doc,
            "Name node",
            vec![Edit::SetNodeProperties { id, before, after }],
        );
    }
}

/// The code version of a built-in node, when there is one (Open as code).
fn code_equivalent(kind: &NodeKind) -> Option<&'static str> {
    let name = match kind {
        NodeKind::Effect(Effect::Filter { filter, .. }) => match filter {
            Filter::Greyscale { .. } => "Greyscale",
            Filter::Negate { .. } => "Invert",
            Filter::Vignette { .. } => "Vignette",
            Filter::Posterize { .. } => "Posterize",
            Filter::Pixelate { .. } => "Pixelate",
            Filter::ChromaticAberration { .. } => "Chromatic aberration",
            Filter::Glow { .. } => "Soft glow",
            _ => return None,
        },
        _ => return None,
    };
    symphony_code::EXAMPLES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, src)| *src)
}

/// Change a node's kind as one undo step.
pub(super) fn set_code(
    s: &mut Session,
    id: NodeId,
    name: &str,
    change: impl FnOnce(&mut NodeKind),
) {
    let Some(before) = s.doc.graph.node(id).cloned() else {
        return;
    };
    let mut after = before.clone();
    change(&mut after.kind);
    if after != before {
        s.history.apply(
            &mut s.doc,
            name,
            vec![Edit::SetNodeProperties { id, before, after }],
        );
    }
}

/// A setting's name from code ("glow_radius") as words ("Glow radius").
pub(super) fn setting_label(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => words,
    }
}

/// A code node's Node Properties: what its code says it does, the
/// settings it declares (grouped by its `@section`s, each as its comment
/// asks), then its code (D3.25). Settings key like any node's.
fn code_form(
    ui: &mut egui::Ui,
    s: &mut Session,
    code: &mut symphony_core::graph::CodeNode,
    id: NodeId,
    name: &str,
) {
    let (frame, animate) = (s.frame, s.animate);
    code_settings(
        ui,
        &symphony_render::code::compiled(&code.source),
        code,
        &format!("code-{}", id.0),
        frame,
        animate,
        "Until the code runs, the picture passes through unchanged.",
    );
    form::actions(ui, |ui| {
        if ui.button("Edit code…").clicked() {
            s.code_editor = Some(crate::session::CodeTarget::Node(id));
        }
        if ui
            .button("Save as extra…")
            .on_hover_text("Save it as a new node to share on GitHub (Preferences → Extra tools)")
            .clicked()
        {
            save_code_as_extra(s, name, &code.source);
        }
    });
}

/// Code's settings, laid out as its comments ask: loose ones first, then
/// each `@section` folding. `key` keeps the sections' open state apart.
fn code_settings(
    ui: &mut egui::Ui,
    compiled: &symphony_core::motion::Compiled,
    code: &mut symphony_core::graph::CodeNode,
    key: &str,
    frame: u32,
    animate: bool,
    broken: &str,
) {
    match compiled {
        Err(e) => {
            ui.colored_label(theme::STATE_DANGER, e.to_string());
            hint(ui, broken);
        }
        Ok(program) => {
            if let Some(about) = &program.meta.about {
                form::how(ui, about);
            }
            if program.settings().next().is_none() {
                hint(
                    ui,
                    "No settings yet. Add one to the code: uniform float amount = 0.5; // 0..1",
                );
            }
            // Loose settings first, then each section in the code's order.
            let mut sections: Vec<Option<&str>> = vec![None];
            for u in program.settings() {
                if !sections.contains(&u.section.as_deref()) {
                    sections.push(u.section.as_deref());
                }
            }
            for section in sections {
                let mut settings = program
                    .settings()
                    .filter(|u| u.section.as_deref() == section)
                    .peekable();
                if settings.peek().is_none() {
                    continue;
                }
                match section {
                    None => {
                        for u in settings {
                            code_setting(ui, code, u, frame, animate);
                        }
                    }
                    Some(title) => {
                        form::section(ui, &format!("{key}-{title}"), title, true, |ui| {
                            for u in settings {
                                code_setting(ui, code, u, frame, animate);
                            }
                        });
                    }
                }
            }
        }
    }
}

/// One setting of a code node, edited the way its comment asks.
fn code_setting(
    ui: &mut egui::Ui,
    code: &mut symphony_core::graph::CodeNode,
    u: &symphony_code::Uniform,
    frame: u32,
    animate: bool,
) {
    use symphony_code::{Control, Ty};
    let mut v = code.value_at(&u.name, frame).unwrap_or(u.default);
    let before = v;
    let mut label = u.label.clone().unwrap_or_else(|| setting_label(&u.name));
    if code.keys.contains_key(&u.name) {
        // Animated: say so, as the Timeline's diamonds do.
        label.push_str(" ◆");
    }
    let help = u.help.as_deref();
    let step = u.step.unwrap_or(if u.whole { 1.0 } else { 0.0 });
    match (&u.control, u.ty) {
        (Control::Choice(items), _) if !items.is_empty() => {
            let mut pick = (v[0].round().max(0.0) as usize).min(items.len() - 1);
            if items.len() <= 3 {
                let options: Vec<(usize, &str)> = items
                    .iter()
                    .enumerate()
                    .map(|(k, t)| (k, t.as_str()))
                    .collect();
                form::choice(ui, &label, help, &mut pick, &options);
            } else {
                form::row(ui, &label, help, |ui| {
                    egui::ComboBox::from_id_salt(("code-choice", &u.name))
                        .selected_text(&items[pick])
                        .show_ui(ui, |ui| {
                            for (k, item) in items.iter().enumerate() {
                                ui.selectable_value(&mut pick, k, item);
                            }
                        });
                });
            }
            v[0] = pick as f32;
        }
        (Control::Angle, _) => {
            let (lo, hi) = u.range.unwrap_or((-180.0, 180.0));
            form::slider_row(
                ui,
                &label,
                help,
                egui::Slider::new(&mut v[0], lo..=hi)
                    .suffix("°")
                    .step_by(f64::from(step.max(0.0))),
            );
        }
        (_, Ty::Bool) => {
            let mut on = v[0] != 0.0;
            form::toggle(ui, &mut on, &label, help);
            v[0] = if on { 1.0 } else { 0.0 };
        }
        (_, Ty::Float) => match u.range {
            Some((lo, hi)) => {
                let mut slider = egui::Slider::new(&mut v[0], lo..=hi);
                if step > 0.0 {
                    slider = slider.step_by(f64::from(step));
                }
                if u.whole {
                    slider = slider.integer();
                }
                form::slider_row(ui, &label, help, slider);
            }
            None => {
                form::row(ui, &label, help, |ui| {
                    let mut drag =
                        egui::DragValue::new(&mut v[0]).speed(if step > 0.0 { step } else { 0.01 });
                    if u.whole {
                        drag = drag.fixed_decimals(0);
                    }
                    ui.add(drag)
                });
                if u.whole {
                    v[0] = v[0].round();
                }
            }
        },
        (_, Ty::Vec3) => {
            form::row(ui, &label, help, |ui| {
                let mut rgb = [v[0], v[1], v[2]];
                egui::color_picker::color_edit_button_rgb(ui, &mut rgb);
                v[..3].copy_from_slice(&rgb);
            });
        }
        (_, Ty::Vec4) => {
            form::row(ui, &label, help, |ui| {
                // Straight colour in the code, so alpha stays separate.
                let mut c = egui::Rgba::from_rgba_unmultiplied(v[0], v[1], v[2], v[3]);
                let edited = egui::color_picker::color_edit_button_rgba(
                    ui,
                    &mut c,
                    egui::color_picker::Alpha::OnlyBlend,
                )
                .changed();
                // Only on an edit: the round trip isn't exact.
                if edited {
                    let a = c.a();
                    v = if a > 0.0 {
                        [c.r() / a, c.g() / a, c.b() / a, a]
                    } else {
                        [v[0], v[1], v[2], 0.0]
                    };
                }
            });
        }
        (control, Ty::Vec2) => {
            let point = *control == Control::Point;
            let speed = if step > 0.0 { step } else { 0.01 };
            let help = match (help, point) {
                (Some(h), _) => Some(h),
                (None, true) => Some("A point on the picture: drag it on the Camera view."),
                (None, false) => None,
            };
            form::row(ui, &label, help, |ui| {
                ui.add(egui::DragValue::new(&mut v[0]).speed(speed).prefix("X "));
                ui.add(egui::DragValue::new(&mut v[1]).speed(speed).prefix("Y "));
            });
        }
    }
    if v != before {
        code.set(&u.name, v, frame, animate);
    }
}

/// Each setting a code node's code declares, with its default: what
/// Set Keyframe keys.
fn code_defaults(source: &str) -> Vec<(String, [f32; 4])> {
    symphony_render::code::compiled(source).map_or_else(
        |_| Vec::new(),
        |p| p.settings().map(|u| (u.name.clone(), u.default)).collect(),
    )
}

/// The names of a code node's input ports: from its `@inputs`, else
/// Image and a second picture.
pub fn code_inputs(code: &symphony_core::graph::CodeNode) -> Vec<String> {
    symphony_render::code::compiled(&code.source)
        .ok()
        .map(|p| p.meta.inputs.clone())
        .filter(|i| !i.is_empty())
        .unwrap_or_else(|| vec!["Image".into(), "Second".into()])
}

/// Save a code node as an extra: a new node others can install.
fn save_code_as_extra(s: &mut Session, name: &str, source: &str) {
    use crate::extras;
    let Some(folder) = rfd::FileDialog::new()
        .set_title("Save the node as an extra in…")
        .pick_folder()
    else {
        return;
    };
    let manifest = extras::Manifest {
        name: name.to_owned(),
        kind: extras::NODE.into(),
        version: "1.0.0".into(),
        description: String::new(),
        author: String::new(),
        licence: String::new(),
        uses_ai: false,
        symphony: env!("CARGO_PKG_VERSION").into(),
        files: vec![extras::CODE_FILE.into()],
    };
    match extras::save_files(
        &folder,
        &manifest,
        &[(extras::CODE_FILE, source.to_owned())],
    ) {
        Ok(at) => s.note(format!(
            "Saved {name} to {}. Put that folder on GitHub with the topic {} to share it.",
            at.display(),
            extras::TOPIC
        )),
        Err(e) => s.note(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window `add` draws in, after a few frames, as egui sizes it.
    fn settled_width(mut add: impl FnMut(&mut egui::Ui)) -> f32 {
        let ctx = egui::Context::default();
        let mut width = 0.0;
        for _ in 0..40 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
                ..Default::default()
            };
            let mut out = ctx.run_pass(input, |ctx| {
                egui::Window::new("Node Properties")
                    .default_size([328.0, 420.0])
                    .show(ctx, |ui| {
                        add(ui);
                        width = ui.min_rect().width();
                    });
            });
            out.textures_delta.clear();
        }
        width
    }

    #[test]
    fn a_live_drag_is_one_undo_step() {
        let mut s = Session::new_scene();
        s.animate = false;
        let camera = s.doc.display;
        let mut draft = PropertyDraft::new(&s, camera).unwrap();
        for glow in [0.2, 0.4, 0.6] {
            draft.camera.as_mut().unwrap().light.glow = glow;
            apply_properties_as(
                &mut s,
                &mut draft,
                false,
                false,
                Some("node-properties-live"),
            );
        }
        assert_eq!(s.doc.camera.light.glow, 0.6);
        s.end_gesture();
        s.history.undo(&mut s.doc);
        assert_eq!(s.doc.camera.light.glow, 0.0);
    }

    #[test]
    fn a_long_number_doesnt_widen_its_panel() {
        let mut v = 12345.678f32;
        let width = settled_width(|ui| {
            form::slider_row(
                ui,
                "Long",
                None,
                egui::Slider::new(&mut v, 0.0..=99999.0)
                    .step_by(0.001)
                    .suffix(" units"),
            );
        });
        // Its own room, not the longest track (360) the panel would grow to.
        assert!(width < 400.0, "{width}");
    }

    #[test]
    fn camera_numbers_fit_their_rows_at_both_ends() {
        type Row = (
            std::ops::RangeInclusive<f32>,
            usize,
            (&'static str, &'static str),
        );
        let rows: [Row; 9] = [
            (0.0..=1.0, 2, ("", "")),
            (-1.0..=1.0, 2, ("", "")),
            (0.0..=60.0, 0, ("", " px")),
            (-90.0..=90.0, 0, ("", "°")),
            (0.0..=2.0, 2, ("", "")),
            (1.0..=120.0, 0, ("", " px")),
            (0.0..=8.0, 1, ("", " px")),
            (-1000.0..=4000.0, 0, ("", "")),
            (1.0..=22.0, 1, ("f/", "")),
        ];
        for (range, decimals, text) in rows {
            for end in [*range.start(), *range.end()] {
                let mut v = end;
                let width = settled_width(|ui| {
                    camera_slider(
                        ui,
                        "Colour fringes",
                        "",
                        &mut v,
                        range.clone(),
                        decimals,
                        text,
                    );
                });
                assert!(width < 340.0, "{text:?} at {end}: {width}");
            }
        }
    }

    #[test]
    fn camera_settings_keep_the_properties_window_narrow() {
        use symphony_core::camera::{CameraSettings, Lens};
        for lens in Lens::KINDS {
            let mut fov = 60.0;
            let mut camera = CameraSettings {
                lens,
                ..Default::default()
            };
            let width = settled_width(|ui| {
                lens_settings(ui, &mut fov, &mut camera.lens);
                camera_settings(ui, &mut camera, &[], 1, false);
            });
            assert!(width < 360.0, "{}: {width}", lens.title());
        }
    }

    fn overlapping(s: &Session) -> Vec<(NodeId, NodeId)> {
        let defaults = default_positions(s);
        let ids: Vec<NodeId> = s.doc.graph.nodes().map(|(id, _)| id).collect();
        let mut out = Vec::new();
        for (k, &a) in ids.iter().enumerate() {
            for &b in &ids[k + 1..] {
                let (pa, pb) = (
                    node_position(s, a, &defaults),
                    node_position(s, b, &defaults),
                );
                let (wa, wb) = (card_width(&s.doc.graph, a), card_width(&s.doc.graph, b));
                if (pa.x - pb.x).abs() < (wa + wb) / 2.0 && (pa.y - pb.y).abs() < H {
                    out.push((a, b));
                }
            }
        }
        out
    }

    /// Cards pushed apart: none overlap, and held cards stay put.
    #[test]
    fn relaxing_clears_overlaps_and_keeps_held_cards() {
        let ids = [NodeId(1), NodeId(2), NodeId(3)];
        let mut p: BTreeMap<NodeId, Vec2> =
            ids.iter().map(|&id| (id, Vec2::new(5.0, 5.0))).collect();
        let held: BTreeSet<NodeId> = [NodeId(2)].into();
        relax(&mut p, |_| W, &held);
        assert_eq!(p[&NodeId(2)], Vec2::new(5.0, 5.0));
        for a in ids {
            for b in ids {
                if a < b {
                    let d = p[&a] - p[&b];
                    assert!(
                        d.x.abs() >= W + NODE_GAP - 0.5 || d.y.abs() >= H + NODE_GAP - 0.5,
                        "{a:?} {b:?} {d:?}"
                    );
                }
            }
        }
    }

    /// Arrange: nothing overlaps, each peg sits straight above its drawing,
    /// and cables between rows don't cross.
    #[test]
    fn bone_batch_updates_only_selected_fields_and_undoes_together() {
        use symphony_core::rig::Bone;
        let mut s = Session::new_scene();
        let graph = &mut s.doc.graph;
        let root = graph.add("Rig", NodeKind::Skeleton(Default::default()));
        let a = graph.add(
            "Shoulder",
            NodeKind::Bone(Bone {
                length: 90.0,
                ..Bone::default()
            }),
        );
        let b = graph.add(
            "Hip",
            NodeKind::Bone(Bone {
                length: 140.0,
                ..Bone::default()
            }),
        );
        let other = graph.add("Hand", NodeKind::Bone(Bone::default()));
        for id in [a, b, other] {
            graph.connect(root, id, 0);
        }
        edit_bone_batch(&mut s, &[a, b], "stiffness", true, |_, bone| {
            bone.spring_stiffness = 0.2
        });
        edit_bone_batch(&mut s, &[a, b], "stiffness", true, |_, bone| {
            bone.spring_stiffness = 0.7
        });
        s.end_gesture();
        let stiffness = |s: &Session, id| s.doc.graph.bone(id).unwrap().spring_stiffness;
        assert_eq!(
            [stiffness(&s, a), stiffness(&s, b), stiffness(&s, other)],
            [0.7, 0.7, 0.0]
        );
        assert_eq!(
            [
                s.doc.graph.bone(a).unwrap().length,
                s.doc.graph.bone(b).unwrap().length
            ],
            [90.0, 140.0]
        );
        s.undo();
        assert_eq!([stiffness(&s, a), stiffness(&s, b)], [0.0, 0.0]);
    }

    #[test]
    fn bone_add_drawing_wires_a_layer_and_undoes_in_one_step() {
        let mut s = Session::new_scene();
        add_node(&mut s, NodeKind::Bone(Default::default()), [0.0, 0.0]);
        let bone = s.selected_node.unwrap();
        add_bone_drawing(&mut s, bone);
        let layer = s.doc.layers[s.selected];
        assert_eq!(s.doc.graph.input(layer.peg, 0), Some(bone));
        assert_eq!(s.doc.graph.input(layer.node, 0), Some(layer.peg));
        assert_eq!(s.doc.graph.drawing_bone(layer.node, s.frame), Some(bone));
        add_bone_drawing(&mut s, bone);
        assert_eq!(s.layer_count(), 3);
        s.undo();
        assert_eq!(s.layer_count(), 2);
        s.undo();
        assert_eq!(s.layer_count(), 1);
        s.redo();
        assert_eq!(s.doc.graph.drawing_bone(layer.node, s.frame), Some(bone));
        change_bone_drawing(&mut s, bone, layer, false);
        assert_eq!(s.doc.graph.drawing_bone(layer.node, s.frame), None);
        s.undo();
        assert_eq!(s.doc.graph.drawing_bone(layer.node, s.frame), Some(bone));
    }

    #[test]
    fn arrange_aligns_artwork_and_first_effects_across_unequal_rigs() {
        let mut s = Session::demo();
        let a = s.doc.layers[0].node;
        let b = s.doc.layers[1].node;
        let composite = s.doc.composite;
        let g = &mut s.doc.graph;
        let skeleton = g.add("Rig", NodeKind::Skeleton(Default::default()));
        let upper = g.add("Upper", NodeKind::Bone(Default::default()));
        let lower = g.add("Lower", NodeKind::Bone(Default::default()));
        g.connect(skeleton, upper, 0);
        g.connect(upper, lower, 0);
        g.connect(lower, a, 0);
        let effect = || NodeKind::Effect(Effect::Opacity { amount: 0.5 });
        let first = g.add("First effect", effect());
        let parallel = g.add("Parallel effect", effect());
        let second = g.add("Second effect", effect());
        g.connect(a, first, 0);
        g.connect(first, second, 0);
        g.connect(b, parallel, 0);
        g.connect(second, composite, 0);
        g.connect(parallel, composite, 1);
        let links = g.links().to_vec();

        let mut state = NodeViewState::default();
        arrange(&mut s, &mut state);
        let y = |id| s.doc.node_positions[&id][1];
        assert!(y(skeleton) < y(upper) && y(upper) < y(lower) && y(lower) < y(a));
        assert_eq!(y(a), y(b));
        assert_eq!(y(first), y(parallel));
        assert!(y(a) < y(first) && y(first) < y(second) && y(second) < y(composite));
        assert!(links.iter().all(|link| y(link.from) < y(link.to)));
        assert_eq!(s.doc.graph.links(), links);
        assert!(overlapping(&s).is_empty());
        let arranged = s.doc.node_positions.clone();
        arrange(&mut s, &mut state);
        assert_eq!(s.doc.node_positions, arranged);
        s.undo();
        assert!(s.doc.node_positions.is_empty());
    }

    #[test]
    fn arrange_reserves_space_for_shared_branches() {
        let mut s = Session::demo();
        let mut state = NodeViewState::default();
        crate::shot::branch_scene(&mut s, &mut state);
        let pos = s.doc.node_positions.clone();
        let named =
            |name: &str| pos[&s.doc.graph.nodes().find(|(_, n)| n.name == name).unwrap().0][0];
        let drawing = |i: usize| pos[&s.doc.layers[i].node][0];
        let pass = s
            .doc
            .graph
            .nodes()
            .find(|(_, n)| n.name == "Head pass")
            .unwrap()
            .0;
        assert_eq!(pos[&s.doc.layers[1].node][1], pos[&pass][1]);
        assert!(drawing(1) + W < named("Detail"));
        assert!(named("Detail") < drawing(0) && drawing(0) < named("Soft edge"));
        assert!(named("Soft edge") + W < drawing(2));
        assert_eq!(named("Soft edge"), named("Glow strength"));
        assert!(overlapping(&s).is_empty());
        arrange(&mut s, &mut state);
        assert_eq!(pos, s.doc.node_positions);
    }

    #[test]
    fn layers_reveal_both_branches_and_jump_from_filter() {
        use egui_kittest::kittest::Queryable;
        let mut s = Session::demo();
        let mut state = NodeViewState::default();
        crate::shot::branch_scene(&mut s, &mut state);
        let detail = s
            .doc
            .graph
            .nodes()
            .find(|(_, n)| n.name == "Detail")
            .unwrap()
            .0;
        let mut h = Harness::builder()
            .with_size(Vec2::new(640., 770.))
            .build_ui_state(|ui, (s, state)| layer_stack(ui, s, state), (s, state));
        h.run_steps(3);
        assert!(h.query_by_label("Detail").is_some());
        h.state_mut().1.layer_filter = "head".into();
        h.run_steps(3);
        h.get_by_label("2 outputs").click();
        h.run_steps(3);
        h.get_by_label("Detail").click();
        h.run_steps(3);
        assert_eq!(selected_node(&h.state().0), Some(detail));
        assert!(h.state().1.layer_filter.is_empty());
    }

    #[test]
    fn arrange_is_tidy_and_uncrossed() {
        let mut s = Session::new_scene();
        s.add_layer();
        s.add_layer();
        let mut state = NodeViewState::default();
        arrange(&mut s, &mut state);
        assert!(overlapping(&s).is_empty(), "{:?}", overlapping(&s));
        let defaults = default_positions(&s);
        let at = |id| node_position(&s, id, &defaults);
        for layer in &s.doc.layers {
            assert!(
                (at(layer.peg).x - at(layer.node).x).abs() < 1.0,
                "peg straight above its drawing"
            );
        }
        // No two links between the same pair of rows cross.
        let links = s.doc.graph.links().to_vec();
        for a in &links {
            for b in &links {
                let (a0, a1, b0, b1) = (at(a.from), at(a.to), at(b.from), at(b.to));
                if (a0.y - b0.y).abs() < 1.0
                    && (a1.y - b1.y).abs() < 1.0
                    && a.from != b.from
                    && a.to != b.to
                {
                    assert!(
                        (a0.x - b0.x) * (a1.x - b1.x) >= 0.0,
                        "cables cross: {a:?} {b:?}"
                    );
                }
            }
        }
    }

    /// A node added where another sits moves clear of it.
    #[test]
    fn added_nodes_make_room() {
        let mut s = Session::new_scene();
        let peg = s.doc.layers[0].peg;
        let p = node_position(&s, peg, &default_positions(&s));
        add_node(&mut s, NodeKind::Composite, [p.x, p.y]);
        assert!(overlapping(&s).is_empty(), "{:?}", overlapping(&s));
    }

    #[test]
    fn adding_either_rig_node_starts_a_pair_and_adding_bone_extends_it() {
        for kind in [
            NodeKind::Skeleton(Default::default()),
            NodeKind::Bone(Default::default()),
        ] {
            let mut s = Session::new_scene();
            let root = s.doc.graph.next_id();
            add_node(&mut s, kind, [0.0, 40.0]);
            let upper = s.selected_node.unwrap();
            assert!(matches!(
                s.doc.graph.node(root).unwrap().kind,
                NodeKind::Skeleton(_)
            ));
            assert_eq!(s.doc.graph.input(upper, 0), Some(root));
            assert!(overlapping(&s).is_empty());
            add_node(&mut s, NodeKind::Bone(Default::default()), [0.0, 40.0]);
            let lower = s.selected_node.unwrap();
            assert_eq!(s.doc.graph.input(lower, 0), Some(upper));
            assert_eq!(smart_joint_label(&s, lower), Some("Make smart joint"));
            toggle_smart_joint(&mut s, lower);
            assert_eq!(smart_joint_label(&s, lower), Some("Remove smart joint"));
            s.frame = 4;
            set_selected_key(&mut s, false);
            assert!(s.doc.graph.bone(lower).unwrap().has_key(4));
            set_selected_key(&mut s, true);
            assert!(!s.doc.graph.bone(lower).unwrap().has_key(4));
            s.undo();
            s.undo();
            s.undo();
            assert_eq!(smart_joint_label(&s, lower), Some("Make smart joint"));
            s.undo();
            assert!(s.doc.graph.node(lower).is_none());
            s.undo();
            assert!(s.doc.graph.node(upper).is_none() && s.doc.graph.node(root).is_none());
        }
    }

    #[test]
    fn connecting_keeps_connections_where_it_can() {
        let mut s = Session::new_scene();
        s.add_layer();
        let comp = s.doc.composite;
        let from = |s: &Session, port| s.doc.graph.input(comp, port);
        // Two sources wired into the Composite's first two ports.
        let (a, b) = (s.doc.layers[0].node, s.doc.layers[1].node);
        let ports: Vec<Input> = (0..6).map(|p| (comp, p)).collect();
        for &(_, p) in &ports {
            edit_link(&mut s, None, (comp, p), None);
        }
        edit_link(&mut s, Some(a), (comp, 0), None);
        edit_link(&mut s, Some(b), (comp, 1), None);
        assert_eq!((from(&s, 0), from(&s, 1)), (Some(a), Some(b)));
        // Move a's cable onto b's input: they swap.
        connect_smart(&mut s, a, (comp, 1), Some((comp, 0)), &ports);
        assert_eq!((from(&s, 0), from(&s, 1)), (Some(b), Some(a)));
        s.undo();
        assert_eq!((from(&s, 0), from(&s, 1)), (Some(a), Some(b)));
        // Free b, then connect it again onto a's (used) input: it takes a
        // free port and a stays connected.
        edit_link(&mut s, None, (comp, 1), None);
        connect_smart(&mut s, b, (comp, 0), None, &ports);
        assert_eq!(from(&s, 0), Some(a), "a kept its connection");
        assert!(ports.iter().any(|&(_, p)| p != 0 && from(&s, p) == Some(b)));
    }

    #[test]
    fn drawing_conversion_is_reversible_and_ignores_other_nodes() {
        let mut s = Session::new_scene();
        let layer = s.doc.layers[0];
        assert_eq!(drawing_conversion_label(&s, layer.peg), None);
        convert_drawing(&mut s, layer.peg);
        assert_eq!(
            drawing_conversion_label(&s, layer.node),
            Some("Convert to Mask Drawing")
        );

        convert_drawing(&mut s, layer.node);
        assert_eq!(
            drawing_conversion_label(&s, layer.node),
            Some("Convert to Drawing")
        );
        convert_drawing(&mut s, layer.node);
        assert!(!s.doc.graph.is_drawing_matte(layer.node));
        s.undo();
        assert!(s.doc.graph.is_drawing_matte(layer.node));
        s.undo();
        assert!(!s.doc.graph.is_drawing_matte(layer.node));
    }

    #[test]
    fn a_peg_wired_to_a_drawing_moves_it() {
        use symphony_core::stroke::{Point, Stroke, StrokeKind};
        let mut s = Session::new_scene();
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Pencil,
            art: Default::default(),
            swatch: s.swatch,
            min_width: 20.0,
            max_width: 20.0,
            points: [(-100.0, 0.0), (100.0, 0.0)]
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
        s.commit_stroke(0, s.frame, st);
        let layer = s.doc.layers[0];
        let render = |s: &Session| {
            symphony_render::render_camera(&s.doc, s.frame, 192, 108, None)
                .unwrap()
                .data()
                .to_vec()
        };
        let before = render(&s);
        // A new peg, wired into the drawing's transform input, moved right.
        add_node(&mut s, NodeKind::Peg(Default::default()), [0.0, 0.0]);
        let peg = s.doc.graph.nodes().map(|(id, _)| id).max().unwrap();
        edit_link(&mut s, Some(peg), (layer.node, 0), None);
        eprintln!("links {:?}", s.doc.graph.links());
        let mut node = s.doc.graph.node(peg).unwrap().clone();
        if let NodeKind::Peg(p) = &mut node.kind {
            p.x = symphony_core::anim::Value::Constant(300.0);
        }
        let old = s.doc.graph.node(peg).unwrap().clone();
        s.history.apply(
            &mut s.doc,
            "Move peg",
            vec![Edit::SetNodeProperties {
                id: peg,
                before: old,
                after: node,
            }],
        );
        eprintln!(
            "world {:?}",
            s.doc.graph.world_transform(layer.node, s.frame)
        );
        assert!(render(&s) != before, "the peg moves the drawing");
    }

    /// A Bounce peg from the library bakes to keys in one undo step.
    #[test]
    fn a_motion_peg_bakes_to_keys_and_undoes() {
        let mut s = Session::new_scene();
        let bounce = motion_pegs().nth(2).expect("Bounce");
        assert_eq!(kind_label(&bounce), "Bounce");
        let id = s.doc.graph.add("Bounce", bounce);
        let moving = |s: &Session| match &s.doc.graph.node(id).unwrap().kind {
            NodeKind::Peg(p) => p.moves_by_itself(),
            _ => unreachable!(),
        };
        assert!(bake_motions(&mut s, id));
        assert!(!moving(&s));
        assert!(s.doc.graph.has_key(id, s.length()));
        s.history.undo(&mut s.doc);
        assert!(moving(&s));
    }

    #[test]
    fn node_colours_are_per_type_and_stable() {
        let all: Vec<NodeKind> = addable_nodes()
            .chain([
                NodeKind::Display,
                NodeKind::Drawing {
                    column: symphony_core::id::Id(1),
                },
            ])
            .collect();
        // The same type always has the same colour...
        assert_eq!(
            kind_colour(&NodeKind::Peg(Default::default())),
            kind_colour(&NodeKind::Peg(Default::default()))
        );
        // ...and every type we have is distinct.
        let mut seen: Vec<egui::Color32> = all.iter().map(kind_colour).collect();
        seen.sort_by_key(|c| c.to_array());
        seen.dedup();
        assert_eq!(seen.len(), all.len());
    }

    #[test]
    fn pulling_a_node_out_of_a_chain_closes_the_chain() {
        let s = Session::new_scene();
        let mut g = s.doc.graph.clone();
        // Drawing -> Blur -> whatever the drawing fed.
        let layer = s.doc.layers[0];
        let old = *g.links().iter().find(|l| l.from == layer.node).unwrap();
        let blur = g.add(
            "Blur",
            NodeKind::Effect(Effect::Blur {
                radius: 4.0,
                mode: BlurMode::Box,
            }),
        );
        g.disconnect_inputs(old.to);
        g.connect(layer.node, blur, 0);
        g.connect(blur, old.to, old.port);
        let after = detached_links(&g, blur);
        assert!(after.iter().all(|l| l.from != blur && l.to != blur));
        assert!(
            after.contains(&Link {
                from: layer.node,
                ..old
            }),
            "the drawing feeds where the blur fed: {after:?}"
        );
        // A drawing node doesn't pass its peg input through as an image,
        // so pulling one out doesn't wire its peg into a composite.
        let healed = detached_links(&g, layer.node);
        assert!(!healed.iter().any(|l| l.from == layer.peg && l.to == blur));
    }

    #[test]
    fn drawing_thumbnails_show_the_artwork() {
        use symphony_core::stroke::{Point, Stroke, StrokeKind};
        let mut s = Session::new_scene();
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Pencil,
            art: Default::default(),
            swatch: s.swatch,
            min_width: 6.0,
            max_width: 6.0,
            points: [(-50.0, -20.0), (40.0, 30.0)]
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
        s.commit_stroke(0, s.frame, st);
        let layer = s.doc.layers[0];
        let column = s.doc.xsheet.column(layer.column).unwrap();
        let drawing = column.get(s.frame).expect("demo drawing");
        let pix = symphony_render::render_drawing_thumbnail(
            &s.doc,
            layer.node,
            layer.column,
            drawing,
            s.frame,
            96,
        )
        .expect("a thumbnail");
        assert!(pix.data().chunks(4).filter(|p| p[3] > 0).count() > 50);
    }
    use egui_kittest::Harness;

    #[test]
    fn library_finds_combine_by_legacy_name_in_narrow_dock() {
        use egui_kittest::kittest::Queryable;
        let state = NodeViewState {
            library_search: "composite".into(),
            ..Default::default()
        };
        let mut h = Harness::builder()
            .with_size(Vec2::new(205., 500.))
            .build_ui_state(
                |ui, (s, state)| library(ui, s, state),
                (Session::new_scene(), state),
            );
        h.run_steps(3);
        assert!(h.get_by_label("Add Combine").rect().right() <= 205.);
    }

    #[test]
    fn inspector_toggles_keyframes_in_place() {
        use egui_kittest::kittest::Queryable;
        let mut s = Session::new_scene();
        s.select_graph_node(s.doc.layers[0].node, true);
        let mut h = Harness::builder()
            .with_size(Vec2::new(205., 420.))
            .build_ui_state(
                |ui, (s, state)| inspector(ui, s, state),
                (s, NodeViewState::default()),
            );
        h.run_steps(3);
        let key = h.get_by_label("Set keyframe at frame 1");
        let pos = key.rect().center();
        key.click();
        h.run_steps(3);
        let delete = h.get_by_label("Delete keyframe at frame 1");
        assert_eq!(pos, delete.rect().center());
        delete.click();
        h.run_steps(3);
        assert!(!selected_has_key(&h.state().0));
    }

    #[test]
    fn layers_view_folds_effects_under_their_drawing() {
        use egui_kittest::kittest::Queryable;
        let mut session = Session::new_scene();
        let drawing = session.doc.layers[0].node;
        let blur = session.doc.graph.add(
            "Layer blur",
            NodeKind::Effect(Effect::Blur {
                radius: 8.0,
                mode: BlurMode::default(),
            }),
        );
        session.doc.graph.connect(drawing, blur, 0);
        let mut harness = Harness::builder()
            .with_size(Vec2::new(700.0, 600.0))
            .build_ui_state(
                |ui, (session, state)| layer_stack(ui, session, state),
                (session, NodeViewState::default()),
            );
        harness.run_steps(2);
        assert!(harness.query_by_label("Layer blur").is_none());
        harness.get_by_label("Expand branch").click();
        harness.run_steps(2);
        assert!(harness.query_by_label("Layer blur").is_some());
    }

    #[test]
    fn layers_view_preserves_positions_and_deletes_only_the_visible_selection() {
        use egui_kittest::kittest::Queryable;
        let mut session = Session::new_scene();
        session.add_layer();
        let first = session.layer_name(0).to_owned();
        let second = session.layer_name(1).to_owned();
        let loose = session.doc.graph.add(
            "Loose blur",
            NodeKind::Effect(Effect::Blur {
                radius: 8.,
                mode: BlurMode::default(),
            }),
        );
        let mut h = Harness::builder()
            .with_size(Vec2::new(330., 650.))
            .build_ui_state(
                |ui, (s, state)| layer_stack(ui, s, state),
                (session, NodeViewState::default()),
            );
        h.run_steps(3);
        let pos = h.get_by_label(&second).rect();
        h.get_by_label(&first).click();
        h.run_steps(3);
        assert_eq!(pos, h.get_by_label(&second).rect());
        h.get_by_label("Loose blur").click();
        h.run_steps(3);
        assert_eq!(pos, h.get_by_label(&second).rect());
        h.state_mut().1.layer_filter = "Camera".into();
        h.run_steps(3);
        h.get_by_label("Delete selected node").click();
        h.run_steps(3);
        assert!(h.state().0.doc.graph.node(loose).is_some());
        h.state_mut().1.layer_filter.clear();
        h.run_steps(3);
        h.get_by_label("Delete selected node").click();
        h.run_steps(3);
        assert!(h.state().0.doc.graph.node(loose).is_none());
        assert_eq!(h.state().0.layer_count(), 2);
        h.state_mut().0.undo();
        assert!(h.state().0.doc.graph.node(loose).is_some());
    }

    #[test]
    fn layers_view_can_select_unconnected_graph_nodes() {
        use egui_kittest::kittest::Queryable;
        let mut session = Session::new_scene();
        let loose = session.doc.graph.add(
            "Unconnected blur",
            NodeKind::Effect(Effect::Blur {
                radius: 8.0,
                mode: BlurMode::default(),
            }),
        );
        let mut harness = Harness::builder()
            .with_size(Vec2::new(700.0, 600.0))
            .build_ui_state(
                |ui, (session, state)| layer_stack(ui, session, state),
                (session, NodeViewState::default()),
            );
        harness.run_steps(2);
        assert!(harness.query_by_label("Combine").is_some());
        harness.state_mut().1.layer_filter = "blur".into();
        harness.run_steps(2);
        assert!(harness.query_by_label("Combine").is_none());
        harness.get_by_label("Unconnected blur").click();
        harness.run_steps(2);
        assert_eq!(harness.state().0.selected_node, Some(loose));
        assert!(harness.state().1.selection.contains(&loose));
    }

    #[test]
    fn compact_node_view_frames_the_camera_once() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(680., 290.))
            .build_ui_state(
                |ui, (s, state)| canvas(ui, s, state, None),
                (Session::new_scene(), NodeViewState::default()),
            );
        h.run_steps(3);
        let zoom = h.state().1.zoom.unwrap();
        assert!((0.65..1.).contains(&zoom));
        let pan = h.state().1.pan;
        h.set_size(Vec2::new(820., 560.)).run_steps(2);
        assert_eq!(h.state().1.zoom, Some(zoom));
        assert_eq!(h.state().1.pan, pan);
    }

    #[test]
    fn wheel_zoom_anchors_the_pointer_and_resize_keeps_the_graph_origin() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (session, state)| canvas(ui, session, state, None),
                (Session::new_scene(), NodeViewState::default()),
            );
        harness.run_steps(2);
        let anchor = harness.state().1.anchor_x.unwrap();
        let pointer = Pos2::new(320.0, 195.0);
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pointer));
        harness.run_steps(1);
        harness.input_mut().events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, 80.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(1);
        let state = &harness.state().1;
        let zoom = state.zoom.unwrap();
        assert!(zoom > 1.0, "scrolling up zooms in");
        // The zoom transform interpolates between the original origin and pointer.
        assert!(state.pan.x > 0.0 && state.pan.y < 0.0);
        let pan = state.pan;
        harness.set_size(Vec2::new(1000.0, 630.0));
        harness.input_mut().events.push(egui::Event::PointerGone);
        harness.run_steps(2);
        let state = &harness.state().1;
        assert_eq!(state.anchor_x, Some(anchor));
        assert_eq!(state.pan, pan);
        assert_eq!(state.zoom, Some(zoom));
    }

    fn pointer_gesture<S>(
        harness: &mut Harness<'_, S>,
        positions: [Pos2; 3],
        modifiers: egui::Modifiers,
        button: egui::PointerButton,
    ) {
        for (pos, pressed) in positions.into_iter().zip([Some(true), None, Some(false)]) {
            harness.input_mut().events.extend([
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::PointerMoved(pos),
            ]);
            if let Some(pressed) = pressed {
                harness.input_mut().events.push(egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                });
            }
            harness.run_steps(1);
        }
    }

    #[test]
    fn empty_drag_selects_cards_and_space_drag_pans_over_them() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (s, state, origin)| {
                    *origin = ui.available_rect_before_wrap().center_top();
                    canvas(ui, s, state, None);
                },
                (Session::new_scene(), NodeViewState::default(), Pos2::ZERO),
            );
        harness.run_steps(2);
        let (s, _, origin) = harness.state();
        let layer = s.doc.layers[0];
        let at = *origin + node_position(s, layer.node, &default_positions(s));
        let start = at - Vec2::new(120.0, 30.0);
        let end = at + Vec2::new(100.0, 20.0);
        pointer_gesture(
            &mut harness,
            [start, end, end],
            egui::Modifiers::NONE,
            egui::PointerButton::Primary,
        );
        assert_eq!(harness.state().1.selection, BTreeSet::from([layer.node]));
        assert_eq!(harness.state().1.pan, Vec2::ZERO);

        harness.input_mut().events.push(egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let end = at + Vec2::new(45.0, 30.0);
        pointer_gesture(
            &mut harness,
            [at, end, end],
            egui::Modifiers::NONE,
            egui::PointerButton::Primary,
        );
        assert_eq!(harness.state().1.pan, end - at);
        assert_eq!(harness.state().1.selection, BTreeSet::from([layer.node]));
        harness.input_mut().events.push(egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let middle_end = end + Vec2::new(30.0, 24.0);
        pointer_gesture(
            &mut harness,
            [end, middle_end, middle_end],
            egui::Modifiers::NONE,
            egui::PointerButton::Middle,
        );
        assert_eq!(harness.state().1.pan, middle_end - at);
        assert_eq!(harness.state().1.selection, BTreeSet::from([layer.node]));
    }

    #[test]
    fn cable_drag_disconnects_and_close_card_drag_does_not_marquee() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (s, state, origin)| {
                    *origin = ui.available_rect_before_wrap().center_top();
                    canvas(ui, s, state, None);
                },
                (Session::new_scene(), NodeViewState::default(), Pos2::ZERO),
            );
        harness.run_steps(2);
        let (s, state, origin) = harness.state();
        let selection = state.selection.clone();
        let layer = s.doc.layers[0];
        let centre = *origin + node_position(s, layer.node, &default_positions(s));
        let near_card = centre - Vec2::new(W * 0.5 + 6.0, 0.0);
        let over_node = centre + Vec2::new(W, H);
        pointer_gesture(
            &mut harness,
            [near_card, over_node, over_node],
            egui::Modifiers::NONE,
            egui::PointerButton::Primary,
        );
        assert_eq!(harness.state().1.selection, selection);
        let (_, state, _) = harness.state();
        let (wire, from, to) = *state
            .drawn_links
            .iter()
            .find(|(link, ..)| link.from == layer.peg)
            .unwrap();
        let start = from.lerp(to, 0.5);
        let free = to + Vec2::new(29.0, -4.0);
        pointer_gesture(
            &mut harness,
            [start, free, free],
            egui::Modifiers::NONE,
            egui::PointerButton::Primary,
        );
        let (s, _, _) = harness.state();
        assert_eq!(s.doc.graph.input(wire.to, wire.port), None);
    }

    #[test]
    fn loose_cable_retracts_without_creating_a_link() {
        for animated in [true, false] {
            let mut harness = Harness::builder()
                .with_size(Vec2::new(760.0, 560.0))
                .build_ui_state(
                    |ui, (s, state)| canvas(ui, s, state, None),
                    (Session::new_scene(), NodeViewState::default()),
                );
            theme::set_motion(&harness.ctx, animated);
            harness.run_steps(2);
            let (s, state) = harness.state();
            let before = s.doc.graph.links().to_vec();
            let source = s.doc.layers[0].peg;
            let from = state
                .drawn_links
                .iter()
                .find(|(link, ..)| link.from == source)
                .unwrap()
                .1;
            let away = from + Vec2::new(190.0, 35.0);
            pointer_gesture(
                &mut harness,
                [from, away, away],
                egui::Modifiers::NONE,
                egui::PointerButton::Primary,
            );
            let (s, state) = harness.state();
            assert_eq!(s.doc.graph.links(), before);
            assert_eq!(state.link_anims.iter().any(|animation| {
                animation.link.is_none()
                    && matches!(animation.motion, CableMotion::Retract { source: id, .. } if id == source)
            }), animated);
        }
    }

    #[test]
    fn option_click_cuts_one_wire_and_option_drag_detaches_a_node() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (s, state, origin)| {
                    *origin = ui.available_rect_before_wrap().center_top();
                    canvas(ui, s, state, None);
                },
                (Session::new_scene(), NodeViewState::default(), Pos2::ZERO),
            );
        harness.run_steps(2);
        let origin = harness.state().2;
        let layer = harness.state().0.doc.layers[0];
        let cable = origin + Vec2::Y * 82.0;
        pointer_gesture(
            &mut harness,
            [cable; 3],
            egui::Modifiers::ALT,
            egui::PointerButton::Primary,
        );
        assert_eq!(harness.state().0.doc.graph.input(layer.node, 0), None);
        harness.state_mut().0.undo();
        assert_eq!(
            harness.state().0.doc.graph.input(layer.node, 0),
            Some(layer.peg)
        );

        let from = origin + Vec2::Y * 120.0;
        let away = from + Vec2::X * 180.0;
        pointer_gesture(
            &mut harness,
            [from, away, away],
            egui::Modifiers::ALT,
            egui::PointerButton::Primary,
        );
        let s = &harness.state().0;
        assert_eq!(s.doc.graph.input(layer.node, 0), None);
        assert_eq!(s.doc.graph.input(s.doc.composite, 0), None);
    }

    #[test]
    fn shift_click_selects_both_nodes_and_drag_moves_the_group() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (s, state, origin)| {
                    *origin = ui.available_rect_before_wrap().center_top();
                    canvas(ui, s, state, None);
                },
                (Session::new_scene(), NodeViewState::default(), Pos2::ZERO),
            );
        harness.run_steps(2);
        let origin = harness.state().2;
        let layer = harness.state().0.doc.layers[0];
        let peg = origin + Vec2::Y * 43.0;
        let drawing = origin + Vec2::Y * 120.0;
        pointer_gesture(
            &mut harness,
            [peg; 3],
            egui::Modifiers::NONE,
            egui::PointerButton::Primary,
        );
        pointer_gesture(
            &mut harness,
            [drawing; 3],
            egui::Modifiers::SHIFT,
            egui::PointerButton::Primary,
        );
        assert_eq!(
            harness.state().1.selection,
            BTreeSet::from([layer.peg, layer.node])
        );
        assert_eq!(harness.state().0.selected_node, Some(layer.node));
        let end = drawing + Vec2::new(50.0, 10.0);
        pointer_gesture(
            &mut harness,
            [drawing, end, end],
            egui::Modifiers::NONE,
            egui::PointerButton::Primary,
        );
        assert_eq!(
            harness.state().0.doc.node_positions[&layer.node],
            [50.0, 130.0]
        );
        assert_eq!(
            harness.state().0.doc.node_positions[&layer.peg],
            [50.0, 53.0]
        );
    }

    #[test]
    fn alt_drag_inserts_a_peg_into_a_cable_in_one_undo_step() {
        let mut session = Session::new_scene();
        let layer = session.doc.layers[0];
        let start = [160.0, 82.0];
        let inserted = session.doc.graph.next_id();
        add_node(&mut session, NodeKind::Peg(Default::default()), start);
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (session, state, origin)| {
                    *origin = ui.available_rect_before_wrap().center_top();
                    canvas(ui, session, state, None);
                },
                (session, NodeViewState::default(), Pos2::ZERO),
            );
        harness.run_steps(2);
        let origin = harness.state().2;
        let from = origin + Vec2::new(start[0], start[1]);
        let to = origin + Vec2::new(0.0, 82.0);
        let alt = egui::Modifiers::ALT;
        for (pos, pressed) in [(from, Some(true)), (to, None), (to, Some(false))] {
            harness.input_mut().events.extend([
                egui::Event::ModifiersChanged(alt),
                egui::Event::PointerMoved(pos),
            ]);
            if let Some(pressed) = pressed {
                harness.input_mut().events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: alt,
                });
            }
            harness.run_steps(1);
        }
        let s = &mut harness.state_mut().0;
        assert_eq!(s.doc.graph.input(inserted, 0), Some(layer.peg));
        assert_eq!(s.doc.graph.input(layer.node, 0), Some(inserted));
        s.undo();
        assert_eq!(s.doc.graph.input(inserted, 0), None);
        assert_eq!(s.doc.graph.input(layer.node, 0), Some(layer.peg));
        assert_eq!(s.doc.node_positions[&inserted], start);
    }

    #[test]
    fn shift_drag_aligns_connected_ports_without_changing_wiring() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (session, state, origin)| {
                    *origin = ui.available_rect_before_wrap().center_top();
                    canvas(ui, session, state, None);
                },
                (Session::new_scene(), NodeViewState::default(), Pos2::ZERO),
            );
        harness.run_steps(2);
        let (s, _, origin) = harness.state();
        let layer = s.doc.layers[0];
        let start = *origin + Vec2::new(0.0, 43.0);
        let end = *origin + Vec2::new(14.0, 58.0);
        let shift = egui::Modifiers::SHIFT;
        for (pos, pressed) in [(start, Some(true)), (end, None), (end, Some(false))] {
            harness
                .input_mut()
                .events
                .push(egui::Event::ModifiersChanged(shift));
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = pressed {
                harness.input_mut().events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: shift,
                });
            }
            harness.run_steps(1);
        }
        let s = &harness.state().0;
        assert_eq!(s.doc.node_positions[&layer.peg], [0.0, 58.0]);
        assert_eq!(s.doc.graph.input(layer.node, 0), Some(layer.peg));
    }

    #[test]
    fn arranging_follows_wires_and_undo_restores_positions() {
        let mut s = Session::new_scene();
        let mut state = NodeViewState::default();
        let layer = s.doc.layers[0];
        s.doc.node_positions.insert(layer.peg, [200.0, 120.0]);
        arrange(&mut s, &mut state);
        assert!(s
            .doc
            .graph
            .links()
            .iter()
            .all(|link| s.doc.node_positions[&link.from][1] < s.doc.node_positions[&link.to][1]));
        assert!(state.fit_next.is_some());
        s.undo();
        assert_eq!(s.doc.node_positions[&layer.peg], [200.0, 120.0]);
        assert!(!s.doc.node_positions.contains_key(&layer.node));
    }

    #[test]
    fn camera_pan_and_peg_depth_can_be_keyed_and_retimed() {
        let mut s = Session::new_scene();
        let camera = s.doc.display;
        let layer = s.doc.layers[0];
        let mut draft = PropertyDraft::new(&s, camera).unwrap();
        apply_properties(&mut s, &mut draft, true, false);
        s.frame = 11;
        draft = PropertyDraft::new(&s, camera).unwrap();
        let motion = draft.motion.as_mut().unwrap();
        motion.x.set_key(11, 100.0);
        motion.dolly.set_key(11, 200.0);
        apply_properties(&mut s, &mut draft, true, false);

        s.frame = 1;
        let mut draft = PropertyDraft::new(&s, layer.peg).unwrap();
        apply_properties(&mut s, &mut draft, true, false);
        s.frame = 11;
        draft = PropertyDraft::new(&s, layer.peg).unwrap();
        let NodeKind::Peg(peg) = &mut draft.node.kind else {
            unreachable!()
        };
        peg.z.set_key(11, 300.0);
        apply_properties(&mut s, &mut draft, true, false);

        assert_eq!(s.doc.camera_motion.at(6), [50.0, 0.0, 100.0]);
        assert_eq!(s.doc.graph.world_pose(layer.node, 6).unwrap().depth, 150.0);
        assert_eq!(s.doc.graph.world_pose(layer.node, 11).unwrap().depth, 300.0);
        s.frame = 5;
        s.insert_inbetweens(2);
        assert!(s.doc.camera_motion.dolly.has_key(13));
        assert!(s.doc.graph.has_key(layer.peg, 13));
        assert_eq!(s.doc.camera_motion.at(13), [100.0, 0.0, 200.0]);
    }

    #[test]
    fn effect_keys_interpolate_and_are_undoable() {
        let mut s = Session::new_scene();
        add_node(
            &mut s,
            NodeKind::Effect(Effect::Opacity { amount: 0.0 }),
            [0.0, 80.0],
        );
        let effect = s.selected_node.unwrap();
        s.doc.graph.connect(s.doc.composite, effect, 0);
        s.doc.graph.connect(effect, s.doc.display, 0);
        let mut draft = PropertyDraft::new(&s, effect).unwrap();
        apply_properties(&mut s, &mut draft, true, false);
        s.frame = 11;
        draft = PropertyDraft::new(&s, effect).unwrap();
        draft.node.kind = NodeKind::Effect(Effect::Opacity { amount: 1.0 });
        apply_properties(&mut s, &mut draft, true, false);

        let amount_at = |s: &Session| {
            s.doc
                .graph
                .render_commands(s.doc.display, &s.doc.xsheet, 6)
                .unwrap()
                .into_iter()
                .find_map(|command| match command {
                    symphony_core::graph::RenderCommand::EndEffect(Effect::Opacity { amount }) => {
                        Some(amount)
                    }
                    _ => None,
                })
        };
        assert_eq!(amount_at(&s), Some(0.5));
        s.undo();
        assert_eq!(amount_at(&s), Some(0.0));
    }

    #[test]
    fn camera_opens_properties_on_double_click_and_search_adds_a_node() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (session, state, origin)| {
                    *origin = ui.available_rect_before_wrap().center_top();
                    canvas(ui, session, state, None);
                },
                (Session::new_scene(), NodeViewState::default(), Pos2::ZERO),
            );
        harness.run_steps(2);
        let (session, _, origin) = harness.state();
        let camera = session.doc.display;
        let pos = *origin + Vec2::Y * 291.0;
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
        harness.run_steps(1);
        for (i, pressed) in [true, false, true, false].into_iter().enumerate() {
            harness.input_mut().time = Some(1.0 + i as f64 * 0.03);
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
            if i == 1 {
                assert_eq!(harness.state().0.selected_node, Some(camera));
            }
        }
        let (session, state, _) = harness.state_mut();
        let draft = state.properties.as_ref().unwrap();
        assert_eq!(draft.id, camera);
        assert_eq!(draft.node.name, "Camera");

        add_from_search(session, state, NodeKind::Gradient(Default::default()));
        let added = session.selected_node.unwrap();
        assert!(matches!(
            session.doc.graph.node(added).unwrap().kind,
            NodeKind::Gradient(_)
        ));
        session.undo();
        assert!(session.doc.graph.node(added).is_none());
    }

    #[test]
    fn drag_nodes_and_rewire_inputs_with_undo() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(
                |ui, (session, state, origin, add)| {
                    *origin = ui.available_rect_before_wrap().center_top();
                    canvas(ui, session, state, add.take());
                },
                (
                    Session::new_scene(),
                    NodeViewState::default(),
                    Pos2::ZERO,
                    None::<NodeKind>,
                ),
            );
        h.run_steps(2);
        let (session, _, origin, _) = h.state();
        let (peg, drawing) = (session.doc.layers[0].peg, session.doc.layers[0].node);
        let (composite, display) = (session.doc.composite, session.doc.display);
        let point = |x, y| *origin + Vec2::new(x, y);
        let peg_center = point(0.0, 43.0);
        let moved_peg = point(-110.0, 58.0);
        let peg_output = moved_peg + Vec2::Y * (H / 2.0);
        let drawing_input = point(0.0, 120.0 - H / 2.0);
        let composite_output = point(0.0, 209.0 + H / 2.0);
        let display_input = point(0.0, 291.0 - H / 2.0);
        let blank = point(190.0, 110.0);
        let drag = |h: &mut Harness<'_, _>, from, to| {
            for (pos, pressed) in [(from, Some(true)), (to, None), (to, Some(false))] {
                h.input_mut().events.push(egui::Event::PointerMoved(pos));
                if let Some(pressed) = pressed {
                    h.input_mut().events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                h.run_steps(1);
            }
        };

        drag(&mut h, peg_center, moved_peg);
        assert_eq!(h.state().0.doc.node_positions[&peg], [-110.0, 58.0]);
        drag(&mut h, drawing_input, blank);
        assert_eq!(h.state().0.doc.graph.input(drawing, 0), None);
        drag(&mut h, peg_output, drawing_input);
        assert_eq!(h.state().0.doc.graph.input(drawing, 0), Some(peg));

        h.state_mut().3 = Some(NodeKind::Composite);
        let extra = h.state().0.doc.graph.next_id();
        h.run_steps(2);
        let [x, y] = h.state().0.doc.node_positions[&extra];
        let extra_output = blank + Vec2::new(x - 190.0, y - 110.0 + H / 2.0);
        drag(&mut h, extra_output, display_input);
        assert_eq!(h.state().0.doc.graph.input(display, 0), Some(extra));
        drag(&mut h, composite_output, display_input);
        assert_eq!(h.state().0.doc.graph.input(display, 0), Some(composite));

        let session = &mut h.state_mut().0;
        session.history.undo(&mut session.doc);
        assert_eq!(session.doc.graph.input(display, 0), Some(extra));
        session.history.redo(&mut session.doc);
        assert_eq!(session.doc.graph.input(display, 0), Some(composite));

        let extra_input = extra_output - Vec2::Y * H;
        drag(&mut h, display_input, extra_input);
        let session = &mut h.state_mut().0;
        assert_eq!(session.doc.graph.input(display, 0), None);
        assert_eq!(session.doc.graph.input(extra, 0), Some(composite));
        session.history.undo(&mut session.doc);
        assert_eq!(session.doc.graph.input(display, 0), Some(composite));
        assert_eq!(session.doc.graph.input(extra, 0), None);
    }

    /// The Ball layer's peg and drawing, grouped at the top.
    fn grouped_ball() -> (Session, NodeViewState, GroupId) {
        let mut s = Session::showcase_ball();
        let mut state = NodeViewState::default();
        let layer = s.doc.layers[0];
        state.selection = BTreeSet::from([layer.peg, layer.node]);
        group_selection(&mut s, &mut state);
        let g = *state.group_selection.iter().next().expect("a new group");
        (s, state, g)
    }

    #[test]
    fn grouping_folds_nodes_into_a_card_and_keeps_the_picture() {
        let render = |s: &Session| {
            symphony_render::render_camera(&s.doc, 1, 192, 108, None)
                .unwrap()
                .data()
                .to_vec()
        };
        let mut s = Session::showcase_ball();
        let before = render(&s);
        let layer = s.doc.layers[0];
        let mut state = NodeViewState {
            selection: BTreeSet::from([layer.peg, layer.node]),
            ..Default::default()
        };
        group_selection(&mut s, &mut state);
        let g = *state.group_selection.iter().next().expect("a new group");
        assert_eq!(s.doc.node_groups.place(layer.node, None), Place::In(g));
        assert_eq!(s.doc.node_groups.place(layer.peg, None), Place::In(g));
        assert!(before == render(&s), "grouping changes only the Node view");
        s.undo();
        assert!(s.doc.node_groups.is_empty(), "one undo step");
    }

    #[test]
    fn a_group_card_has_its_open_ends_as_ports() {
        let (s, _, g) = grouped_ball();
        let layer = s.doc.layers[0];
        let (ins, outs) = group_ports(&s.doc.graph, &s.doc.node_groups, g, false);
        // The peg's empty input, not the drawing's (the peg feeds it).
        assert_eq!(ins, vec![(layer.peg, 0)]);
        // The drawing feeds the composite outside; the peg stays inside.
        assert_eq!(outs, vec![layer.node]);
    }

    #[test]
    fn entering_and_leaving_a_group() {
        let (s, mut state, g) = grouped_ball();
        enter_group(&s, &mut state, g);
        assert_eq!(state.group, Some(g));
        assert!(state.fit_next.is_some());
        exit_group(&s, &mut state);
        assert_eq!(state.group, None);
        assert_eq!(state.group_selection, BTreeSet::from([g]));
    }

    #[test]
    fn ungrouping_brings_the_nodes_back() {
        let (mut s, mut state, g) = grouped_ball();
        let layer = s.doc.layers[0];
        state.group_selection = BTreeSet::from([g]);
        ungroup_selected(&mut s, &mut state);
        assert_eq!(s.doc.node_groups.place(layer.node, None), Place::Here);
    }

    #[test]
    fn picking_a_grouped_layer_elsewhere_opens_its_group() {
        let (s, state, g) = grouped_ball();
        let node = s.doc.layers[0].node;
        let mut harness = Harness::builder()
            .with_size(Vec2::new(760.0, 560.0))
            .build_ui_state(|ui, (s, state)| canvas(ui, s, state, None), (s, state));
        harness.run_steps(2);
        assert_eq!(harness.state().1.group, None, "the card shows at the top");
        harness.state_mut().0.select_graph_node(node, true);
        harness.run_steps(2);
        assert_eq!(harness.state().1.group, Some(g));
        // Inside, the drawing is a card of its own; the composite it feeds
        // is a stub, so its cable still shows.
        let (s, state) = harness.state();
        assert!(state.selection.contains(&node) || s.selected_node == Some(node));
    }

    #[test]
    fn arrange_moves_only_the_level_being_looked_at() {
        let (mut s, mut state, g) = grouped_ball();
        let inside = s.doc.layers[0].node;
        let outside = s.doc.composite;
        let at = |s: &Session, id| s.doc.node_positions.get(&id).copied();
        let before = at(&s, inside);
        arrange(&mut s, &mut state);
        assert_eq!(at(&s, inside), before, "the group's node stays put");
        enter_group(&s, &mut state, g);
        let before = at(&s, outside);
        arrange(&mut s, &mut state);
        assert_eq!(at(&s, outside), before, "the outside stays put");
    }
}
