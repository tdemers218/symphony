//! Drawing guides on the canvas (DESIGN: guides belong to the shot's
//! picture). The guides themselves live on the scene
//! (`symphony_core::guide`); this draws them, lets the Guides tool drag
//! their points, and holds the Guides tool's properties.
//!
//! Guide units are the Camera frame's: the frame is the stage's width by
//! its height, centred, at any field of view. In the Camera view a guide
//! maps to the view by the framing (`view_of`), so a guide stays put on
//! the picture when the lens changes, and the lens can move its points.
use eframe::egui::{self, Pos2, Rect, Stroke, Vec2};
use symphony_core::guide::{self, Axis, Guide, GuideKind, Guides, Mirror, Repeat, Weight, P};
use symphony_core::math::Affine;
use symphony_ui::icons::{self, Icon};
use symphony_ui::{form, theme, widgets};

use crate::session::Session;

/// What a drag on the canvas moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Handle {
    /// The whole guide (its centre of vision, grid corner or middle).
    Origin,
    /// The horizon, up and down.
    Horizon,
    /// The horizon's turn.
    Rotate,
    /// A side vanishing point: 0 left, 1 right; 2 the third point.
    Point(usize),
    /// Panorama and fisheye: the bend.
    Radius,
    /// Grid and isometric: the cell size.
    Spacing,
    /// Pattern: the tile's far corner.
    Tile,
    /// 360° loop: the first quarter-turn point, which sets the turn's
    /// width.
    Turn,
}

#[derive(Clone, Debug)]
struct Drag {
    handle: Handle,
    before: Guides,
    grab: P,
    start: Guide,
    /// Dragging the marker of a point off the canvas moves it faster.
    gain: f32,
}

/// The Camera frame (guide units) to the screen, given the canvas's
/// scene-to-screen `view` and the Camera's `framing`.
pub fn view_of(view: Affine, framing: f32) -> Affine {
    let k = 1.0 / framing.max(1e-6);
    view.compose(Affine::scale(k, k))
}

fn screen(m: Affine, p: P) -> Pos2 {
    let (x, y) = m.apply(p[0], p[1]);
    Pos2::new(x, y)
}

