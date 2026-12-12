//! Function view (Harmony's curve editor): the functions of what's
//! selected as curves over time. That's the selected layer's peg, or a
//! code node's settings when a code node is selected (each part of a
//! setting is a function, like a peg's). Select and drag keys, shape
//! Bézier segments with handles, switch a segment between Linear, Bezier
//! and Stop-motion, and add or delete keys.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use symphony_core::anim::{Continuity, Interp, Value};
use symphony_core::graph::{NodeId, NodeKind};
use symphony_core::history::Edit;
use symphony_ui::{theme, widgets};

use crate::session::Session;

/// A function: its place in [`Functions::list`].
type Param = usize;

/// Whose functions the view shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Subject {
    /// The peg of this layer.
    Peg(usize),
    Code(NodeId),
}

/// One function: its name, colour and keys (none while it's constant at
/// `rest`).
#[derive(Clone, Debug)]
struct Func {
    name: String,
    colour: Color32,
    value: Option<Value>,
    rest: f32,
}

/// What's shown, and how a change goes back to the scene.
#[derive(Clone, Debug)]
struct Functions {
    subject: Subject,
    list: Vec<Func>,
    /// For a code node: each function's setting and part.
    parts: Vec<(String, usize)>,
}

const COLOURS: [Color32; 5] = [
    theme::FUNCTION_X,
    theme::FUNCTION_Y,
    theme::FUNCTION_ANGLE,
    theme::FUNCTION_SCALE_X,
    theme::FUNCTION_SCALE_Y,
];

impl Functions {
    /// The selected code node's, else the selected layer's peg's.
    fn of(s: &Session) -> Option<Functions> {
        if let Some(f) = s.selected_node.and_then(|id| Self::code(s, id)) {
            return Some(f);
        }
        let peg = s.doc.peg(s.selected)?;
        let func = |name: &str, colour, value: Option<&Value>, rest| Func {
            name: name.to_owned(),
            colour,
            value: value.cloned(),
            rest,
        };
        Some(Functions {
            subject: Subject::Peg(s.selected),
            list: vec![
                func("Position X", theme::FUNCTION_X, Some(&peg.x), 0.0),
                func("Position Y", theme::FUNCTION_Y, Some(&peg.y), 0.0),
                func("Angle", theme::FUNCTION_ANGLE, Some(&peg.rotation), 0.0),
                func(
                    "Scale X",
                    theme::FUNCTION_SCALE_X,
                    peg.scale_x.as_ref(),
                    1.0,
                ),
                func(
                    "Scale Y",
                    theme::FUNCTION_SCALE_Y,
                    peg.scale_y.as_ref(),
                    1.0,
                ),
            ],
            parts: Vec::new(),
        })
    }

    /// A code node's settings, part by part: "Strength", "Centre X"…
    fn code(s: &Session, id: NodeId) -> Option<Functions> {
        use symphony_code::{Control, Ty};
        let NodeKind::Code(code) = &s.doc.graph.node(id)?.kind else {
            return None;
        };
        let program = symphony_render::code::compiled(&code.source).ok()?;
        let mut list = Vec::new();
        let mut parts = Vec::new();
        for u in program.settings() {
            let names: &[&str] = match (u.ty, &u.control) {
                (Ty::Bool, _) => continue,
                (Ty::Float, _) => &[""],
                (Ty::Vec2, Control::Point) | (Ty::Vec2, _) => &["X", "Y"],
                (Ty::Vec3, _) => &["R", "G", "B"],
                (Ty::Vec4, _) => &["R", "G", "B", "A"],
            };
            let label = u
                .label
                .clone()
                .unwrap_or_else(|| super::node::setting_label(&u.name));
            let now = code.value_at(&u.name, s.frame).unwrap_or(u.default);
            for (part, suffix) in names.iter().enumerate() {
                list.push(Func {
                    name: if suffix.is_empty() {
                        label.clone()
                    } else {
                        format!("{label} {suffix}")
                    },
                    colour: COLOURS[list.len() % COLOURS.len()],
                    value: code
                        .keys
                        .get(&u.name)
                        .map(|p| p[part].clone())
                        .filter(|v| !v.keys().is_empty()),
                    rest: now[part],
                });
                parts.push((u.name.clone(), part));
            }
        }
        Some(Functions {
            subject: Subject::Code(id),
            list,
            parts,
        })
    }

