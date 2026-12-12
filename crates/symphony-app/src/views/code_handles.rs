//! A code node's handles in the Camera view: each `@point` setting of the
//! selected code node is a point you drag on the picture, with the Select
//! or Transform tool. Like a Mesh Warp's points, a move keys the setting
//! in Animate mode (or once it's animated), and one drag is one undo step.

use eframe::egui::{self, Pos2, Stroke};
use symphony_code::Control;
use symphony_core::graph::{CodeNode, NodeId, NodeKind};
use symphony_core::history::Edit;
use symphony_core::math::Affine;
use symphony_ui::theme;

use crate::session::{Session, Tool};

/// How near (screen points) a press must be to grab a point.
const GRAB: f32 = 10.0;

#[derive(Default)]
pub struct CodeHandles {
    /// The setting being dragged.
    dragging: Option<String>,
}

/// A point setting: its name, label and where it is (uv).
struct Handle {
    name: String,
    label: String,
    uv: [f32; 2],
    keyed: bool,
}

/// The selected code node and its point settings.
fn target(s: &Session) -> Option<(NodeId, Vec<Handle>)> {
    let id = s.selected_node?;
    let NodeKind::Code(code) = &s.doc.graph.node(id)?.kind else {
        return None;
    };
    let program = symphony_render::code::compiled(&code.source).ok()?;
    let handles: Vec<Handle> = program
        .uniforms
        .iter()
        .filter(|u| u.control == Control::Point)
        .map(|u| {
            let v = code.value_at(&u.name, s.frame).unwrap_or(u.default);
            Handle {
                name: u.name.clone(),
                label: u.label.clone().unwrap_or_else(|| u.name.clone()),
                uv: [v[0], v[1]],
                keyed: code
                    .keys
                    .get(&u.name)
                    .is_some_and(|parts| parts.iter().any(|p| p.has_key(s.frame))),
            }
        })
        .collect();
    (!handles.is_empty()).then_some((id, handles))
}

/// uv (0 to 1 across the frame, top left first) to camera space, where
/// the frame is centred.
fn uv_to_camera(s: &Session) -> Affine {
    let (w, h) = (s.doc.settings.width as f32, s.doc.settings.height as f32);
    Affine::translate(-w / 2.0, -h / 2.0).compose(Affine::scale(w, h))
}

/// Draw and drag the selected code node's points. True while they show,
/// so the tool leaves the layer alone.
pub fn ui(
    ui: &egui::Ui,
    response: &egui::Response,
    painter: &egui::Painter,
    s: &mut Session,
    state: &mut CodeHandles,
    view: Affine,
) -> bool {
    if !matches!(s.tool, Tool::Select | Tool::Transform) {
        state.dragging = None;
        return false;
    }
    let Some((id, handles)) = target(s) else {
        state.dragging = None;
        return false;
    };
    let m = view.compose(uv_to_camera(s));
    let screen = |uv: [f32; 2]| {
        let (x, y) = m.apply(uv[0], uv[1]);
        Pos2::new(x, y)
    };
    let pointer = response.hover_pos().or(response.interact_pointer_pos());
    let near = |p: Pos2| {
        handles
            .iter()
            .map(|h| (h, screen(h.uv).distance(p)))
            .filter(|(_, d)| *d <= GRAB)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(h, _)| h.name.clone())
    };
    let hover = pointer.and_then(near);
    if response.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin()).or(pointer);
        state.dragging = origin.and_then(near);
    }
    for h in &handles {
        let p = screen(h.uv);
        let active = state.dragging.as_ref() == Some(&h.name) || hover.as_ref() == Some(&h.name);
        let r = if active { 7.0 } else { 5.5 };
        // Amber marks a key on this frame, as on the Timeline.
        let fill = if h.keyed {
            theme::ACCENT_TIME
        } else {
            theme::ACCENT_SELECT
        };
        painter.circle_filled(p, r + 1.5, theme::BG_BASE);
        painter.circle_stroke(p, r, Stroke::new(2.0, fill));
        painter.circle_filled(p, 2.0, fill);
        if active {
            painter.text(
                p + egui::vec2(0.0, -r - 4.0),
                egui::Align2::CENTER_BOTTOM,
                &h.label,
                theme::dense(),
                theme::TEXT_PRIMARY,
            );
        }
    }
    if let Some(name) = state.dragging.clone() {
        if response.dragged() {
            if let (Some(p), Some(back)) = (response.interact_pointer_pos(), m.inverse()) {
                let (u, v) = back.apply(p.x, p.y);
                move_point(s, id, &name, [u, v]);
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if response.drag_stopped() {
            state.dragging = None;
            s.end_gesture();
        }
        return true;
    }
    if hover.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    // Like a Mesh Warp's: while its points show, the tool works on them,
    // not the layer's box.
    true
}

/// Set point setting `name` to `uv`, keyed in Animate mode or once it's
/// animated, merged into one undo step per drag.
fn move_point(s: &mut Session, id: NodeId, name: &str, uv: [f32; 2]) {
    let Some(before) = s.doc.graph.node(id).cloned() else {
        return;
    };
    let mut after = before.clone();
    let NodeKind::Code(code) = &mut after.kind else {
        return;
    };
    let code: &mut CodeNode = code;
    let mut v = code.value_at(name, s.frame).unwrap_or([0.0; 4]);
    v[0] = uv[0];
    v[1] = uv[1];
    code.set(name, v, s.frame, s.animate);
    if after != before {
        let key = format!("code-point-{}-{name}", id.0);
        s.history.apply_merged(
            &mut s.doc,
            "Move point",
            &key,
            Edit::SetNodeProperties { id, before, after },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dragging a point keys it in Animate mode, and the drag undoes in
    /// one step.
    #[test]
    fn a_point_setting_moves_and_keys() {
        let mut s = Session::new_scene();
        let source = "uniform vec2 centre = vec2(0.5, 0.5); // @point
vec4 pixel(vec2 uv) { return sample(uv); }";
        let id = s
            .doc
            .graph
            .add("Spot", crate::views::node::code_node(source));
        s.select_graph_node(id, false);
        let (_, handles) = target(&s).expect("a point");
        assert_eq!(handles[0].uv, [0.5, 0.5]);
        s.animate = true;
        move_point(&mut s, id, "centre", [0.2, 0.3]);
        move_point(&mut s, id, "centre", [0.25, 0.3]);
        s.end_gesture();
        let (_, handles) = target(&s).expect("a point");
        assert_eq!(handles[0].uv, [0.25, 0.3]);
        assert!(handles[0].keyed);
        assert!(s.doc.graph.has_key(id, s.frame));
        s.history.undo(&mut s.doc);
        let (_, handles) = target(&s).expect("a point");
        assert_eq!(handles[0].uv, [0.5, 0.5]);
    }

    #[test]
    fn uv_maps_onto_the_frame() {
        let s = Session::new_scene();
        let (w, h) = (s.doc.settings.width as f32, s.doc.settings.height as f32);
        assert_eq!(uv_to_camera(&s).apply(0.0, 0.0), (-w / 2.0, -h / 2.0));
        assert_eq!(uv_to_camera(&s).apply(1.0, 1.0), (w / 2.0, h / 2.0));
    }
}