fn unscreen(m: Affine, p: Pos2) -> Option<P> {
    let (x, y) = m.inverse()?.apply(p.x, p.y);
    Some([x, y])
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// The visible area in guide units.
fn area_of(m: Affine, rect: Rect) -> [f32; 4] {
    let Some(inv) = m.inverse() else {
        return [-1e4, -1e4, 1e4, 1e4];
    };
    let pts = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .map(|p| inv.apply(p.x, p.y));
    let (mut a, mut b) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (x, y) in pts {
        a = [a[0].min(x), a[1].min(y)];
        b = [b[0].max(x), b[1].max(y)];
    }
    [a[0], a[1], b[0], b[1]]
}

/// Draw the shown guides. `current` is emphasised (the Guides tool is
/// in hand).
pub fn paint(
    painter: &egui::Painter,
    guides: &Guides,
    focal: f32,
    m: Affine,
    rect: Rect,
    editing: bool,
) {
    if !guides.shown {
        return;
    }
    let area = area_of(m, rect.expand(8.0));
    paint_with(painter, guides, focal, area, |p| screen(m, p), editing);
}

/// Draw the shown guides through any mapping (the Stage view projects
/// them onto the Camera's plane).
pub fn paint_with(
    painter: &egui::Painter,
    guides: &Guides,
    focal: f32,
    area: [f32; 4],
    to_screen: impl Fn(P) -> Pos2,
    editing: bool,
) {
    if !guides.shown {
        return;
    }
    let ink = theme::ACCENT_SELECT;
    for (i, g) in guides.list.iter().enumerate() {
        if !g.shown {
            continue;
        }
        let lit = !editing || i == guides.current;
        let (strong, faint) = if lit { (0.8, 0.34) } else { (0.45, 0.16) };
        for (line, weight) in g.lines(area, focal) {
            let alpha = if weight == Weight::Strong {
                strong
            } else {
                faint
            };
            let pts: Vec<Pos2> = line.iter().map(|&p| to_screen(p)).collect();
            painter.add(egui::Shape::line(
                pts,
                Stroke::new(1.0, ink.gamma_multiply(alpha)),
            ));
        }
        if !editing {
            for vp in g.vanishing_points(focal) {
                painter.rect_filled(
                    Rect::from_center_size(to_screen(vp), Vec2::splat(5.0)),
                    1.5,
                    ink.gamma_multiply(strong),
                );
            }
        }
    }
    let strong = Stroke::new(1.0, ink.gamma_multiply(0.8));
    let [l, t, r, b] = area;
    if guides.centre_lines[0] {
        painter.line_segment([to_screen([l, 0.0]), to_screen([r, 0.0])], strong);
    }
    if guides.centre_lines[1] {
        painter.line_segment([to_screen([0.0, t]), to_screen([0.0, b])], strong);
    }
}

/// Faint lines through the pointer along each direction a line drawn
/// from there would follow (as Harmony shows them).
pub fn paint_pointer_axes(
    painter: &egui::Painter,
    guides: &Guides,
    focal: f32,
    m: Affine,
    rect: Rect,
    at: Pos2,
    choice: Option<usize>,
) {
    if !(guides.shown && guides.snap) {
        return;
    }
    let Some(p) = unscreen(m, at) else {
        return;
    };
    let reach = rect.size().length() / crate::views::guides::scale(m).max(1e-6);
    let axes = guides.axes(p, focal);
    // The direction picked with the arrow keys is bold, the others faint.
    let picked = choice.filter(|&i| i < axes.len());
    for (i, axis) in axes.into_iter().enumerate() {
        let ink = match picked {
            Some(k) if k == i => Stroke::new(2.0, theme::ACCENT_SELECT),
            Some(_) => Stroke::new(1.0, theme::ACCENT_SELECT.gamma_multiply(0.25)),
            None => Stroke::new(1.0, theme::ACCENT_SELECT.gamma_multiply(0.5)),
        };
        let pts: Vec<Pos2> = match axis {
            Axis::Line { through, dir } => {
                let d = norm(dir);
                vec![
                    screen(m, [through[0] - d[0] * reach, through[1] - d[1] * reach]),
                    screen(m, [through[0] + d[0] * reach, through[1] + d[1] * reach]),
                ]
            }
            Axis::Wave { .. } => {
                let (u0, u1) = (p[0] - reach, p[0] + reach);
                (0..=192)
                    .map(|i| {
                        let x = u0 + (u1 - u0) * i as f32 / 192.0;
                        screen(m, axis.project([x, p[1]]))
                    })
                    .collect()
            }
            Axis::Circle { centre, radius } => (0..=96)
                .map(|i| {
                    let a = i as f32 / 96.0 * std::f32::consts::TAU;
                    screen(
                        m,
                        [centre[0] + radius * a.cos(), centre[1] + radius * a.sin()],
                    )
                })
                .collect(),
        };
        painter.add(egui::Shape::dashed_line(&pts, ink, 4.0, 4.0));
    }
}

fn norm(a: P) -> P {
    let l = dot(a, a).sqrt().max(1e-9);
    [a[0] / l, a[1] / l]
}

pub(crate) fn scale(m: Affine) -> f32 {
    symphony_vector::scale_of(m)
}

/// Where each of the current guide's handles is, in guide units, with
/// screen-sized offsets made from `px` (guide units per screen pixel).
fn handles(g: &Guide, focal: f32, px: f32) -> Vec<(Handle, P)> {
    let (h, n) = g.basis();
    let o = g.origin;
    let at = |dir: P, d: f32| [o[0] + dir[0] * d, o[1] + dir[1] * d];
    let mut out = vec![(Handle::Origin, o), (Handle::Rotate, at(h, 110.0 * px))];
    let vps = g.vanishing_points(focal);
    match g.kind {
        GuideKind::OnePoint => {}
        GuideKind::TwoPoint => {
            out.push((Handle::Point(0), vps[0]));
            out.push((Handle::Point(1), vps[1]));
        }
        GuideKind::ThreePoint => {
            out.push((Handle::Point(0), vps[0]));
            out.push((Handle::Point(1), vps[1]));
            out.push((Handle::Point(2), vps[2]));
        }
        GuideKind::Grid => out.push((Handle::Spacing, at(h, g.spacing))),
        GuideKind::Isometric => {
            let (s, c) = g.iso_angle.to_radians().sin_cos();
            let dir = [h[0] * c - n[0] * s, h[1] * c - n[1] * s];
            out.push((Handle::Spacing, at(dir, g.spacing)));
        }
        GuideKind::Panorama | GuideKind::VerticalPan => {
            out.push((Handle::Radius, vps[1]));
            out.push((Handle::Radius, vps[2]));
        }
        GuideKind::Ruler => out.push((Handle::Spacing, at(h, g.spacing * 5.0))),
        GuideKind::Symmetry => {}
        GuideKind::Pattern => {
            let far = at(h, g.tile[0]);
            out.push((
                Handle::Tile,
                [far[0] + n[0] * g.tile[1], far[1] + n[1] * g.tile[1]],
            ));
        }
        GuideKind::Loop => out.push((Handle::Turn, at(h, g.loop_width / 4.0))),
        GuideKind::Fisheye => {
            for &vp in &vps[1..] {
                out.push((Handle::Radius, vp));
            }
        }
    }
    out
}

/// The Guides tool on the canvas: drag points, the horizon and the
/// handles; markers at the edge stand for points off the canvas. Returns
/// whether the pointer is busy with a guide.
pub fn edit(
    ui: &egui::Ui,
    response: &egui::Response,
    painter: &egui::Painter,
    s: &mut Session,
    m: Affine,
    rect: Rect,
) -> bool {
    let id = response.id.with("guide-drag");
    let focal = s.guide_focal();
    let px = 1.0 / scale(m).max(1e-6);
    let pointer = response.hover_pos().or(response.interact_pointer_pos());
    let (shift, primary_down) = ui.input(|i| (i.modifiers.shift, i.pointer.primary_down()));
    let mut drag: Option<Drag> = ui.data(|d| d.get_temp(id));

    let Some(g) = s.doc.guides.current().filter(|g| g.shown).cloned() else {
        let text = if s.doc.guides.list.is_empty() {
            "Add a guide in Tool Properties"
        } else {
            "Show the guide in Tool Properties to move its points"
        };
        hint(painter, rect, text);
        return false;
    };
    if s.guide_find.is_some() {
        find_point(ui, response, painter, s, m, rect, focal);
        return true;
    }
    let locked = s.doc.guides.locked || !s.doc.guides.shown;

    // Handles on the canvas, and markers at the edge for points off it.
    let inner = rect.shrink(16.0);
    let mut targets: Vec<(Handle, Pos2, f32)> = Vec::new();
    for (handle, p) in handles(&g, focal, px) {
        let at = screen(m, p);
        if inner.contains(at) {
            targets.push((handle, at, 1.0));
        } else if matches!(handle, Handle::Point(_) | Handle::Radius | Handle::Origin) {
            targets.push((handle, edge_marker(inner, at), 3.0));
        }
    }
    let near = |q: Pos2| {
        targets
            .iter()
            .filter(|(_, at, _)| at.distance(q) < 11.0)
            .min_by(|a, b| a.1.distance(q).total_cmp(&b.1.distance(q)))
            .copied()
    };
    let on_horizon = |q: Pos2| {
        g.kind.has_horizon() && {
            let (h, _) = g.basis();
            let a = screen(m, g.origin);
            let b = screen(m, [g.origin[0] + h[0], g.origin[1] + h[1]]);
            let d = (b - a).normalized();
            let off = q - a;
            (off.x * d.y - off.y * d.x).abs() < 5.0
        }
    };
    let hovered = pointer.and_then(|q| {
        near(q)
            .map(|(h, _, gain)| (h, gain))
            .or_else(|| on_horizon(q).then_some((Handle::Horizon, 1.0)))
    });

    if !locked {
        if response.drag_started_by(egui::PointerButton::Primary) {
            // A drag starts once the pointer has moved a little: pick the
            // handle, and measure the move, from where the button went down.
            let pressed = ui.input(|i| i.pointer.press_origin()).or(pointer);
            let picked = pressed.and_then(|q| {
                near(q)
                    .map(|(h, _, gain)| (h, gain))
                    .or_else(|| on_horizon(q).then_some((Handle::Horizon, 1.0)))
            });
            if let (Some((handle, gain)), Some(q)) = (picked, pressed) {
                if let Some(grab) = unscreen(m, q) {
                    drag = Some(Drag {
                        handle,
                        before: s.doc.guides.clone(),
                        grab,
                        start: g.clone(),
                        gain,
                    });
                }
            }
        }
        // Follow the pointer to where it is, also on the frame the button
        // comes up: a move and a release can arrive together.
        let latest = ui.input(|i| i.pointer.latest_pos());
        if let (Some(d), Some(q)) = (drag.as_ref(), latest) {
            if let Some(p) = unscreen(m, q) {
                let moved = drag_to(&d.start, d.handle, d.grab, p, d.gain, focal, shift);
                if let Some(cur) = s.doc.guides.current_mut() {
                    *cur = moved;
                }
            }
        }
        // Escape puts the guide back where the drag began.
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if let Some(d) = drag.take() {
                s.doc.guides = d.before;
            }
        }
        if drag.is_some() && !primary_down {
            if let Some(d) = drag.take() {
                let after = s.doc.guides.clone();
                s.doc.guides = d.before.clone();
                s.set_guides(after, false);
            }
        }
    } else {
        drag = None;
    }

    // The handles, over the guide.
    let current = s.doc.guides.current().cloned().unwrap_or(g);
    let ink = theme::ACCENT_SELECT;
    let ring = Stroke::new(1.5, theme::BG_BASE);
    let horizon_busy = matches!(
        drag.as_ref().map(|d| d.handle).or(hovered.map(|h| h.0)),
        Some(Handle::Horizon)
    );
    if horizon_busy {
        let (h, _) = current.basis();
        let reach = rect.size().length() * px;
        let o = current.origin;
        painter.line_segment(
            [
                screen(m, [o[0] - h[0] * reach, o[1] - h[1] * reach]),
                screen(m, [o[0] + h[0] * reach, o[1] + h[1] * reach]),
            ],
            Stroke::new(2.5, ink),
        );
    }
    let busy = drag.as_ref().map(|d| d.handle);
    for (handle, p) in handles(&current, focal, px) {
        let at = screen(m, p);
        let lit = busy == Some(handle) || hovered.is_some_and(|h| h.0 == handle);
        let fill = if locked {
            ink.gamma_multiply(0.45)
        } else if lit {
            theme::TEXT_PRIMARY
        } else {
            ink
        };
        if !inner.contains(at) {
            if matches!(handle, Handle::Point(_) | Handle::Radius | Handle::Origin) {
                paint_edge_marker(painter, inner, at, fill, ring);
            }
            continue;
        }
        match handle {
            Handle::Rotate => {
                painter.line_segment(
                    [screen(m, current.origin), at],
                    Stroke::new(1.0, ink.gamma_multiply(0.6)),
                );
                painter.circle(at, 5.0, fill, ring);
            }
            Handle::Origin => {
                let r = Rect::from_center_size(at, Vec2::splat(11.0));
                painter.rect(r, 2.0, fill, ring, egui::StrokeKind::Outside);
                painter.line_segment(
                    [at - Vec2::new(3.0, 0.0), at + Vec2::new(3.0, 0.0)],
                    Stroke::new(1.0, theme::BG_BASE),
                );
                painter.line_segment(
                    [at - Vec2::new(0.0, 3.0), at + Vec2::new(0.0, 3.0)],
                    Stroke::new(1.0, theme::BG_BASE),
                );
            }
            Handle::Spacing | Handle::Radius | Handle::Tile | Handle::Turn => {
                painter.circle(at, 4.5, fill, ring);
            }
            Handle::Point(_) => {
                let r = Rect::from_center_size(at, Vec2::splat(10.0));
                painter.rect(r, 2.0, fill, ring, egui::StrokeKind::Outside);
            }
            Handle::Horizon => {}
        }
    }

    // What the pointer does, and the angle while turning.
    if let Some(handle) = busy.or(hovered.map(|h| h.0)) {
        ui.ctx().set_cursor_icon(match handle {
            Handle::Horizon => egui::CursorIcon::ResizeVertical,
            Handle::Rotate => egui::CursorIcon::Alias,
            _ if busy.is_some() => egui::CursorIcon::Grabbing,
            _ => egui::CursorIcon::Grab,
        });
    }
    let note = match busy {
        Some(Handle::Rotate) => Some(format!("{:.1}°   Shift: 15° steps", -current.angle)),
        Some(Handle::Point(_)) if current.follow_lens && current.kind.follows_lens() => {
            Some("Corners stay square for the Camera's lens".to_owned())
        }
        Some(Handle::Spacing) => Some(format!("Cells {:.0} px", current.spacing)),
        Some(Handle::Tile) => Some(format!(
            "Tile {:.0} × {:.0} px",
            current.tile[0], current.tile[1]
        )),
        Some(Handle::Turn) => Some(format!("A full turn is {:.0} px", current.loop_width)),
        _ if locked => Some("Points are locked".to_owned()),
        _ => None,
    };
    if let Some(note) = note {
        hint(painter, rect, &note);
    }
    ui.data_mut(|d| match drag.clone() {
        Some(v) => {
            d.insert_temp(id, v);
        }
        None => d.remove::<Drag>(id),
    });
    drag.is_some() || hovered.is_some()
}