    fn get(&self, p: Param) -> Option<&Value> {
        self.list.get(p)?.value.as_ref()
    }

    /// The function to change, made keyable at its value if it was
    /// constant.
    fn get_mut(&mut self, p: Param) -> &mut Value {
        let f = &mut self.list[p];
        let rest = f.rest;
        f.value.get_or_insert(Value::Constant(rest))
    }

    fn rest(&self, p: Param) -> f32 {
        self.list.get(p).map_or(0.0, |f| f.rest)
    }

    fn colour(&self, p: Param) -> Color32 {
        self.list.get(p).map_or(theme::TEXT_SECONDARY, |f| f.colour)
    }

    /// Put the functions back on the peg or code node, as part of the
    /// ongoing gesture (one undo step until `end_gesture`).
    fn commit(self, s: &mut Session) {
        match self.subject {
            Subject::Peg(layer) => {
                let Some(mut peg) = s.doc.peg(layer).cloned() else {
                    return;
                };
                let v = |i: usize| self.list[i].value.clone();
                peg.x = v(0).unwrap_or(peg.x);
                peg.y = v(1).unwrap_or(peg.y);
                peg.rotation = v(2).unwrap_or(peg.rotation);
                peg.scale_x = v(3).or(peg.scale_x);
                peg.scale_y = v(4).or(peg.scale_y);
                s.set_peg(layer, peg);
            }
            Subject::Code(id) => {
                let Some(before) = s.doc.graph.node(id).cloned() else {
                    return;
                };
                let mut after = before.clone();
                let NodeKind::Code(code) = &mut after.kind else {
                    return;
                };
                for (f, (name, part)) in self.list.iter().zip(&self.parts) {
                    let Some(value) = &f.value else { continue };
                    if !code.keys.contains_key(name) {
                        let now = code.value_at(name, s.frame).unwrap_or_else(|| {
                            let mut d = [0.0; 4];
                            d[*part] = f.rest;
                            d
                        });
                        code.keys.insert(name.clone(), now.map(Value::Constant));
                        code.values.remove(name);
                    }
                    if let Some(parts) = code.keys.get_mut(name) {
                        parts[*part] = value.clone();
                    }
                }
                // A setting whose parts all lost their keys is constant again.
                let frame = s.frame;
                code.keys.retain(|name, parts| {
                    let keyed = parts.iter().any(|p| !p.keys().is_empty());
                    if !keyed {
                        let v = std::array::from_fn(|i| parts[i].at(frame));
                        code.values.insert(name.clone(), v);
                    }
                    keyed
                });
                if after != before {
                    s.history.apply_merged(
                        &mut s.doc,
                        "Edit function",
                        &format!("function-code-{}", id.0),
                        Edit::SetNodeProperties { id, before, after },
                    );
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Key,
    LeftHandle,
    RightHandle,
}

#[derive(Default)]
pub struct FunctionState {
    /// Functions hidden from the graph, by name.
    hidden: std::collections::BTreeSet<String>,
    /// Selected key: function and frame.
    selected: Option<(Param, u32)>,
    drag: Option<(Param, u32, Grab)>,
}

const LIST_W: f32 = 148.0;
const KEY_R: f32 = 4.0;
const HANDLE_R: f32 = 3.5;

pub fn ui(ui: &mut egui::Ui, s: &mut Session, st: &mut FunctionState) {
    let Some(fx) = Functions::of(s) else {
        ui.centered_and_justified(|ui| {
            ui.label("Select a layer or a code node to see its functions.");
        });
        return;
    };
    if fx.list.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label("This code node has no settings to animate.");
        });
        return;
    }
    // Forget a selection whose key is gone.
    if let Some((p, f)) = st.selected {
        if !fx.get(p).is_some_and(|v| v.has_key(f)) {
            st.selected = None;
        }
    }
    toolbar(ui, s, st, &fx);
    let avail = ui.available_size();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(LIST_W, avail.y),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(LIST_W);
                function_list(ui, st, &fx);
            },
        );
        ui.separator();
        graph(ui, s, st, &fx);
    });
}

