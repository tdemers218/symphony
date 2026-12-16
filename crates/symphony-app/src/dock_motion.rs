//! Animate the one view that was dropped, never the neighbours reflowing around it.
use crate::workspace::{View, Workspace};
use eframe::egui::{self, Context, Rect};
use symphony_ui::{
    motion::{self, Motion},
    theme,
};

#[derive(Clone, Copy)]
struct Landing {
    workspace: Workspace,
    view: View,
    from: Rect,
    at: f64,
}

fn id() -> egui::Id {
    egui::Id::unique("symphony-dock-landing")
}

pub fn start(ctx: &Context, workspace: Workspace, view: View, from: Rect) {
    if !motion::enabled(ctx) || !from.is_finite() || !from.is_positive() {
        return;
    }
    let at = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        d.insert_temp(
            id(),
            Landing {
                workspace,
                view,
                from,
                at,
            },
        )
    });
    ctx.request_repaint();
}

fn active(ctx: &Context, ws: Workspace) -> Option<(Landing, f32)> {
    let landing = ctx.data(|d| d.get_temp::<Landing>(id()))?;
    let (now, interrupted) = ctx.input(|i| (i.time, i.pointer.any_pressed()));
    let t = ((now - landing.at) / Motion::Settle.seconds()) as f32;
    if t >= 1. || interrupted || !motion::enabled(ctx) || ws != landing.workspace {
        ctx.data_mut(|d| d.remove::<Landing>(id()));
        None
    } else {
        Some((landing, t.max(0.)))
    }
}

/// Move the paint only. The pane lays out once at its final size and input
/// hits the final controls immediately, even during a rapid second drag.
pub fn body(ui: &mut egui::Ui, ws: Workspace, view: View, draw: impl FnOnce(&mut egui::Ui)) {
    let Some((landing, t)) = active(ui.ctx(), ws).filter(|(l, _)| l.view == view) else {
        return draw(ui);
    };
    // A canvas can contain huge shared meshes and GPU callbacks. Leave
    // it at its final coordinates and crossfade without copying its paint.
    if matches!(
        view,
        View::Camera | View::Drawing | View::Multiplane | View::Reference | View::Node
    ) {
        ui.multiply_opacity(0.36 + 0.64 * Motion::Appear.ease(t * 1.4));
        return draw(ui);
    }
    let layer = ui.layer_id();
    let first = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
    draw(ui);
    let end = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id().with(landing.view),
            PaintSpan {
                layer,
                pass,
                indices: first.0..end.0,
            },
        )
    });
}

#[derive(Clone)]
struct PaintSpan {
    layer: egui::LayerId,
    pass: u64,
    indices: std::ops::Range<usize>,
}