/// Finding a vanishing point from a sketch: drag along two edges that
/// run toward it, and the nearest point moves to where they meet.
fn find_point(
    ui: &egui::Ui,
    response: &egui::Response,
    painter: &egui::Painter,
    s: &mut Session,
    m: Affine,
    rect: Rect,
    focal: f32,
) {
    let id = response.id.with("guide-find-line");
    let mut lines = s.guide_find.clone().unwrap_or_default();
    let mut current: Option<[P; 2]> = ui.data(|d| d.get_temp(id));
    let (primary_down, escape) =
        ui.input(|i| (i.pointer.primary_down(), i.key_pressed(egui::Key::Escape)));
    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    if escape {
        s.guide_find = None;
        ui.data_mut(|d| d.remove::<[P; 2]>(id));
        return;
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        let pressed = ui.input(|i| i.pointer.press_origin());
        if let Some(p) = pressed
            .or(response.interact_pointer_pos())
            .and_then(|q| unscreen(m, q))
        {
            current = Some([p, p]);
        }
    }
    let latest = ui.input(|i| i.pointer.latest_pos());
    if let (Some(c), Some(q)) = (current.as_mut(), latest) {
        if let Some(p) = unscreen(m, q) {
            c[1] = p;
        }
    }
    if !primary_down {
        if let Some(c) = current.take() {
            let long = screen(m, c[0]).distance(screen(m, c[1])) > 12.0;
            if long {
                lines.push(c);
            }
        }
    }
    // The edges, and where they run past the canvas, dashed.
    let ink = theme::ACCENT_SELECT;
    let reach = rect.size().length() / scale(m).max(1e-6);
    for l in lines.iter().chain(current.iter()) {
        painter.line_segment([screen(m, l[0]), screen(m, l[1])], Stroke::new(2.0, ink));
        let d = norm(sub(l[1], l[0]));
        let far = |k: f32| screen(m, [l[0][0] + d[0] * k, l[0][1] + d[1] * k]);
        painter.add(egui::Shape::dashed_line(
            &[far(-reach), far(reach)],
            Stroke::new(1.0, ink.gamma_multiply(0.6)),
            5.0,
            4.0,
        ));
    }
    if lines.len() >= 2 {
        match guide::meet(lines[0], lines[1]) {
            Some(at) => {
                let mut guides = s.doc.guides.clone();
                if let Some(g) = guides.current_mut() {
                    g.place_point(at, focal);
                }
                s.set_guides(guides, false);
                s.guide_find = None;
            }
            None => {
                // Parallel on the page: they never meet. Try again.
                lines.clear();
                s.guide_find = Some(lines);
                hint(
                    painter,
                    rect,
                    "Those edges are parallel on the page. Drag two that close in.",
                );
                ui.data_mut(|d| d.remove::<[P; 2]>(id));
                return;
            }
        }
    } else {
        let text = if lines.is_empty() {
            "Drag along an edge in your sketch that runs toward the point (1 of 2)   Esc: cancel"
        } else {
            "Now a second edge running toward the same point (2 of 2)   Esc: cancel"
        };
        hint(painter, rect, text);
        s.guide_find = Some(lines);
    }
    ui.data_mut(|d| match current {
        Some(c) => {
            d.insert_temp(id, c);
        }
        None => d.remove::<[P; 2]>(id),
    });
}