/// The Function view's toolbar, laid out like the Timeline's (D3.22): the
/// key buttons first, then the selected key's segment, frame and value.
fn toolbar(ui: &mut egui::Ui, s: &mut Session, st: &mut FunctionState, fx: &Functions) {
    use symphony_ui::icons::{self, Icon};
    let frame = s.frame;
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(theme::CARD_PAD, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // A key at the current frame on the selected function, or on
                // every shown function when none is selected.
                if icons::button(
                    ui,
                    Icon::AddKeyframe,
                    false,
                    true,
                    "Set Keyframe\nOn the selected function, or every shown function",
                )
                .clicked()
                {
                    let mut p = fx.clone();
                    let targets: Vec<Param> = match st.selected {
                        Some((param, _)) => vec![param],
                        None => (0..fx.list.len())
                            .filter(|f| !st.hidden.contains(&fx.list[*f].name))
                            .collect(),
                    };
                    for param in targets {
                        let v = p.get(param).map_or(p.rest(param), |v| v.at(frame));
                        p.get_mut(param).set_key(frame, v);
                    }
                    p.commit(s);
                    s.end_gesture();
                }
                let sel = st.selected;
                if icons::button(
                    ui,
                    Icon::RemoveKeyframe,
                    false,
                    sel.is_some(),
                    "Delete Keyframe",
                )
                .clicked()
                {
                    if let Some((param, f)) = sel {
                        let mut p = fx.clone();
                        p.get_mut(param).remove_key(f);
                        p.commit(s);
                        s.end_gesture();
                        st.selected = None;
                    }
                }
                ui.separator();
                let key = sel.and_then(|(param, f)| {
                    fx.get(param)
                        .and_then(|v| v.keys().iter().find(|k| k.frame == f).copied())
                });
                let Some(k) = key else {
                    ui.label(
                        egui::RichText::new(
                            "Click a key to edit it. Double-click a curve to add one.",
                        )
                        .font(theme::dense())
                        .color(theme::TEXT_SECONDARY),
                    );
                    return;
                };
                let (param, f) = sel.unwrap_or((0, 0));
                let mut interp = k.interp;
                // Three ways to the next key: one switch (D3.27).
                widgets::segmented(
                    ui,
                    "function-segment",
                    &mut interp,
                    &[
                        (Interp::Linear, "Linear"),
                        (Interp::Bezier, "Bezier"),
                        (Interp::Stop, "Stop-motion"),
                    ],
                    false,
                );
                let mut cont = k.continuity;
                if interp == Interp::Bezier {
                    egui::ComboBox::from_id_salt("continuity")
                        .selected_text(match cont {
                            Continuity::Smooth => "Smooth",
                            Continuity::Straight => "Straight",
                            Continuity::Corner => "Corner",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut cont, Continuity::Smooth, "Smooth");
                            ui.selectable_value(&mut cont, Continuity::Straight, "Straight");
                            ui.selectable_value(&mut cont, Continuity::Corner, "Corner");
                        });
                }
                ui.separator();
                let mut kf = k.frame as i64;
                let mut kv = k.value;
                // Labelled inside the field, as the Timeline's frame is.
                let fr = ui.add(
                    egui::DragValue::new(&mut kf)
                        .range(1..=100_000)
                        .speed(0.2)
                        .prefix("Frame "),
                );
                let vr = ui.add(
                    egui::DragValue::new(&mut kv)
                        .speed(0.1)
                        .max_decimals(3)
                        .prefix("Value "),
                );
                if interp != k.interp || cont != k.continuity || fr.changed() || vr.changed() {
                    let mut p = fx.clone();
                    let v = p.get_mut(param);
                    if let Some(km) = v.key_mut(f) {
                        if interp == Interp::Bezier
                            && km.interp != Interp::Bezier
                            && km.right == [0.0, 0.0]
                        {
                            // Start a new curve with gentle ease handles.
                            km.right = [1.0, 0.0];
                            km.left = [-1.0, 0.0];
                        }
                        km.interp = interp;
                        km.continuity = cont;
                    }
                    if v.move_key(f, kf as u32, kv) {
                        st.selected = Some((param, kf as u32));
                    }
                    p.commit(s);
                }
                if fr.drag_stopped() || vr.drag_stopped() || fr.lost_focus() || vr.lost_focus() {
                    s.end_gesture();
                }
            });
        });
}