pub fn paint(ctx: &Context, ws: Workspace, layout: &egui_dock::DockState<View>) {
    let Some((landing, t)) = active(ctx, ws) else {
        return;
    };
    let Some(path) = layout.find_tab(&landing.view) else {
        return;
    };
    let Ok(leaf) = layout.leaf(path.node_path()) else {
        return;
    };
    ctx.request_repaint();
    let to = leaf.rect();
    if leaf.active != path.tab || !to.is_positive() || !to.is_finite() {
        return;
    }
    let pass = ctx.cumulative_pass_nr();
    let span = ctx
        .data(|d| d.get_temp::<PaintSpan>(id().with(landing.view)))
        .filter(|s| s.pass == pass);
    // Limit the follow-through on a large monitor without flattening the
    // curve as the panel passes its destination.
    let p = Motion::Settle.ease(t);
    let travel = landing
        .from
        .min
        .distance(to.min)
        .max(landing.from.max.distance(to.max))
        .max(1.);
    let p = if p > 1. {
        1. + 6. / travel * ((p - 1.) * travel / 6.).tanh()
    } else {
        p
    };
    let rect = Rect::from_min_max(
        landing.from.min.lerp(to.min, p),
        landing.from.max.lerp(to.max, p),
    );
    let offset = rect.min - to.min;
    if offset.length_sq() < 0.01 {
        return;
    }
    let painter = ctx
        .layer_painter(egui::LayerId::new(egui::Order::Foreground, id()))
        .with_clip_rect(crate::floating_window_bounds(ctx));
    let fade = 1. - t * t;
    let cover = (1. - t / 0.85).clamp(0., 1.);
    // The destination tab already owns the title on release. Only carry
    // the body to it, with no second caption or empty travelling outline.
    let Some(span) = span else {
        return;
    };
    let surface = (cover * 3.5).min(1.);
    let alpha = 0.98 * surface;
    painter.rect(
        rect,
        theme::GLASS_RADIUS,
        theme::BG_PANEL.gamma_multiply(alpha),
        egui::Stroke::new(1.5, theme::ACCENT_SELECT.gamma_multiply(0.75 * fade)),
        egui::StrokeKind::Inside,
    );
    // Transfer only this tab's paint commands. No second UI pass, texture
    // capture or event surface. Keep clips inside the moving glass.
    let clip = rect.shrink(2.).intersect(painter.clip_rect());
    ctx.graphics_mut(|g| {
        let list = g.entry(span.layer);
        let mut shapes = Vec::with_capacity(span.indices.len());
        for i in span.indices {
            list.mutate_shape(egui::layers::ShapeIdx(i), |item| {
                let bounds = item.clip_rect.translate(offset).intersect(clip);
                let mut shape = std::mem::replace(&mut item.shape, egui::Shape::Noop);
                if bounds.is_positive() {
                    shape.translate(offset);
                    shapes.push((bounds, shape));
                }
            });
        }
        let overlay = g.entry(painter.layer_id());
        for (bounds, shape) in shapes {
            overlay.add(bounds, shape);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Event, PointerButton};
    use egui_dock::{DockArea, DockState, TabViewer};

    #[derive(Default)]
    struct Viewer {
        handle: Option<Rect>,
        camera: Option<Rect>,
        moved: usize,
        colour_body: Option<Rect>,
        landing: Option<(View, Rect)>,
    }
    impl TabViewer for Viewer {
        type Tab = View;
        fn id(&mut self, v: &mut View) -> egui::Id {
            egui::Id::unique(*v)
        }
        fn title(&mut self, v: &mut View) -> egui::WidgetText {
            v.title().into()
        }
        fn on_tab_button(&mut self, v: &mut View, r: &egui::Response) {
            if *v == View::Camera {
                self.camera = Some(r.rect);
            }
            if *v == View::Colour {
                self.handle = Some(r.rect);
            }
        }
        fn on_tab_move(&mut self, ctx: &Context, v: &View, from: Rect) {
            self.moved += 1;
            start(ctx, Workspace::Default, *v, from);
        }
        fn ui(&mut self, ui: &mut egui::Ui, v: &mut View) {
            if *v == View::Colour {
                assert!(
                    self.colour_body.replace(ui.max_rect()).is_none(),
                    "duplicate colour view"
                );
            }
            body(ui, Workspace::Default, *v, |ui| {
                ui.label(v.title());
            });
        }
    }

    #[test]
    fn tab_drag_reverses_before_committing() {
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(850., 450.))
            .with_step_dt(1. / 60.)
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (dock, viewer)| {
                    viewer.colour_body = None;
                    DockArea::new(dock)
                        .style(theme::dock_style(ui.style()))
                        .show_inside(ui, viewer);
                },
                (
                    DockState::new(vec![View::Colour, View::Drawing, View::Camera]),
                    Viewer::default(),
                ),
            );
        h.run_steps(5);
        let a = h.state().1.handle.unwrap().center();
        let b = h.state().1.camera.unwrap().center();
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.input_mut().events.push(Event::PointerMoved(a));
        h.run_steps(2);
        h.input_mut().events.push(button(a, true));
        h.run_steps(2);
        for pos in [b, a, b] {
            h.input_mut().events.push(Event::PointerMoved(pos));
            h.run_steps(16);
            assert_eq!(h.state().0.find_tab(&View::Colour).unwrap().tab.0, 0);
        }
        h.input_mut().events.push(button(b, false));
        h.run_steps(3);
        assert_eq!(h.state().0.find_tab(&View::Colour).unwrap().tab.0, 2);
        assert_eq!(h.state().1.moved, 0);
    }

    #[test]
    fn redock_single_floating_panel() {
        for (split, edge) in [(true, false), (false, false), (true, true)] {
            for animated in [true, false] {
                let mut dock = DockState::new(vec![View::Camera]);
                let floating = dock.add_window(vec![View::Colour]);
                dock.get_window_state_mut(floating)
                    .unwrap()
                    .set_position(pos2(25., 80.))
                    .set_size(vec2(220., 270.));
                let mut h = egui_kittest::Harness::builder()
                    .with_size(vec2(1000., 650.))
                    .with_step_dt(1.0 / 60.0)
                    .with_accessibility_check(false)
                    .build_ui_state(
                        move |ui, (dock, viewer)| {
                            if motion::enabled(ui.ctx()) != animated {
                                theme::set_motion(ui.ctx(), animated);
                            }
                            viewer.colour_body = None;
                            DockArea::new(dock)
                                .style(theme::dock_style(ui.style()))
                                .show_inside(ui, viewer);
                            paint(ui.ctx(), Workspace::Default, dock);
                            viewer.landing =
                                active(ui.ctx(), Workspace::Default).map(|(l, _)| (l.view, l.from));
                        },
                        (dock, Viewer::default()),
                    );
                h.run_steps(6);
                let at = h.state().1.handle.unwrap().center();
                let rect = |layout: &DockState<View>, v| {
                    layout
                        .leaf(layout.find_tab(&v).unwrap().node_path())
                        .unwrap()
                        .rect()
                };
                let source = rect(&h.state().0, View::Colour);
                let mut target = rect(&h.state().0, View::Camera).center();
                let style = theme::dock_style(&egui::Style::default());
                if split {
                    target.x += style.overlay.max_button_size + style.overlay.button_spacing;
                }
                if edge {
                    target.x = 975.;
                }
                let button = |pos, pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                h.input_mut()
                    .events
                    .extend([Event::PointerMoved(at), button(at, true)]);
                h.run_steps(2);
                for i in 1..=12 {
                    h.input_mut()
                        .events
                        .push(Event::PointerMoved(at.lerp(target, i as f32 / 12.)));
                    h.run_steps(1);
                }
                let width = |dock: &DockState<View>| {
                    dock.leaf(dock.find_tab(&View::Camera).unwrap().node_path())
                        .unwrap()
                        .viewport
                        .width()
                };
                h.run_steps(2);
                if split && !edge {
                    assert!(width(&h.state().0) > 970.);
                    // Leave before the delay, then return. The old timer
                    // must not cause an immediate resize on re-entry.
                    h.input_mut()
                        .events
                        .push(Event::PointerMoved(pos2(500., 325.)));
                    h.run_steps(8);
                    assert!(width(&h.state().0) > 970.);
                    h.input_mut().events.push(Event::PointerMoved(target));
                    h.run_steps(4);
                    assert!(width(&h.state().0) > 970.);
                    h.run_steps(6);
                }
                if split && !edge && animated {
                    assert!(
                        (510.0..980.0).contains(&width(&h.state().0)),
                        "{}",
                        width(&h.state().0)
                    );
                }
                if edge {
                    assert!(width(&h.state().0) > 900.);
                    h.run_steps(20);
                    assert!(width(&h.state().0) < 550.);
                    h.input_mut()
                        .events
                        .push(Event::PointerMoved(pos2(760., 330.)));
                    h.run_steps(20);
                    assert!(width(&h.state().0) > 900.);
                    h.input_mut().events.push(Event::PointerMoved(target));
                }
                h.run_steps(24);
                assert_eq!(width(&h.state().0) < 550., split);
                assert_eq!(h.state().1.moved, 0);
                let moving = h.state().1.colour_body.unwrap();
                assert!(moving.left() > source.right(), "{moving:?}");
                assert!(moving.top() > target.y && moving.top() - target.y < 50.);
                h.input_mut().events.push(button(target, false));
                h.run_steps(2);
                let (dock, viewer) = h.state();
                let path = dock.find_tab(&View::Colour).unwrap();
                assert!(
                    path.surface.is_main(),
                    "{at:?} -> {target:?} split={split} moves={}",
                    viewer.moved
                );
                assert_eq!(
                    dock.leaf(path.node_path()).unwrap().tabs.len(),
                    if split { 1 } else { 2 }
                );
                assert_eq!(viewer.moved, 1);
                if animated {
                    let (view, from) = viewer.landing.unwrap();
                    assert_eq!(view, View::Colour);
                    assert!(from.contains(target), "{from:?} at {target:?}");
                    assert_eq!(from.size(), source.size());
                    assert_ne!(from.min, source.min);
                } else {
                    assert!(viewer.landing.is_none());
                }
                if !split && animated {
                    h.input_mut().events.push(button(target, true));
                    h.run_steps(1);
                    assert!(h.state().1.landing.is_none());
                }
                // As long as the landing's spring takes to rest, at 60 fps.
                let frames = (Motion::Settle.seconds() * 60.0).ceil() as usize + 4;
                h.run_steps(frames);
                assert!(h.state().1.landing.is_none());
            }
        }
    }
}