fn hint(painter: &egui::Painter, rect: Rect, text: &str) {
    painter.text(
        rect.center_top() + Vec2::new(0.0, 8.0),
        egui::Align2::CENTER_TOP,
        text,
        theme::dense(),
        theme::TEXT_PRIMARY,
    );
}

/// Where the line from the canvas's middle to `at` (off the canvas)
/// leaves `inner`.
fn edge_marker(inner: Rect, at: Pos2) -> Pos2 {
    let c = inner.center();
    let d = at - c;
    let tx = if d.x.abs() > 1e-3 {
        (inner.width() / 2.0) / d.x.abs()
    } else {
        f32::MAX
    };
    let ty = if d.y.abs() > 1e-3 {
        (inner.height() / 2.0) / d.y.abs()
    } else {
        f32::MAX
    };
    c + d * tx.min(ty).min(1.0)
}

/// A small arrow at the canvas's edge pointing at a point beyond it:
/// drag it to move that point.
fn paint_edge_marker(
    painter: &egui::Painter,
    inner: Rect,
    at: Pos2,
    fill: egui::Color32,
    ring: Stroke,
) {
    let p = edge_marker(inner, at);
    let d = (at - inner.center()).normalized();
    let side = Vec2::new(-d.y, d.x);
    let tip = p + d * 7.0;
    let pts = vec![tip, p - d * 5.0 + side * 6.0, p - d * 5.0 - side * 6.0];
    painter.add(egui::Shape::convex_polygon(pts, fill, ring));
}