fn function_list(ui: &mut egui::Ui, st: &mut FunctionState, fx: &Functions) {
    egui::ScrollArea::vertical()
        .id_salt("function-list")
        .show(ui, |ui| {
            ui.add_space(4.0);
            for (param, func) in fx.list.iter().enumerate() {
                let keys = fx.get(param).map_or(0, |v| v.keys().len());
                ui.horizontal(|ui| {
                    ui.add_space(theme::CARD_PAD as f32 * 0.5);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(4.0, 14.0), Sense::hover());
                    ui.painter().rect_filled(r, 1.0, func.colour);
                    let mut shown = !st.hidden.contains(&func.name);
                    let toggle = widgets::checkbox(ui, &mut shown, &func.name);
                    if toggle.changed() {
                        if shown {
                            st.hidden.remove(&func.name);
                        } else {
                            st.hidden.insert(func.name.clone());
                        }
                    }
                    toggle.on_hover_text(match keys {
                        0 => "Not animated".to_owned(),
                        1 => "1 key".to_owned(),
                        n => format!("{n} keys"),
                    });
                    if keys > 0 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(keys.to_string())
                                    .font(theme::numbers())
                                    .color(theme::TEXT_SECONDARY),
                            );
                        });
                    }
                });
            }
        });
}

/// Maps frames and values to the graph rectangle.
struct Map {
    rect: Rect,
    f0: f32,
    f1: f32,
    v0: f32,
    v1: f32,
}

impl Map {
    fn pos(&self, f: f32, v: f32) -> Pos2 {
        Pos2::new(
            self.rect.left() + (f - self.f0) / (self.f1 - self.f0) * self.rect.width(),
            self.rect.bottom() - (v - self.v0) / (self.v1 - self.v0) * self.rect.height(),
        )
    }
    fn frame(&self, x: f32) -> f32 {
        self.f0 + (x - self.rect.left()) / self.rect.width() * (self.f1 - self.f0)
    }
    fn value(&self, y: f32) -> f32 {
        self.v0 + (self.rect.bottom() - y) / self.rect.height() * (self.v1 - self.v0)
    }
    /// Value units per screen point, vertically.
    fn per_point(&self) -> f32 {
        (self.v1 - self.v0) / self.rect.height()
    }
}

fn graph(ui: &mut egui::Ui, s: &mut Session, st: &mut FunctionState, fx: &Functions) {
    let size = ui.available_size().max(Vec2::new(120.0, 80.0));
    let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
    let full = resp.rect;
    theme::feather_panel(&painter, full, theme::BG_INPUT, 5.0);
    let rect = full
        .shrink2(Vec2::new(36.0, 14.0))
        .translate(Vec2::new(14.0, 0.0));
    let len = s.length().max(2) as f32;
    let shown: Vec<Param> = (0..fx.list.len())
        .filter(|p| !st.hidden.contains(&fx.list[*p].name))
        .collect();

    // Fit the shown functions' values over the scene, with some room.
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for p in &shown {
        let v = fx.get(*p).cloned().unwrap_or(Value::Constant(fx.rest(*p)));
        for i in 0..=200 {
            let x = v.at_f(1.0 + (len - 1.0) * i as f32 / 200.0);
            lo = lo.min(x);
            hi = hi.max(x);
        }
        for k in v.keys() {
            for h in [k.left, k.right] {
                lo = lo.min(k.value + h[1]);
                hi = hi.max(k.value + h[1]);
            }
        }
    }
    if lo > hi {
        (lo, hi) = (0.0, 1.0);
    }
    if hi - lo < 1.0 {
        let mid = (hi + lo) * 0.5;
        (lo, hi) = (mid - 0.5, mid + 0.5);
    }
    let pad = (hi - lo) * 0.12;
    let map = Map {
        rect,
        f0: 1.0,
        f1: len,
        v0: lo - pad,
        v1: hi + pad,
    };

    // Grid: frames every 5 (labels every 10), a few value lines.
    for f in (5..=len as u32).step_by(5) {
        let x = map.pos(f as f32, 0.0).x;
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(1.0, theme::LINE_SUBTLE),
        );
        if f % 10 == 0 {
            painter.text(
                Pos2::new(x, full.bottom() - 2.0),
                Align2::CENTER_BOTTOM,
                f.to_string(),
                theme::numbers(),
                theme::TEXT_SECONDARY,
            );
        }
    }
    for i in 0..=4 {
        let v = map.v0 + (map.v1 - map.v0) * i as f32 / 4.0;
        let y = map.pos(1.0, v).y;
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0, theme::LINE_SUBTLE),
        );
        painter.text(
            Pos2::new(full.left() + 4.0, y),
            Align2::LEFT_CENTER,
            format!("{v:.1}"),
            theme::numbers(),
            theme::TEXT_SECONDARY,
        );
    }
    // Current frame.
    let cx = map.pos(s.frame as f32, 0.0).x;
    painter.line_segment(
        [Pos2::new(cx, full.top()), Pos2::new(cx, full.bottom())],
        Stroke::new(1.5, theme::ACCENT_TIME),
    );

    // Curves, then keys and handles on top.
    for p in &shown {
        let v = fx.get(*p).cloned().unwrap_or(Value::Constant(fx.rest(*p)));
        let steps = (rect.width() / 2.0).max(20.0) as usize;
        let pts: Vec<Pos2> = (0..=steps)
            .map(|i| {
                let f = 1.0 + (len - 1.0) * i as f32 / steps as f32;
                map.pos(f, v.at_f(f))
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new(1.5, fx.colour(*p))));
        for k in v.keys() {
            let c = map.pos(k.frame as f32, k.value);
            let selected = st.selected == Some((*p, k.frame));
            if selected && (k.interp == Interp::Bezier || prev_is_bezier(&v, k.frame)) {
                for (h, show) in [
                    (k.left, prev_is_bezier(&v, k.frame)),
                    (k.right, k.interp == Interp::Bezier),
                ] {
                    if show {
                        let hp = map.pos(k.frame as f32 + h[0], k.value + h[1]);
                        painter.line_segment([c, hp], Stroke::new(1.0, theme::TEXT_SECONDARY));
                        painter.circle_filled(hp, HANDLE_R, theme::TEXT_PRIMARY);
                    }
                }
            }
            let r = Rect::from_center_size(c, Vec2::splat(KEY_R * 2.0));
            painter.rect_filled(
                r,
                1.0,
                if selected {
                    theme::ACCENT_SELECT
                } else {
                    fx.colour(*p)
                },
            );
            painter.rect_stroke(
                r,
                1.0,
                Stroke::new(1.0, theme::BG_BASE),
                egui::StrokeKind::Outside,
            );
        }
    }

    // Input.
    let selected_now = st.selected;
    let hit = |pos: Pos2| -> Option<(Param, u32, Grab)> {
        let mut best: Option<(f32, (Param, u32, Grab))> = None;
        for p in &shown {
            let Some(v) = fx.get(*p) else { continue };
            for k in v.keys() {
                let c = map.pos(k.frame as f32, k.value);
                let mut cands = vec![(c, Grab::Key)];
                if selected_now == Some((*p, k.frame)) {
                    if k.interp == Interp::Bezier {
                        cands.push((
                            map.pos(k.frame as f32 + k.right[0], k.value + k.right[1]),
                            Grab::RightHandle,
                        ));
                    }
                    if prev_is_bezier(v, k.frame) {
                        cands.push((
                            map.pos(k.frame as f32 + k.left[0], k.value + k.left[1]),
                            Grab::LeftHandle,
                        ));
                    }
                }
                for (q, g) in cands {
                    let d = q.distance(pos);
                    if d <= 8.0 && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, (*p, k.frame, g)));
                    }
                }
            }
        }
        best.map(|b| b.1)
    };
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.drag_started() || resp.clicked() {
            match hit(pos) {
                Some((p, f, g)) => {
                    st.selected = Some((p, f));
                    st.drag = resp.drag_started().then_some((p, f, g));
                }
                None => {
                    st.selected = None;
                    s.frame = (map.frame(pos.x).round() as u32).clamp(1, s.length());
                }
            }
        }
        if resp.double_clicked() && hit(pos).is_none() {
            // Add a key on the nearest shown curve at that frame.
            let f = (map.frame(pos.x).round() as u32).clamp(1, s.length());
            let near = shown
                .iter()
                .map(|p| {
                    let v = fx.get(*p).cloned().unwrap_or(Value::Constant(fx.rest(*p)));
                    let y = map.pos(f as f32, v.at(f)).y;
                    ((y - pos.y).abs(), *p, v.at(f))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, p, value)) = near {
                let mut np = fx.clone();
                np.get_mut(p).set_key(f, value);
                np.commit(s);
                s.end_gesture();
                st.selected = Some((p, f));
            }
        }
        if resp.dragged() {
            if let Some((p, f, g)) = st.drag {
                let mut np = fx.clone();
                let v = np.get_mut(p);
                match g {
                    Grab::Key => {
                        let to = (map.frame(pos.x).round() as i64).clamp(1, 100_000) as u32;
                        let val = map.value(pos.y);
                        if v.move_key(f, to, val) {
                            st.drag = Some((p, to, g));
                            st.selected = Some((p, to));
                        }
                    }
                    Grab::LeftHandle | Grab::RightHandle => {
                        if let Some(k) = v.key_mut(f) {
                            let off = [map.frame(pos.x) - f as f32, map.value(pos.y) - k.value];
                            let right = g == Grab::RightHandle;
                            let off = if right {
                                [off[0].max(0.0), off[1]]
                            } else {
                                [off[0].min(0.0), off[1]]
                            };
                            let (mine, other) = if right {
                                (&mut k.right, &mut k.left)
                            } else {
                                (&mut k.left, &mut k.right)
                            };
                            *mine = off;
                            // Continuity: Smooth mirrors angle and length,
                            // Straight keeps the other handle's length.
                            let other_len =
                                (other[0] * other[0] + (other[1] / map.per_point()).powi(2)).sqrt();
                            match k.continuity {
                                Continuity::Smooth => *other = [-off[0], -off[1]],
                                Continuity::Straight => {
                                    let len = (off[0] * off[0]
                                        + (off[1] / map.per_point()).powi(2))
                                    .sqrt()
                                    .max(1e-6);
                                    let scale = other_len / len;
                                    *other = [-off[0] * scale, -off[1] * scale];
                                }
                                Continuity::Corner => {}
                            }
                        }
                    }
                }
                np.commit(s);
            }
        }
    }
    if resp.drag_stopped() {
        st.drag = None;
        s.end_gesture();
    }
    if shown.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Tick a function on the left to show it",
            theme::body(),
            theme::TEXT_SECONDARY,
        );
    }
}