/// The guide `start` with `handle` dragged from `grab` to `p`.
fn drag_to(
    start: &Guide,
    handle: Handle,
    grab: P,
    p: P,
    gain: f32,
    focal: f32,
    shift: bool,
) -> Guide {
    let mut g = start.clone();
    let (h, n) = start.basis();
    let delta = sub(p, grab);
    let delta = [delta[0] * gain, delta[1] * gain];
    match handle {
        Handle::Origin => {
            g.origin = [start.origin[0] + delta[0], start.origin[1] + delta[1]];
        }
        Handle::Horizon => {
            let k = dot(delta, n);
            g.origin = [start.origin[0] + n[0] * k, start.origin[1] + n[1] * k];
        }
        Handle::Rotate => {
            let v = sub(p, start.origin);
            let mut a = v[1].atan2(v[0]).to_degrees();
            if shift {
                a = (a / 15.0).round() * 15.0;
            } else if a.abs() < 1.5 {
                // A level horizon pulls: a nearly level one is level.
                a = 0.0;
            }
            g.angle = a;
        }
        Handle::Point(i) => {
            let (l, r, third) = start.resolved(focal);
            let follow = start.follow_lens && start.kind.follows_lens();
            match i {
                0 | 1 => {
                    let t = if i == 0 { l } else { r } + dot(delta, h);
                    // A point can't sit on the centre of vision.
                    let t = if t.abs() < 1.0 { t.signum() } else { t };
                    if i == 0 {
                        g.left = t;
                        g.right = r;
                    } else {
                        g.right = t;
                        g.left = if follow && start.kind == GuideKind::TwoPoint {
                            -focal * focal / t
                        } else {
                            l
                        };
                    }
                    if follow && start.kind == GuideKind::ThreePoint {
                        g.third = third;
                    }
                }
                _ => {
                    let v = third + dot(delta, n);
                    if follow {
                        g.left = l;
                        g.right = r;
                        g.set_third_for_lens(v, focal);
                    } else {
                        g.third = if v.abs() < 1.0 { v.signum() } else { v };
                    }
                }
            }
        }
        Handle::Radius => {
            let v = sub(p, start.origin);
            g.radius = dot(v, v).sqrt().max(10.0);
        }
        Handle::Tile => {
            let v = sub(p, start.origin);
            g.tile = [dot(v, h).abs().max(4.0), dot(v, n).abs().max(4.0)];
        }
        Handle::Turn => {
            let v = sub(p, start.origin);
            g.loop_width = (4.0 * dot(v, h).abs()).max(256.0);
        }
        Handle::Spacing => {
            let v = sub(p, start.origin);
            // The ruler's handle sits at its fifth (long) mark.
            let marks = if start.kind == GuideKind::Ruler {
                5.0
            } else {
                1.0
            };
            g.spacing = (dot(v, v).sqrt() / marks).max(2.0);
        }
    }
    g
}

/// The Guides tool's properties (D3.25: how, essentials, sections).
pub fn tool_ui(ui: &mut egui::Ui, s: &mut Session) {
    form::how(
        ui,
        "Drag the points on the canvas to line the guide up with your drawing. Lines you draw follow it.",
    );
    let focal = s.guide_focal();
    let (w, h) = (s.doc.settings.width as f32, s.doc.settings.height as f32);
    let mut guides = s.doc.guides.clone();

    // The list of guides: add and remove at the top right, as in the
    // palette and Timeline (D3.22); eyes in one column, full-row picks.
    ui.horizontal(|ui| {
        form::heading(ui, "Scene guides");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Right to left, so listed last to first.
            let current = guides.list.get(guides.current).map(|g| g.name.clone());
            let tip = current.as_ref().map_or_else(
                || "Remove guide".to_owned(),
                |name| format!("Remove {name}"),
            );
            if icons::button(ui, Icon::Minus, false, current.is_some(), &tip).clicked() {
                guides.list.remove(guides.current);
                guides.current = guides.current.min(guides.list.len().saturating_sub(1));
            }
            let add = icons::button(ui, Icon::Plus, false, true, "Add guide");
            egui::Popup::menu(&add)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                .show(|ui| {
                    ui.set_min_width(180.0);
                    for kind in GuideKind::ALL {
                        if ui
                            .button(kind.title())
                            .on_hover_text(kind.about())
                            .clicked()
                        {
                            guides.list.push(Guide::new(kind, w, h, focal));
                            guides.current = guides.list.len() - 1;
                            guides.shown = true;
                        }
                    }
                });
        });
    });
    if guides.list.is_empty() {
        // Every kind in view, so nobody has to find the + first.
        hint_text(ui, "No guides yet. Pick one to add:");
        ui.horizontal_wrapped(|ui| {
            for kind in GuideKind::ALL {
                if ui
                    .button(kind.title())
                    .on_hover_text(kind.about())
                    .clicked()
                {
                    guides.list.push(Guide::new(kind, w, h, focal));
                    guides.current = 0;
                    guides.shown = true;
                }
            }
        });
    }
    for (i, g) in guides.list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let (icon, tip) = if g.shown {
                (Icon::Eye, format!("Hide {}", g.name))
            } else {
                (Icon::EyeOff, format!("Show {}", g.name))
            };
            if icons::button(ui, icon, false, true, &tip).clicked() {
                g.shown = !g.shown;
            }
            if list_row(ui, i == guides.current, &g.name).clicked() {
                guides.current = i;
            }
        });
    }

    if let Some(g) = guides.list.get_mut(guides.current) {
        guide_settings(ui, g, focal, (w, h), s);
    }

    form::section(ui, "guides-drawing", "Drawing with guides", true, |ui| {
        form::toggle(
            ui,
            &mut guides.snap,
            "Snap lines to guides",
            Some("A line follows the guide direction closest to where it starts heading."),
        );
        form::toggle(
            ui,
            &mut guides.locked,
            "Lock points",
            Some("So a stray click can't move a guide while you draw."),
        );
        form::toggle(ui, &mut guides.shown, "Show guides", None);
        form::row(ui, "Centre lines", None, |ui| {
            widgets::checkbox(ui, &mut guides.centre_lines[0], "Across");
            widgets::checkbox(ui, &mut guides.centre_lines[1], "Down");
        });
    });

    let open = ui.make_persistent_id("guides-open");
    if guides != s.doc.guides {
        s.set_guides(guides, true);
        ui.data_mut(|d| d.insert_temp(open, true));
    }

    // The Camera's lens, which shapes the perspective (D: what changes
    // perspective is reachable here).
    form::section(ui, "guides-camera", "Camera lens", false, |ui| {
        let mut fov = s.doc.camera_fov.at(s.frame);
        let mut lens = s.doc.camera.lens;
        crate::views::node::lens_settings(ui, &mut fov, &mut lens);
        if (fov - s.doc.camera_fov.at(s.frame)).abs() > 1e-4 || lens != s.doc.camera.lens {
            s.set_camera_lens(fov, lens);
            ui.data_mut(|d| d.insert_temp(open, true));
        }
        hint_text(
            ui,
            "Two- and three-point guides that keep square corners follow this lens. The lens \
             bends the picture after you draw, so draw straight lines on straight guides.",
        );
    });
    // One undo step per slider drag or edit.
    if ui.data(|d| d.get_temp::<bool>(open).unwrap_or(false)) && !ui.input(|i| i.pointer.any_down())
    {
        s.end_gesture();
        ui.data_mut(|d| d.remove::<bool>(open));
    }
}

/// A full-width list row with its name at the leading edge, like the
/// palette's and Layers' rows (D6.10 Row).
fn list_row(ui: &mut egui::Ui, selected: bool, name: &str) -> egui::Response {
    let (rect, row) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), theme::ROW),
        egui::Sense::click(),
    );
    row.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
    if selected {
        ui.painter()
            .rect_filled(rect, theme::RADIUS_CONTROL, ui.visuals().selection.bg_fill);
    } else if row.hovered() {
        ui.painter().rect_filled(
            rect,
            theme::RADIUS_CONTROL,
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
    }
    theme::focus_ring(ui, &row);
    ui.painter().text(
        rect.left_center() + Vec2::new(8.0, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
        theme::body(),
        theme::TEXT_PRIMARY,
    );
    row
}

fn hint_text(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::dense())
            .color(theme::TEXT_SECONDARY),
    );
}