/// Is the segment that ends at `frame` a Bézier one (so the key's left
/// handle matters)?
fn prev_is_bezier(v: &Value, frame: u32) -> bool {
    let keys = v.keys();
    keys.iter()
        .position(|k| k.frame == frame)
        .and_then(|i| i.checked_sub(1))
        .is_some_and(|i| keys[i].interp == Interp::Bezier)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A code node's settings are functions: keying one through the view
    /// animates that setting, and undo takes it back in one step.
    #[test]
    fn a_code_nodes_settings_are_functions() {
        let mut s = Session::new_scene();
        let source = "uniform float strength = 0.5; // 0..1
uniform vec2 centre = vec2(0.5, 0.5); // @point @label Centre
uniform bool on = true;
vec4 pixel(vec2 uv) { return sample(uv); }";
        let id = s
            .doc
            .graph
            .add("Spot", crate::views::node::code_node(source));
        s.select_graph_node(id, false);
        let fx = Functions::of(&s).expect("functions");
        let names: Vec<&str> = fx.list.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Strength", "Centre X", "Centre Y"]);
        let mut p = fx.clone();
        p.get_mut(0).set_key(1, 0.5);
        p.get_mut(0).set_key(10, 1.0);
        p.commit(&mut s);
        s.end_gesture();
        let at = |s: &Session, f| match &s.doc.graph.node(id).unwrap().kind {
            NodeKind::Code(c) => c.value_at("strength", f),
            _ => None,
        };
        assert_eq!(at(&s, 10), Some([1.0, 0.0, 0.0, 0.0]));
        assert!(s.doc.graph.has_key(id, 10));
        s.history.undo(&mut s.doc);
        assert!(!s.doc.graph.has_key(id, 10));
    }
}