/// The current guide's own settings.
fn guide_settings(
    ui: &mut egui::Ui,
    g: &mut Guide,
    focal: f32,
    (width, height): (f32, f32),
    s: &mut Session,
) {
    form::heading(ui, "This guide");
    if matches!(
        g.kind,
        GuideKind::OnePoint | GuideKind::TwoPoint | GuideKind::ThreePoint
    ) {
        let mut finding = s.guide_find.is_some();
        form::actions(ui, |ui| {
            widgets::toggle_button(ui, &mut finding, "Find a point from lines").on_hover_text(
                "Drag along two edges in your sketch that run toward a vanishing point; the nearest point moves to where they meet.",
            );
        });
        if finding != s.guide_find.is_some() {
            s.guide_find = finding.then(Vec::new);
        }
    }
    let mut kind = g.kind;
    form::row(ui, "Type", Some(g.kind.about()), |ui| {
        egui::ComboBox::from_id_salt("guide-kind")
            .selected_text(kind.title())
            .show_ui(ui, |ui| {
                for k in GuideKind::ALL {
                    ui.selectable_value(&mut kind, k, k.title())
                        .on_hover_text(k.about());
                }
            });
    });
    if kind != g.kind {
        // A new type in the same place, keeping a name the artist gave it.
        let name = if g.name == g.kind.title() {
            kind.title().to_owned()
        } else {
            g.name.clone()
        };
        *g = Guide {
            name,
            origin: g.origin,
            angle: g.angle,
            shown: g.shown,
            ..Guide::new(kind, width, height, focal)
        };
    }
    hint_text(ui, g.kind.about());
    form::row(ui, "Name", None, |ui| {
        ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(140.0));
    });
    // Counterclockwise is positive, as the canvas shows it while turning.
    // `+ 0.0` keeps a level horizon from reading -0.0°.
    let mut turn = -g.angle + 0.0;
    if form::slider_row(
        ui,
        if g.kind.has_horizon() {
            "Horizon angle"
        } else {
            "Angle"
        },
        Some("Drag the round handle on the canvas, or set it here."),
        egui::Slider::new(&mut turn, -90.0..=90.0)
            .fixed_decimals(1)
            .suffix("°"),
    )
    .changed()
    {
        g.angle = -turn;
    }
    if g.angle != 0.0 {
        form::actions(ui, |ui| {
            if ui
                .button("Level the horizon")
                .on_hover_text("Turn it back to level, keeping the points.")
                .clicked()
            {
                g.angle = 0.0;
            }
        });
    }
    match g.kind {
        GuideKind::TwoPoint | GuideKind::ThreePoint => {
            if g.kind == GuideKind::ThreePoint {
                let mut down = g.third >= 0.0;
                if form::choice(
                    ui,
                    "Looking",
                    Some("Down: verticals meet below (bird's eye). Up: above (worm's eye)."),
                    &mut down,
                    &[(true, "Down"), (false, "Up")],
                ) {
                    g.third = g.third.abs() * if down { 1.0 } else { -1.0 };
                }
            }
            let was = g.follow_lens;
            form::toggle(
                ui,
                &mut g.follow_lens,
                "Square corners",
                Some("For the Camera's lens: moving one point swings the others, so boxes stay square."),
            );
            if g.follow_lens && !was {
                // Take on the lens from where the points are now.
                let (l, r, t) = g.resolved(focal);
                (g.left, g.right, g.third) = (l, r, t);
            }
            if !g.follow_lens {
                match g.implied_focal(focal) {
                    Some(f) => {
                        let fov = guide::fov_of_focal(width, f);
                        let mm = symphony_core::camera::mm_of_fov(fov);
                        form::value(ui, "Lens", &format!("{mm:.0} mm ({fov:.0}°)"));
                        form::actions(ui, |ui| {
                            if ui
                                .button("Use this lens on the Camera")
                                .on_hover_text(
                                    "Sets the Camera's field of view to match these points.",
                                )
                                .clicked()
                            {
                                let lens = s.doc.camera.lens;
                                s.set_camera_lens(fov.clamp(6.0, 150.0), lens);
                                s.end_gesture();
                            }
                        });
                    }
                    None => form::value(ui, "Lens", "No lens makes these corners square"),
                }
            }
        }
        GuideKind::Grid => {
            form::slider_row(
                ui,
                "Cell size",
                None,
                egui::Slider::new(&mut g.spacing, 4.0..=400.0)
                    .logarithmic(true)
                    .fixed_decimals(0)
                    .suffix(" px"),
            );
        }
        GuideKind::Isometric => {
            form::slider_row(
                ui,
                "Cell size",
                None,
                egui::Slider::new(&mut g.spacing, 4.0..=400.0)
                    .logarithmic(true)
                    .fixed_decimals(0)
                    .suffix(" px"),
            );
            form::choice(
                ui,
                "Angle",
                Some("True isometric is 30°; pixel-art games use 26.57° (two across, one up)."),
                &mut g.iso_angle,
                &[(30.0, "30°"), (26.565, "2:1 game")],
            );
        }
        GuideKind::Ruler => {
            form::slider_row(
                ui,
                "Marks every",
                Some("Drag the round handle on the ruler: every fifth mark is longer."),
                egui::Slider::new(&mut g.spacing, 2.0..=400.0)
                    .logarithmic(true)
                    .fixed_decimals(0)
                    .suffix(" px"),
            );
        }
        GuideKind::Panorama | GuideKind::VerticalPan | GuideKind::Fisheye => {
            form::slider_row(
                ui,
                "Bend",
                Some("Drag the outer points on the canvas: closer bends lines more."),
                egui::Slider::new(&mut g.radius, 50.0..=8000.0)
                    .logarithmic(true)
                    .fixed_decimals(0)
                    .suffix(" px"),
            );
        }
        GuideKind::Symmetry => {
            form::choice(
                ui,
                "Mirror",
                Some("Across: left to right. Down: top to bottom. Quarters: both. Around: turned copies, as a kaleidoscope."),
                &mut g.mirror,
                &[
                    (Mirror::Across, "Across"),
                    (Mirror::Down, "Down"),
                    (Mirror::Quarters, "Quarters"),
                    (Mirror::Radial, "Around"),
                ],
            );
            if g.mirror == Mirror::Radial {
                let mut copies = g.copies as f32;
                if form::slider_row(
                    ui,
                    "Copies",
                    Some("How many times the line goes around the centre."),
                    egui::Slider::new(&mut copies, 2.0..=32.0).fixed_decimals(0),
                )
                .changed()
                {
                    g.copies = copies.round() as u32;
                }
                form::toggle(
                    ui,
                    &mut g.mirrored,
                    "Mirror each copy",
                    Some("A kaleidoscope: each turned copy is mirrored too."),
                );
            }
        }
        GuideKind::Pattern => {
            form::slider_row(
                ui,
                "Tile width",
                Some("Or drag the round handle at the tile's corner."),
                egui::Slider::new(&mut g.tile[0], 8.0..=2000.0)
                    .logarithmic(true)
                    .fixed_decimals(0)
                    .suffix(" px"),
            );
            form::slider_row(
                ui,
                "Tile height",
                None,
                egui::Slider::new(&mut g.tile[1], 8.0..=2000.0)
                    .logarithmic(true)
                    .fixed_decimals(0)
                    .suffix(" px"),
            );
            form::choice(
                ui,
                "Repeat",
                Some("Half drop: every other column drops half a tile. Brick: every other row slides half."),
                &mut g.repeat,
                &[
                    (Repeat::Grid, "Grid"),
                    (Repeat::HalfDrop, "Half drop"),
                    (Repeat::Brick, "Brick"),
                ],
            );
            form::toggle(
                ui,
                &mut g.fill,
                "Fill the stage",
                Some("Copies cover the whole stage. Off: only the tiles around, enough to make the tile join."),
            );
        }
        GuideKind::Loop => {
            form::slider_row(
                ui,
                "Full turn",
                Some("How wide 360° is. Drag the round handle a quarter turn along."),
                egui::Slider::new(&mut g.loop_width, 512.0..=40000.0)
                    .logarithmic(true)
                    .fixed_decimals(0)
                    .suffix(" px"),
            );
            hint_text(
                ui,
                "Draw past a seam and the line carries on at the other end, so the turn joins. Pan the Camera one full turn to loop it.",
            );
        }
        GuideKind::OnePoint => {}
    }
    if g.kind.copies_lines() {
        form::toggle(
            ui,
            &mut g.copy_lines,
            "Copy lines",
            Some("Lines you draw are copied by this guide while it's shown."),
        );
    }
    let mut lines = g.density as f32;
    let fans = !matches!(
        g.kind,
        GuideKind::Grid
            | GuideKind::Isometric
            | GuideKind::Ruler
            | GuideKind::Symmetry
            | GuideKind::Pattern
    );
    if fans
        && form::slider_row(
            ui,
            "Lines",
            Some("How many guide lines fan out."),
            egui::Slider::new(&mut lines, 4.0..=48.0).fixed_decimals(0),
        )
        .changed()
    {
        g.density = lines.round() as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_point() -> (Guide, f32) {
        let f = guide::focal_of_fov(1920.0, 60.0);
        (Guide::new(GuideKind::TwoPoint, 1920.0, 1080.0, f), f)
    }

    #[test]
    fn dragging_a_point_keeps_the_horizon_level() {
        let (g, f) = two_point();
        let vp = g.vanishing_points(f)[0];
        let moved = drag_to(
            &g,
            Handle::Point(0),
            vp,
            [vp[0] + 200.0, vp[1] + 90.0],
            1.0,
            f,
            false,
        );
        let after = moved.vanishing_points(f);
        assert_eq!(moved.angle, 0.0);
        assert!((after[0][1] - g.origin[1]).abs() < 1e-3);
        assert!((after[0][0] - (vp[0] + 200.0)).abs() < 1e-2);
    }

    #[test]
    fn a_followed_lens_swings_the_other_point() {
        let (g, f) = two_point();
        let vp = g.vanishing_points(f)[1];
        let moved = drag_to(
            &g,
            Handle::Point(1),
            vp,
            [vp[0] + 600.0, vp[1]],
            1.0,
            f,
            false,
        );
        let (l, r, _) = moved.resolved(f);
        assert!((l * r + f * f).abs() < 1e-2 * f * f, "{l} {r}");
        assert!(r > g.right && l > g.left, "the other point comes in");
    }

    #[test]
    fn a_nearly_level_horizon_settles_level() {
        let (g, f) = two_point();
        let o = g.origin;
        let turned = drag_to(
            &g,
            Handle::Rotate,
            o,
            [o[0] + 100.0, o[1] + 1.5],
            1.0,
            f,
            false,
        );
        assert_eq!(turned.angle, 0.0);
        let steep = drag_to(
            &g,
            Handle::Rotate,
            o,
            [o[0] + 100.0, o[1] + 22.0],
            1.0,
            f,
            true,
        );
        assert_eq!(steep.angle, 15.0);
    }

    #[test]
    fn adding_a_guide_undoes_in_one_step() {
        let mut s = Session::new_scene();
        s.add_guide(GuideKind::ThreePoint);
        assert_eq!(s.doc.guides.list.len(), 1);
        s.undo();
        assert!(s.doc.guides.list.is_empty());
    }
}
