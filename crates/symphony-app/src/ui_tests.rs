//! UI tests: drive the real Camera view with simulated pen input, the way
//! an artist would, and check the scene that results. These catch bugs in
//! the wiring between input, tools and the document that unit tests of
//! each part can't see.

use eframe::egui::{self, Pos2, Vec2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use symphony_core::stroke::{ArtLayer, StrokeKind};
use symphony_pen::{PenSample, Phase, Tool as PenTool};

use crate::keymap::Profile;
use crate::session::{Session, Tool};
use crate::views::camera::{self, CanvasState};

pub struct Rig {
    pub s: Session,
    pub canvas: CanvasState,
    samples: Vec<PenSample>,
    profile: Profile,
}

pub fn rig() -> Harness<'static, Rig> {
    rig_in(Profile::Harmony)
}

pub fn rig_in(profile: Profile) -> Harness<'static, Rig> {
    let mut s = Session::new_scene();
    s.animate = false;
    let rig = Rig {
        s,
        canvas: CanvasState::default(),
        samples: Vec::new(),
        profile,
    };
    let mut h = Harness::builder()
        .with_size(Vec2::new(1000.0, 700.0))
        .build_ui_state(
            |ui, r: &mut Rig| {
                let samples = std::mem::take(&mut r.samples);
                camera::ui(ui, &mut r.s, &mut r.canvas, &samples, false, r.profile);
            },
            rig,
        );
    h.run_steps(2);
    h
}

fn sample(p: Pos2, phase: Phase, pressure: f32, tool: PenTool) -> PenSample {
    PenSample {
        x: p.x as f64,
        y: p.y as f64,
        pressure,
        tilt_x: 0.0,
        tilt_y: 0.0,
        rotation: 0.0,
        tangential: 0.0,
        phase,
        tool,
        buttons: 0,
        time: 0.0,
    }
}

/// Drag through scene points with the current tool (or the pen's eraser
/// end when `tool` is `PenTool::Eraser`), one frame per point.
pub fn drag(h: &mut Harness<'static, Rig>, scene: &[(f32, f32)], pressure: f32, tool: PenTool) {
    let n = scene.len();
    for (i, &(x, y)) in scene.iter().enumerate() {
        let p = h.state().canvas.to_screen(x, y);
        let phase = match i {
            0 => Phase::Down,
            _ if i + 1 == n => Phase::Up,
            _ => Phase::Move,
        };
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.state_mut().samples.push(sample(p, phase, pressure, tool));
        h.step();
    }
    h.run_steps(2);
}

/// A straight line of `steps` points from a to b.
pub fn line(a: (f32, f32), b: (f32, f32), steps: usize) -> Vec<(f32, f32)> {
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        })
        .collect()
}

pub fn click(h: &mut Harness<'static, Rig>, x: f32, y: f32) {
    drag(h, &[(x, y), (x, y)], 1.0, PenTool::Pen);
}

/// The strokes of the drawing at frame 1 of layer `layer`.
pub fn strokes(h: &Harness<'static, Rig>, layer: usize) -> Vec<symphony_core::stroke::Stroke> {
    let s = &h.state().s;
    s.doc
        .exposed(layer, 1)
        .and_then(|d| s.doc.drawings.get(&d))
        .map(|d| d.strokes.clone())
        .unwrap_or_default()
}

pub fn fills(h: &Harness<'static, Rig>, layer: usize) -> Vec<symphony_core::stroke::Fill> {
    let s = &h.state().s;
    s.doc
        .exposed(layer, 1)
        .and_then(|d| s.doc.drawings.get(&d))
        .map(|d| d.fills.clone())
        .unwrap_or_default()
}

/// A closed square drawn with the brush, from (x0,y0) to (x1,y1).
pub fn draw_square(h: &mut Harness<'static, Rig>, x0: f32, y0: f32, x1: f32, y1: f32) {
    h.state_mut().s.tool = Tool::Brush;
    let mut pts = line((x0, y0), (x1, y0), 8);
    pts.extend(line((x1, y0), (x1, y1), 8));
    pts.extend(line((x1, y1), (x0, y1), 8));
    pts.extend(line((x0, y1), (x0, y0), 8));
    drag(h, &pts, 1.0, PenTool::Pen);
}

#[test]
fn drawing_a_stroke_adds_one_brush_stroke() {
    let mut h = rig();
    h.state_mut().s.tool = Tool::Brush;
    drag(
        &mut h,
        &line((-100.0, 0.0), (100.0, 0.0), 20),
        1.0,
        PenTool::Pen,
    );
    let st = strokes(&h, 0);
    assert_eq!(st.len(), 1);
    assert_eq!(st[0].kind, StrokeKind::Brush);
    assert_eq!(st[0].art, ArtLayer::LineArt);
    assert!(st[0].points.len() >= 2);
    // The line ends where the pen lifted (it used to stop short).
    let end = st[0].points.last().unwrap();
    assert!((end.x - 100.0).abs() < 0.5 && end.y.abs() < 0.5, "{end:?}");
}

#[test]
fn brush_size_is_fixed_to_the_drawing_by_default() {
    let mut h = rig();
    let size = h.state().s.brush.max_width;
    h.state_mut().canvas.set_zoom(2.0);
    h.run_steps(2);
    h.state_mut().s.tool = Tool::Brush;
    drag(
        &mut h,
        &line((-50.0, 0.0), (50.0, 0.0), 10),
        1.0,
        PenTool::Pen,
    );
    let st = strokes(&h, 0);
    // Width in drawing units equals the setting, whatever the zoom.
    assert!(
        (st[0].max_width - size).abs() < 0.01,
        "{} vs {size}",
        st[0].max_width
    );

    // With "Brush size follows zoom", sizes are screen points: the line's
    // width in the drawing is the size divided by the on-screen scale.
    h.state_mut().s.size_follows_zoom = true;
    let c = &h.state().canvas;
    let screen_per_scene = c.to_screen(100.0, 0.0).distance(c.to_screen(0.0, 0.0)) / 100.0;
    drag(
        &mut h,
        &line((-50.0, 40.0), (50.0, 40.0), 10),
        1.0,
        PenTool::Pen,
    );
    let want = size / screen_per_scene;
    let st = strokes(&h, 0);
    assert!(
        (st[1].max_width - want).abs() < 0.05,
        "{} vs {want}",
        st[1].max_width
    );
    // Zooming in further makes newly drawn lines finer in the drawing.
    h.state_mut().canvas.set_zoom(4.0);
    h.run_steps(2);
    drag(
        &mut h,
        &line((-30.0, 10.0), (30.0, 10.0), 10),
        1.0,
        PenTool::Pen,
    );
    let st = strokes(&h, 0);
    assert!(
        (st[2].max_width - want / 2.0).abs() < 0.05,
        "{} vs {}",
        st[2].max_width,
        want / 2.0
    );
}

#[test]
fn painting_inside_a_closed_shape_fills_it() {
    let mut h = rig();
    draw_square(&mut h, -100.0, -100.0, 100.0, 100.0);
    h.state_mut().s.tool = Tool::Paint;
    click(&mut h, 0.0, 0.0);
    let f = fills(&h, 0);
    let st = strokes(&h, 0);
    assert_eq!(
        f.len(),
        1,
        "one painted zone; notice {:?}; ends {:?} {:?}",
        h.state().s.notice,
        st.first().map(|s| s.points[0]),
        st.first().and_then(|s| s.points.last().copied())
    );
    assert!(f[0].contains(0.0, 0.0));
    assert!(!f[0].contains(150.0, 0.0));
}

/// Drag the eraser (the Eraser tool, full pressure) along a line.
fn erase_line(h: &mut Harness<'static, Rig>, a: (f32, f32), b: (f32, f32)) {
    h.state_mut().s.tool = Tool::Eraser;
    drag(h, &line(a, b, 6), 1.0, PenTool::Pen);
}

fn brush_line(h: &mut Harness<'static, Rig>, a: (f32, f32), b: (f32, f32)) {
    h.state_mut().s.tool = Tool::Brush;
    drag(h, &line(a, b, 20), 1.0, PenTool::Pen);
}

#[test]
fn paint_presets_belong_to_pixel_only() {
    use crate::views::panels::{presets_for_kind, BrushKind};
    let presets = crate::presets::Presets::default();
    for kind in BrushKind::ALL {
        let list = presets_for_kind(&presets.brush, kind);
        for name in ["Airbrush", "Watercolour Wash", "Watercolour Bloom", "Smear"] {
            assert_eq!(
                list.iter().any(|p| p.name == name),
                kind == BrushKind::Pixel
            );
        }
    }
}

#[test]
fn lasso_fills_on_the_move_event_before_lift() {
    let mut h = rig();
    let s = &mut h.state_mut().s;
    s.tool = Tool::Brush;
    s.lasso_fill = true;
    s.brush.smoothing = 0.;
    for (i, (x, y)) in [(-80., -80.), (80., -80.), (80., 80.), (-80., 80.)]
        .into_iter()
        .enumerate()
    {
        let p = h.state().canvas.to_screen(x, y);
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.state_mut().samples.push(sample(
            p,
            if i == 0 { Phase::Down } else { Phase::Move },
            1.,
            PenTool::Pen,
        ));
        h.step();
        if i >= 2 {
            assert!(h.output().shapes.iter().any(|item|matches!(&item.shape,egui::Shape::Vec(parts)
             if parts.iter().any(|part|matches!(part,egui::Shape::Mesh(m) if m.indices.len()==(i-1)*3 && m.vertices.iter().any(|v|v.pos.distance(p)<1.))))));
            assert!(strokes(&h, 0).is_empty());
        }
    }
}

#[test]
fn lasso_fill_hole_and_crossings() {
    let mut h = rig();
    let s = &mut h.state_mut().s;
    s.tool = Tool::Brush;
    s.lasso_fill = true;
    s.brush.smoothing = 0.;
    let outer = [
        (-100., -100.),
        (100., -100.),
        (100., 100.),
        (-100., 100.),
        (-100., -100.),
    ];
    let inner = [
        (-40., -40.),
        (40., -40.),
        (40., 40.),
        (-40., 40.),
        (-40., -40.),
    ];
    let path = [outer.as_slice(), inner.as_slice(), &outer[..1]].concat();
    for (i, &(x, y)) in path.iter().enumerate() {
        let p = h.state().canvas.to_screen(x, y);
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.state_mut().samples.push(sample(
            p,
            if i == 0 { Phase::Down } else { Phase::Move },
            1.,
            PenTool::Pen,
        ));
        h.step();
    }
    // Check actual preview triangles, not just the shape's hit test.
    let canvas = &h.state().canvas;
    let size = canvas.to_screen(100., 100.) - canvas.to_screen(-100., -100.);
    let expected = size.x * size.y * (1. - 0.4 * 0.4);
    assert!(h.output().shapes.iter().any(|item| {
        let egui::Shape::Vec(parts) = &item.shape else {
            return false;
        };
        parts.iter().any(|part| {
            let egui::Shape::Mesh(mesh) = part else {
                return false;
            };
            let area: f32 = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| {
                    let [a, b, c] = tri.map(|i| mesh.vertices[i as usize].pos);
                    ((b - a).rot90().dot(c - a)).abs() * 0.5
                })
                .sum();
            (area - expected).abs() < 0.1
        })
    }));
    let end = canvas.to_screen(-100., -100.);
    h.state_mut()
        .samples
        .push(sample(end, Phase::Up, 1., PenTool::Pen));
    h.step();
    let st = strokes(&h, 0);
    assert_eq!(st.len(), 1);
    assert_eq!(st[0].shape.len(), 2, "the inner loop must be a hole");
    assert!(!symphony_vector::hits(&st[0], 0., 0., 0.1));
    assert!(symphony_vector::hits(&st[0], 75., 0., 0.1));
    let project = std::env::temp_dir().join(format!("lasso-hole-{}.symphony", std::process::id()));
    symphony_io::save(&h.state().s.doc, &project).unwrap();
    let reopened = symphony_io::open(&project).unwrap();
    std::fs::remove_dir_all(project).unwrap();
    let image = symphony_render::render_camera(&reopened, 1, 192, 108, None).unwrap();
    let alpha = |x: usize| image.data()[(54 * 192 + x) * 4 + 3];
    assert_eq!(alpha(96), 0);
    assert!(alpha(103) > 0);
    h.state_mut().s.undo();
    drag(
        &mut h,
        &[(-90., -90.), (90., 90.), (-90., 90.), (90., -90.)],
        1.,
        PenTool::Pen,
    );
    let lobes = strokes(&h, 0);
    assert_eq!(lobes.len(), 2);
    assert_ne!(lobes[0].id, lobes[1].id);
    h.state_mut().s.undo();
    assert!(strokes(&h, 0).is_empty());
    h.state_mut().s.redo();
    assert_eq!(strokes(&h, 0), lobes);
    h.state_mut().s.undo();
    drag(
        &mut h,
        &[outer.as_slice(), outer.as_slice()].concat(),
        1.,
        PenTool::Pen,
    );
    assert!(strokes(&h, 0).is_empty());
}

#[test]
fn lasso_fill_closes_a_freehand_region_and_undoes() {
    let mut h = rig();
    let s = &mut h.state_mut().s;
    s.tool = Tool::Brush;
    s.lasso_fill = true;
    s.brush.smoothing = 0.;
    drag(
        &mut h,
        &[(-90., -90.), (90., -90.), (90., 90.), (-90., 90.)],
        1.,
        PenTool::Pen,
    );
    let st = strokes(&h, 0);
    assert_eq!(st.len(), 1);
    assert!(symphony_vector::hits(&st[0], 0., 0., 0.1));
    assert!(!symphony_vector::hits(&st[0], 140., 0., 0.1));
    h.state_mut().s.undo();
    assert!(strokes(&h, 0).is_empty());
    h.state_mut().s.redo();
    assert_eq!(strokes(&h, 0), st);
}

#[test]
fn colour_walls_clip_each_symmetry_copy_independently() {
    let mut h = rig();
    brush_line(&mut h, (100., -90.), (100., 90.));
    let s = &mut h.state_mut().s;
    s.set_art(symphony_core::stroke::ArtLayer::ColourArt);
    s.colour_inside_lines = true;
    s.add_guide(symphony_core::guide::GuideKind::Symmetry);
    s.doc.guides.current_mut().unwrap().origin = [0., 0.];
    s.doc.guides.snap = false;
    brush_line(&mut h, (50., -40.), (150., -40.));
    let st = strokes(&h, 0);
    assert_eq!(st.len(), 3);
    assert!(symphony_vector::hits(&st[1], 70., -40., 1.));
    assert!(!symphony_vector::hits(&st[1], 130., -40., 1.));
    assert!(symphony_vector::hits(&st[2], -130., -40., 1.));
    h.state_mut().s.undo();
    assert_eq!(strokes(&h, 0).len(), 1);
}

#[test]
fn erasing_across_a_brush_line_splits_it_with_the_eraser_shape() {
    let mut h = rig();
    brush_line(&mut h, (-200.0, 0.0), (200.0, 0.0));
    erase_line(&mut h, (0.0, -60.0), (0.0, 60.0));
    let st = strokes(&h, 0);
    assert_eq!(st.len(), 2, "cut in two");
    for piece in &st {
        assert!(!piece.shape.is_empty(), "brush pieces are outlines");
        assert!(
            !symphony_vector::hits(piece, 0.0, 0.0, 0.0),
            "nothing left under the eraser"
        );
    }
    // The eraser end of the pen erases too, whatever tool is active.
    h.state_mut().s.tool = Tool::Brush;
    drag(
        &mut h,
        &line((-150.0, -60.0), (-150.0, 60.0), 6),
        1.0,
        PenTool::Eraser,
    );
    assert_eq!(strokes(&h, 0).len(), 3, "the pen's eraser end cut again");
}

#[test]
fn erasing_paint_leaves_a_hole() {
    let mut h = rig();
    draw_square(&mut h, -150.0, -150.0, 150.0, 150.0);
    h.state_mut().s.tool = Tool::Paint;
    click(&mut h, 0.0, 0.0);
    assert!(fills(&h, 0)[0].contains(0.0, 0.0));
    erase_line(&mut h, (-10.0, 0.0), (10.0, 0.0));
    let f = fills(&h, 0);
    assert!(!f.is_empty(), "the rest of the paint stays");
    assert!(
        !f.iter().any(|f| f.contains(0.0, 0.0)),
        "a hole where the eraser went"
    );
    assert!(f.iter().any(|f| f.contains(100.0, 100.0)));
}

#[test]
fn erase_all_layers_reaches_through_every_visible_layer() {
    let mut h = rig();
    brush_line(&mut h, (-200.0, 0.0), (200.0, 0.0));
    h.state_mut().s.add_layer();
    let top = h.state().s.selected;
    brush_line(&mut h, (-200.0, 0.0), (200.0, 0.0));
    let bottom = if top == 0 { 1 } else { 0 };
    // Only the selected layer by default.
    erase_line(&mut h, (-100.0, -60.0), (-100.0, 60.0));
    assert_eq!(strokes(&h, top).len(), 2);
    assert_eq!(strokes(&h, bottom).len(), 1);
    // Every visible layer with the option on.
    h.state_mut().s.erase_all_layers = true;
    erase_line(&mut h, (100.0, -60.0), (100.0, 60.0));
    assert_eq!(strokes(&h, top).len(), 3);
    assert_eq!(strokes(&h, bottom).len(), 2);
}

#[test]
fn erase_all_frames_reaches_every_drawing_of_the_layer() {
    let mut h = rig();
    brush_line(&mut h, (-200.0, 0.0), (200.0, 0.0));
    h.state_mut().s.frame = 2;
    brush_line(&mut h, (-200.0, 0.0), (200.0, 0.0));
    let s = &h.state().s;
    let (d1, d2) = (s.doc.exposed(0, 1).unwrap(), s.doc.exposed(0, 2).unwrap());
    assert_ne!(d1, d2, "two drawings");
    let count = |h: &Harness<'static, Rig>, d| h.state().s.doc.drawings[&d].strokes.len();
    h.state_mut().s.erase_all_frames = true;
    erase_line(&mut h, (0.0, -60.0), (0.0, 60.0));
    assert_eq!(count(&h, d1), 2);
    assert_eq!(count(&h, d2), 2);
    // One drag is one undo, across all the drawings it touched.
    h.state_mut().s.undo();
    assert_eq!(count(&h, d1), 1);
    assert_eq!(count(&h, d2), 1);
}

/// Renders an erased line to a PNG for a human look (not a pass/fail
/// check): `SYMPHONY_UI_SHOT=path cargo test -p symphony-app erased_line_look`.
#[test]
fn erased_line_look() {
    let Ok(path) = std::env::var("SYMPHONY_UI_SHOT") else {
        return;
    };
    let mut h = rig();
    h.state_mut().s.brush.max_width = 40.0;
    h.state_mut().s.brush.min_width = 40.0;
    brush_line(&mut h, (-300.0, 0.0), (300.0, 0.0));
    h.state_mut().s.eraser.max_width = 50.0;
    erase_line(&mut h, (-120.0, -80.0), (-120.0, 80.0));
    erase_line(&mut h, (60.0, -40.0), (140.0, -10.0));
    let s = &h.state().s;
    let img = symphony_render::render_frame(&s.doc, 1, 960, 540).unwrap();
    img.save(path).unwrap();
}

#[test]
fn resizing_the_view_keeps_the_drawing_scale() {
    let mut h = rig();
    let scale = |h: &Harness<'static, Rig>| {
        let c = &h.state().canvas;
        c.to_screen(100.0, 0.0).distance(c.to_screen(0.0, 0.0)) / 100.0
    };
    let fitted = scale(&h);
    assert!(
        fitted > 0.0 && fitted < 1.0,
        "the 1920-wide stage was fitted into 1000 px: {fitted}"
    );
    // Dragging a panel edge: the view shrinks, the drawing doesn't.
    for w in [900.0, 760.0, 640.0] {
        h.set_size(Vec2::new(w, 700.0));
        h.run_steps(2);
        assert!(
            (scale(&h) - fitted).abs() < 1e-4,
            "scale changed at width {w}"
        );
    }
    // 100% is actual size: one scene unit per screen point.
    h.state_mut().canvas.apply(crate::keymap::Action::ResetZoom);
    h.run_steps(2);
    assert!((scale(&h) - 1.0).abs() < 1e-4);
    // Reset View fits the stage to the (now smaller) view again.
    h.state_mut().canvas.apply(crate::keymap::Action::ResetView);
    h.run_steps(2);
    assert!(scale(&h) < fitted, "refitted to the narrower view");
}

/// Frame cost of a busy scene, still and while the view is being resized.
/// Not a pass/fail test: `cargo test --release -p symphony-app
/// frame_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn frame_cost() {
    use symphony_core::stroke::{Point, Stroke};
    let mut h = rig();
    // 600 pressure strokes of 60 points each, like a dense character page.
    {
        let s = &mut h.state_mut().s;
        let swatch = s.swatch;
        for i in 0..600 {
            let y = -400.0 + (i % 60) as f32 * 13.0;
            let x0 = -700.0 + (i / 60) as f32 * 140.0;
            let st = Stroke {
                id: s.doc.ids.fresh(),
                kind: StrokeKind::Brush,
                art: Default::default(),
                swatch,
                min_width: 1.0,
                max_width: 6.0,
                points: (0..60)
                    .map(|k| {
                        let t = k as f32 / 59.0;
                        Point {
                            x: x0 + t * 120.0,
                            y: y + (t * 9.0).sin() * 5.0,
                            pressure: (t * 3.1).sin(),
                            width_offset: 0.0,
                            pen: Default::default(),
                        }
                    })
                    .collect(),
                tips: Default::default(),
                texture: None,
                shape: Vec::new(),
            };
            s.commit_stroke(0, 1, st);
        }
    }
    h.run_steps(3);
    let time = |h: &mut Harness<'static, Rig>, resize: bool| {
        let n = 30;
        let start = std::time::Instant::now();
        for i in 0..n {
            if resize {
                h.set_size(Vec2::new(1000.0 - (i % 15) as f32 * 8.0, 700.0));
            }
            h.step();
        }
        start.elapsed() / n
    };
    let still = time(&mut h, false);
    let resizing = time(&mut h, true);
    println!("frame_cost: still {still:?} per frame, resizing {resizing:?} per frame");
}

#[test]
fn drawn_lines_keep_few_points_and_follow_the_stroke_detail_setting() {
    // A gentle curve drawn with many pen samples.
    let curve: Vec<(f32, f32)> = (0..=120)
        .map(|i| {
            let t = i as f32 / 120.0;
            (-200.0 + t * 400.0, (t * std::f32::consts::PI).sin() * 80.0)
        })
        .collect();
    let mut h = rig();
    h.state_mut().s.tool = Tool::Brush;
    h.state_mut().s.brush.smoothing = 0.0;
    h.state_mut().s.stroke_detail = 1.0;
    drag(&mut h, &curve, 1.0, PenTool::Pen);
    let full = strokes(&h, 0)[0].points.len();
    h.state_mut().s.stroke_detail = 0.3;
    drag(&mut h, &curve, 1.0, PenTool::Pen);
    let light = strokes(&h, 0)[1].points.len();
    assert!(full > 100, "full detail keeps every sample: {full}");
    assert!(
        light * 4 < full,
        "lower detail keeps far fewer: {light} of {full}"
    );
}

/// Renders a lightly kept curve big, for a human look at its smoothness:
/// `SYMPHONY_UI_SHOT=path cargo test -p symphony-app curve_look`.
#[test]
fn curve_look() {
    let Ok(path) = std::env::var("SYMPHONY_UI_SHOT") else {
        return;
    };
    let mut h = rig();
    h.state_mut().s.tool = Tool::Brush;
    h.state_mut().s.brush.max_width = 30.0;
    h.state_mut().s.brush.min_width = 4.0;
    h.state_mut().s.stroke_detail = 0.3;
    let curve: Vec<(f32, f32)> = (0..=150)
        .map(|i| {
            let t = i as f32 / 150.0;
            (-600.0 + t * 1200.0, (t * 9.0).sin() * 250.0)
        })
        .collect();
    drag(&mut h, &curve, 1.0, PenTool::Pen);
    let s = &h.state().s;
    eprintln!(
        "kept {} of {} points",
        strokes(&h, 0)[0].points.len(),
        curve.len()
    );
    symphony_render::render_frame(&s.doc, 1, 1920, 1080)
        .unwrap()
        .save(path)
        .unwrap();
}

#[test]
fn erasing_a_textured_line_keeps_its_texture_and_cuts_its_shape() {
    use symphony_core::stroke::StrokeTexture;
    let mut h = rig();
    h.state_mut().s.brush.texture = Some(StrokeTexture {
        tip: None,
        grain: None,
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
    h.state_mut().s.brush.min_width = 20.0;
    h.state_mut().s.brush.max_width = 20.0;
    brush_line(&mut h, (-200.0, 0.0), (200.0, 0.0));
    erase_line(&mut h, (0.0, -60.0), (0.0, 60.0));
    let st = strokes(&h, 0);
    assert_eq!(st.len(), 2, "cut in two");
    for piece in &st {
        assert!(piece.texture.is_some(), "still textured");
        assert!(!piece.shape.is_empty(), "clipped to an outline");
        // Nothing of it is stamped where the eraser went.
        let c = symphony_vector::stamp::rasterize(
            piece,
            piece.texture.as_ref().unwrap(),
            None,
            None,
            symphony_core::math::Affine::IDENTITY,
            [-1000, -1000, 1000, 1000],
        )
        .unwrap();
        let (cx, cy) = (0 - c.x, 0 - c.y);
        if cx >= 0 && cy >= 0 && cx < c.width as i32 && cy < c.height as i32 {
            assert_eq!(c.data[(cy * c.width as i32 + cx) as usize], 0);
        }
    }
}

#[test]
fn line_editor_pushes_lines_and_moves_shift_picked_points() {
    let mut h = rig();
    h.state_mut().s.tool = Tool::Pencil;
    h.state_mut().s.pencil.smoothing = 0.0;
    drag(
        &mut h,
        &line((-200.0, 0.0), (200.0, 0.0), 20),
        1.0,
        PenTool::Pen,
    );
    let before = strokes(&h, 0)[0].clone();

    // Push the middle of the line downwards.
    h.state_mut().s.tool = Tool::LineEditor;
    h.state_mut().s.line_edit_radius = 60.0;
    drag(&mut h, &line((0.0, 0.0), (0.0, 30.0), 6), 1.0, PenTool::Pen);
    let pushed = strokes(&h, 0)[0].clone();
    let y_near = |st: &symphony_core::stroke::Stroke, x: f32| {
        st.points
            .iter()
            .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .map(|p| p.y)
            .unwrap()
    };
    assert!(
        y_near(&pushed, 0.0) > 20.0,
        "the middle moved: {}",
        y_near(&pushed, 0.0)
    );
    assert!(y_near(&pushed, -200.0).abs() < 0.5, "the ends stayed");
    // One drag, one undo.
    h.state_mut().s.undo();
    assert_eq!(strokes(&h, 0)[0], before);

    // Shift-drag over the right end picks its points...
    h.input_mut()
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    drag(
        &mut h,
        &line((190.0, 0.0), (200.0, 0.0), 2),
        1.0,
        PenTool::Pen,
    );
    h.input_mut()
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    assert!(!h.state().s.line_points.is_empty(), "points picked");
    // ...then a plain drag moves only those.
    drag(&mut h, &line((0.0, 0.0), (0.0, 50.0), 4), 1.0, PenTool::Pen);
    let moved = strokes(&h, 0)[0].clone();
    assert!(y_near(&moved, 200.0) > 40.0, "the picked end moved");
    assert!(y_near(&moved, -200.0).abs() < 0.5, "the other end didn't");
}

/// Cost of Line Editor pushes on a busy page. Not pass/fail:
/// `cargo test --release -p symphony-app line_edit_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn line_edit_cost() {
    use symphony_core::stroke::{Point, Stroke};
    let mut s = crate::session::Session::new_scene();
    let swatch = s.swatch;
    for i in 0..600 {
        let y = -400.0 + (i % 60) as f32 * 13.0;
        let x0 = -700.0 + (i / 60) as f32 * 140.0;
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Pencil,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: 2.0,
            points: (0..60)
                .map(|k| Point {
                    x: x0 + k as f32 * 2.0,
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
    let d = s.doc.exposed(0, 1).unwrap();
    let start = std::time::Instant::now();
    for k in 0..60 {
        s.line_push(d, [-650.0 + k as f32, -400.0], 30.0, [1.0, 0.5]);
    }
    s.line_edit_finish(d, 0.5);
    println!("line_edit_cost: {:?} per push step", start.elapsed() / 60);
}

/// The toolbar offers what fits the work: a peg gets Transform, and
/// coming back to drawings returns to the last drawing tool.
#[test]
fn tools_follow_what_you_work_on() {
    use crate::session::{Tool, ToolContext};
    let mut s = crate::session::Session::new_scene();
    s.tool = Tool::Brush;
    s.fit_tool_to_context();
    assert_eq!(s.tool_context(), ToolContext::Drawing);
    assert!(
        !Tool::Transform.fits(ToolContext::Drawing),
        "Select transforms selections"
    );
    assert!(
        !Tool::Pencil.fits(ToolContext::Drawing),
        "the Brush makes vector lines"
    );
    let peg = s.doc.layers[0].peg;
    s.select_graph_node(peg, false);
    s.fit_tool_to_context();
    assert_eq!(s.tool_context(), ToolContext::Peg);
    assert_eq!(s.tool, Tool::Transform);
    assert!(
        !Tool::Brush.fits(ToolContext::Peg),
        "nothing to draw on a peg"
    );
    let node = s.doc.layers[0].node;
    s.select_graph_node(node, false);
    s.fit_tool_to_context();
    assert_eq!(s.tool, Tool::Brush, "back to the drawing tool");
}

/// Searching a blend mode adds a Blend Modes node straight onto the
/// selected layer: wired in, visible in the render, one undo removes it.
#[test]
fn search_puts_a_blend_mode_on_the_selected_layer() {
    use symphony_core::graph::{BlendMode, Effect, NodeKind};
    use symphony_core::stroke::{Point, Stroke};
    let mut s = Session::new_scene();
    // The same thick line on two layers, so the top one has something
    // behind it to blend with.
    s.add_layer();
    let swatch = s.swatch;
    for l in 0..2 {
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Pencil,
            art: Default::default(),
            swatch,
            min_width: 40.0,
            max_width: 40.0,
            points: [(-300.0, 0.0), (300.0, 0.0)]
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
        s.commit_stroke(l, s.frame, st);
    }
    s.selected = 0;
    let layer = s.doc.layers[0];
    let links = s.doc.graph.links().to_vec();
    let before = symphony_render::render_camera(&s.doc, s.frame, 160, 90, None).unwrap();
    let mut view = crate::views::node::NodeViewState::default();
    crate::views::node::add_from_search(
        &mut s,
        &mut view,
        NodeKind::Effect(Effect::Blend {
            mode: BlendMode::Difference,
            amount: 1.0,
        }),
    );
    let blend = s
        .doc
        .graph
        .nodes()
        .find(|(_, n)| matches!(n.kind, NodeKind::Effect(Effect::Blend { .. })))
        .map(|(id, _)| id)
        .expect("the node was added");
    assert_eq!(
        s.doc.graph.input(blend, 0),
        Some(layer.node),
        "fed by the layer"
    );
    assert!(
        s.doc.graph.links().iter().any(|l| l.from == blend),
        "and feeds where the layer went"
    );
    let after = symphony_render::render_camera(&s.doc, s.frame, 160, 90, None).unwrap();
    assert!(before.data() != after.data(), "the render changes");
    s.undo();
    assert_eq!(s.doc.graph.links(), &links[..], "one undo rewires back");
    assert!(s.doc.graph.node(blend).is_none());
}

/// With `SYMPHONY_PERF_GATE=1` (scripts/perf.sh), fail a benchmark that
/// took longer than `budget_ms`. Budgets are about twice today's time on
/// an M1 under load, so only a real slowdown trips them.
fn perf_gate(what: &str, took: std::time::Duration, budget_ms: f32) {
    if std::env::var_os("SYMPHONY_PERF_GATE").is_none() {
        return;
    }
    let ms = took.as_secs_f32() * 1000.0;
    assert!(
        ms <= budget_ms,
        "{what} took {ms:.2} ms, over its {budget_ms} ms budget (ENGINEERING E6)"
    );
}

/// Cost of Smart Charts in a large project: 40 layers following 10
/// charts of 60 eased points each. Building one curve, a frame of
/// playback (every layer's transform), and the first frame after an edit
/// to one chart. Gated in `scripts/perf.sh`:
/// `cargo test --release -p symphony-app chart_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn chart_cost() {
    use symphony_core::chart::{Chart, ChartCurve, Role};
    use symphony_core::graph::NodeKind;
    let mut s = crate::session::Session::new_scene();
    s.set_length(120);
    for _ in 0..39 {
        s.add_layer();
    }
    let charts: Vec<_> = (0..10)
        .map(|k| {
            let mut c = Chart::default();
            for i in 0..60u32 {
                let t = i as f32 * 0.4 + k as f32;
                c.set_point(
                    1 + i * 2,
                    [t.cos() * 300.0 + i as f32 * 10.0, t.sin() * 200.0],
                    Role::Key,
                );
            }
            for p in &mut c.points {
                p.timing.ease_out = 0.6;
                p.timing.ease_in = 0.4;
            }
            c.set_rotation(1, 0.0);
            c.set_rotation(119, 720.0);
            s.doc.graph.add("Chart", NodeKind::Chart(Box::new(c)))
        })
        .collect();
    for layer in 0..s.layer_count() {
        assert!(s.set_layer_chart(layer, Some(charts[layer % charts.len()])));
    }
    let chart = match &s.doc.graph.node(charts[0]).unwrap().kind {
        NodeKind::Chart(c) => (**c).clone(),
        _ => unreachable!(),
    };
    let start = std::time::Instant::now();
    for _ in 0..100 {
        std::hint::black_box(ChartCurve::new(&chart));
    }
    let build = start.elapsed() / 100;
    println!("chart_cost: {build:?} to build a 60-point chart");
    perf_gate("building a 60-point chart", build, 1.0);
    let nodes: Vec<_> = s.doc.layers.iter().map(|l| l.node).collect();
    let frame = |s: &crate::session::Session, f: u32| {
        for &n in &nodes {
            std::hint::black_box(s.doc.graph.world_transform(n, f).unwrap());
        }
    };
    frame(&s, 1);
    let start = std::time::Instant::now();
    for f in 1..=120 {
        frame(&s, f);
    }
    let play = start.elapsed() / 120;
    println!("chart_cost: {play:?} per frame for 40 layers on 10 charts");
    perf_gate("a frame of 40 layers following charts", play, 1.0);
    crate::views::chart_edit::edit(&mut s, charts[0], "Move", None, |c| {
        c.points[10].pos[0] += 5.0
    });
    let start = std::time::Instant::now();
    frame(&s, 30);
    let edited = start.elapsed();
    println!("chart_cost: {edited:?} for the first frame after editing a chart");
    perf_gate("the first frame after a chart edit", edited, 2.0);
}

/// Cost of the eraser on a busy page of brush strokes and fills. Not
/// pass/fail: `cargo test --release -p symphony-app erase_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn erase_cost() {
    use symphony_core::stroke::{Fill, Point, Stroke};
    let mut s = crate::session::Session::new_scene();
    let swatch = s.swatch;
    for i in 0..400 {
        let y = -400.0 + (i % 40) as f32 * 20.0;
        let x0 = -700.0 + (i / 40) as f32 * 140.0;
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 3.0,
            max_width: 8.0,
            points: (0..60)
                .map(|k| Point {
                    x: x0 + k as f32 * 2.0,
                    y: y + (k as f32 * 0.3).sin() * 4.0,
                    pressure: 0.7,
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
    let d = s.doc.exposed(0, 1).unwrap();
    for i in 0..200 {
        let (x, y) = (
            -700.0 + (i % 20) as f32 * 70.0,
            -400.0 + (i / 20) as f32 * 80.0,
        );
        let fill = Fill {
            linked: None,
            id: s.doc.ids.fresh(),
            swatch,
            art: Default::default(),
            contours: vec![(0..24)
                .map(|k| {
                    let a = k as f32 / 24.0 * std::f32::consts::TAU;
                    [x + a.cos() * 30.0, y + a.sin() * 30.0]
                })
                .collect()],
        };
        s.doc.drawings.get_mut(&d).unwrap().fills.push(fill);
    }
    let start = std::time::Instant::now();
    for k in 0..60 {
        let x = -650.0 + k as f32 * 4.0;
        s.erase(d, &[([x, -390.0], 10.0), ([x + 4.0, -390.0], 10.0)]);
    }
    let per_move = start.elapsed() / 60;
    println!("erase_cost: {per_move:?} per eraser move");
    perf_gate("eraser move on plain strokes", per_move, 2.0);
    let start = std::time::Instant::now();
    for _ in 0..5 {
        std::hint::black_box(symphony_render::render_camera(&s.doc, 1, 1920, 1080, None));
    }
    println!(
        "render_camera 1920x1080: {:?} per render",
        start.elapsed() / 5
    );
}

/// Frame cost of the Camera view on a busy scene at 2560x1440: idle,
/// panning, zooming and drawing. Not pass/fail:
/// `cargo test --release -p symphony-app busy_frame_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn busy_frame_cost() {
    use symphony_core::stroke::{Fill, Point, Stroke, StrokeTexture};
    let mut h = rig();
    h.set_size(Vec2::new(2560.0, 1440.0));
    {
        let s = &mut h.state_mut().s;
        let swatch = s.swatch;
        let line = |s: &mut crate::session::Session, i: usize, textured: bool| Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: if textured { 14.0 } else { 5.0 },
            points: (0..80)
                .map(|k| Point {
                    x: -900.0 + (i % 30) as f32 * 60.0 + k as f32 * 2.5,
                    y: -500.0 + (i / 30) as f32 * 45.0 + (k as f32 * 0.3).sin() * 10.0,
                    pressure: 0.4 + 0.6 * (k as f32 * 0.1).sin().abs(),
                    width_offset: 0.0,
                    pen: Default::default(),
                })
                .collect(),
            tips: Default::default(),
            texture: textured.then(StrokeTexture::default),
            shape: Vec::new(),
        };
        for i in 0..640 {
            let st = line(s, i, i % 16 == 0);
            s.commit_stroke(0, 1, st);
        }
        let d = s.doc.exposed(0, 1).unwrap();
        for i in 0..100 {
            let (x, y) = (
                -900.0 + (i % 10) as f32 * 180.0,
                -500.0 + (i / 10) as f32 * 100.0,
            );
            let fill = Fill {
                linked: None,
                id: s.doc.ids.fresh(),
                swatch,
                art: Default::default(),
                contours: vec![(0..32)
                    .map(|k| {
                        let a = k as f32 / 32.0 * std::f32::consts::TAU;
                        [x + a.cos() * 40.0, y + a.sin() * 30.0]
                    })
                    .collect()],
            };
            s.doc.drawings.get_mut(&d).unwrap().fills.push(fill);
        }
        s.doc.version += 1;
    }
    // Let background stamping settle.
    for _ in 0..40 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let time = |h: &mut Harness<'static, Rig>,
                n: u32,
                f: &mut dyn FnMut(&mut Harness<'static, Rig>, u32)| {
        let start = std::time::Instant::now();
        for i in 0..n {
            f(h, i);
            h.step();
        }
        start.elapsed() / n
    };
    let idle = time(&mut h, 30, &mut |_, _| {});
    let zoom = time(&mut h, 30, &mut |h, _| {
        h.input_mut().events.push(egui::Event::Zoom(1.06));
    });
    let tool = h.state().s.tool;
    h.state_mut().s.tool = Tool::Pencil;
    let pts = line((-200.0, 0.0), (200.0, 60.0), 60);
    let start = std::time::Instant::now();
    drag(&mut h, &pts, 0.8, PenTool::Pen);
    let draw = start.elapsed() / 63;
    h.state_mut().s.tool = tool;
    println!("busy_frame_cost idle {idle:?}, zoom {zoom:?}, drawing {draw:?} per frame");
}

/// Mirror view flips only what you see: drawing still lands under the pen,
/// at the right scene coordinates.
#[test]
fn mirrored_view_draws_where_the_pen_is() {
    let mut h = rig();
    h.state_mut()
        .canvas
        .apply(crate::keymap::Action::MirrorView);
    h.run_steps(2);
    let (left, right) = (
        h.state().canvas.to_screen(-100.0, 0.0),
        h.state().canvas.to_screen(60.0, 0.0),
    );
    assert!(left.x > right.x, "scene left shows on screen right");
    h.state_mut().s.tool = Tool::Pencil;
    drag(
        &mut h,
        &line((-100.0, 0.0), (60.0, 0.0), 12),
        0.8,
        PenTool::Pen,
    );
    let st = &strokes(&h, 0)[0];
    let (first, last) = (st.points[0], *st.points.last().unwrap());
    assert!(
        (first.x + 100.0).abs() < 2.0 && (last.x - 60.0).abs() < 2.0,
        "{first:?} {last:?}"
    );
}

/// Each gesture is one undo step, however many frames it lasts, so a long
/// session doesn't run through the undo history.
#[test]
fn each_gesture_is_one_undo_step() {
    let mut h = rig();
    let steps = |h: &Harness<'static, Rig>| h.state().s.history.undo_len();
    h.state_mut().s.tool = Tool::Pencil;
    let before = steps(&h);
    drag(
        &mut h,
        &line((-150.0, 0.0), (150.0, 30.0), 40),
        0.8,
        PenTool::Pen,
    );
    assert_eq!(steps(&h), before + 1, "a stroke");
    h.state_mut().s.tool = Tool::Eraser;
    let before = steps(&h);
    drag(
        &mut h,
        &line((-100.0, -20.0), (100.0, 40.0), 40),
        0.8,
        PenTool::Pen,
    );
    assert_eq!(steps(&h), before + 1, "an eraser drag");
    h.state_mut().s.tool = Tool::LineEditor;
    let before = steps(&h);
    drag(
        &mut h,
        &line((-120.0, 5.0), (-60.0, 25.0), 30),
        0.8,
        PenTool::Pen,
    );
    assert!(steps(&h) <= before + 1, "a Line Editor drag");
}

/// Importing images end to end: a picture becomes its own layer held for
/// the scene and shows in the render; numbered pictures become one layer,
/// a frame each; one undo takes an import away.
#[test]
fn imported_images_become_layers_that_render() {
    let dir = std::env::temp_dir().join(format!("symphony-import-{}", std::process::id()));
    let cache = dir.join("cache");
    std::fs::create_dir_all(&dir).unwrap();
    let save = |name: &str, rgb: [u8; 3]| {
        let p = dir.join(name);
        image::RgbImage::from_pixel(64, 36, image::Rgb(rgb))
            .save(&p)
            .unwrap();
        p
    };
    let bg = save("bg.png", [220, 30, 30]);
    let seq: Vec<_> = (1..=3)
        .map(|i| save(&format!("walk_{i:03}.png"), [30, 30, 220]))
        .collect();

    let mut s = crate::session::Session::new_scene();
    s.doc.media_dirs = vec![cache.clone()];
    let layers = s.layer_count();
    let steps = s.history.undo_len();

    let out = crate::import::stage_images_into(&[bg], &cache);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    assert_eq!(s.import_images(out.groups), 1);
    assert_eq!(s.layer_count(), layers + 1);
    assert_eq!(s.history.undo_len(), steps + 1, "one undo step");
    let i = (0..s.layer_count())
        .find(|&i| s.layer_name(i) == "bg")
        .expect("named after the file");
    assert_eq!(
        i,
        s.layer_count() - 1,
        "a full-frame picture is a background: at the bottom"
    );
    let len = s.length();
    let d = s.doc.exposed(i, len).expect("held to the end of the scene");
    assert!(s.doc.drawings[&d].image.is_some());
    // It renders: the middle of the frame is the picture's red.
    let pix = symphony_render::render_camera(&s.doc, 1, 192, 108, None).unwrap();
    let mid = pix.pixel(96, 54).unwrap();
    assert!(mid.red() > 150 && mid.blue() < 100, "{mid:?}");

    // A numbered sequence: one layer, one frame each, from the current frame.
    s.frame = 5;
    let out = crate::import::stage_images_into(&seq, &cache);
    assert_eq!(s.import_images(out.groups), 3);
    let w = (0..s.layer_count())
        .find(|&i| s.layer_name(i) == "walk")
        .expect("one layer");
    let frames: Vec<_> = (5..=7).map(|f| s.doc.exposed(w, f).unwrap()).collect();
    assert!(frames[0] != frames[1] && frames[1] != frames[2]);

    s.undo();
    assert!((0..s.layer_count()).all(|i| s.layer_name(i) != "walk"));
    std::fs::remove_dir_all(&dir).ok();
}

/// Importing sound end to end: a clip at the current frame, the scene
/// lengthened to fit, the waveform ready, one undo removes it.
#[test]
fn imported_sound_lands_on_the_timeline() {
    let dir = std::env::temp_dir().join(format!("symphony-sound-{}", std::process::id()));
    let cache = dir.join("cache");
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("line.wav");
    crate::audio::write_tone(&wav, 3.0);
    let mut s = crate::session::Session::new_scene();
    s.doc.media_dirs = vec![cache.clone()];
    s.doc.settings.fps = 24.0;
    let len = s.length();
    let out = crate::import::stage_sounds_into(&[wav], &cache);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    assert_eq!(s.import_sounds(out.sounds), 1);
    assert_eq!(s.doc.sounds.len(), 1);
    assert_eq!(s.doc.sounds[0].start, 1);
    assert_eq!(s.doc.sounds[0].name, "line");
    assert!(s.length() >= 72, "3 s at 24 fps fits: {}", s.length());
    assert!(s.doc.media_path(s.doc.sounds[0].media).is_some());
    s.undo();
    assert!(s.doc.sounds.is_empty());
    assert_eq!(s.length(), len);
    std::fs::remove_dir_all(&dir).ok();
}

/// Video import round trip: a 30 fps MP4 (made by Symphony's exporter)
/// becomes one layer resampled to a 24 fps scene, with frames that look
/// like the movie. Needs the OpenH264 codec; skipped without it.
#[test]
fn imported_video_becomes_a_frame_sequence() {
    let Some(codec) = crate::codec::installed() else {
        eprintln!("OpenH264 not installed: skipping");
        return;
    };
    let dir = std::env::temp_dir().join(format!("symphony-video-{}", std::process::id()));
    let cache = dir.join("cache");
    std::fs::create_dir_all(&dir).unwrap();
    // A 1 s, 30 fps movie of a red picture.
    let red = dir.join("red.png");
    image::RgbImage::from_pixel(64, 36, image::Rgb([220, 30, 30]))
        .save(&red)
        .unwrap();
    let mut src = crate::session::Session::new_scene();
    src.doc.media_dirs = vec![cache.clone()];
    src.doc.settings.fps = 30.0;
    let out = crate::import::stage_images_into(&[red], &cache);
    src.import_images(out.groups);
    let movie = dir.join("clip.mp4");
    let key = symphony_render::checkpoint::fingerprint(&src.doc, 320, 180);
    let ck = symphony_render::checkpoint::Checkpoint::folder(&movie, &key, 320, 180).unwrap();
    symphony_render::movie::export_mp4(
        &src.doc,
        &codec,
        &movie,
        &ck,
        None,
        1,
        30,
        320,
        180,
        None,
        &std::sync::atomic::AtomicBool::new(false),
        &|_, _| {},
    )
    .unwrap();
    ck.finish();

    let got = crate::video::import_into(&movie, &codec, 24.0, [1920, 1080], &cache);
    assert!(got.problems.is_empty(), "{:?}", got.problems);
    let g = got.frames.expect("frames");
    assert!(
        (23..=25).contains(&g.frames.len()),
        "1 s at 24 fps: {}",
        g.frames.len()
    );
    assert_eq!(g.name, "clip");
    let first = image::open(cache.join(&g.frames[0].file))
        .unwrap()
        .to_rgb8();
    let p = first.get_pixel(first.width() / 2, first.height() / 2);
    assert!(p[0] > 160 && p[1] < 90 && p[2] < 90, "looks red: {p:?}");

    let mut s = crate::session::Session::new_scene();
    s.doc.media_dirs = vec![cache.clone()];
    s.doc.settings.fps = 24.0;
    let before = s.layer_count();
    s.import_images(vec![g]);
    assert_eq!(s.layer_count(), before + 1);
    std::fs::remove_dir_all(&dir).ok();
}

/// Erasing heavy textured art: scribbling back and forth over the same
/// spot must stay fast, and erased shapes mustn't keep growing.
#[test]
#[ignore = "benchmark: cargo test --release textured_erase_cost -- --ignored --nocapture"]
fn textured_erase_cost() {
    use symphony_core::stroke::{Point, Stroke, StrokeTexture};
    let mut s = crate::session::Session::new_scene();
    let swatch = s.swatch;
    for i in 0..300 {
        let y = -300.0 + (i % 30) as f32 * 20.0;
        let x0 = -500.0 + (i / 30) as f32 * 100.0;
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 10.0,
            max_width: 30.0,
            points: (0..120)
                .map(|k| Point {
                    x: x0 + k as f32 * 2.5,
                    y: y + (k as f32 * 0.2).sin() * 15.0,
                    pressure: 0.5 + (k as f32 * 0.1).sin() * 0.4,
                    width_offset: 0.0,
                    pen: Default::default(),
                })
                .collect(),
            tips: Default::default(),
            texture: Some(StrokeTexture::default()),
            shape: Vec::new(),
        };
        s.commit_stroke(0, 1, st);
    }
    let d = s.doc.exposed(0, 1).unwrap();
    let mut worst = std::time::Duration::ZERO;
    let start = std::time::Instant::now();
    let moves = 400;
    for k in 0..moves {
        // Back and forth across a 300-unit patch, drifting down.
        let t = (k % 40) as f32 / 40.0;
        let x = -300.0 + if (k / 40) % 2 == 0 { t } else { 1.0 - t } * 300.0;
        let y = -250.0 + k as f32 * 0.8;
        let one = std::time::Instant::now();
        s.erase(d, &[([x, y], 25.0), ([x + 8.0, y + 1.0], 25.0)]);
        worst = worst.max(one.elapsed());
    }
    let dr = &s.doc.drawings[&d];
    let verts: usize = dr
        .strokes
        .iter()
        .map(|st| st.shape.iter().map(Vec::len).sum::<usize>())
        .sum();
    let most: usize = dr
        .strokes
        .iter()
        .map(|st| st.shape.iter().map(Vec::len).sum::<usize>())
        .max()
        .unwrap_or(0);
    let per_move = start.elapsed() / moves;
    println!(
        "textured_erase_cost: {per_move:?} per move, worst {worst:?}; {} strokes, {verts} shape points (most in one: {most})",
        dr.strokes.len()
    );
    perf_gate("eraser move on textured strokes", per_move, 2.0);
    perf_gate("worst eraser move on textured strokes", worst, 12.0);
    let start = std::time::Instant::now();
    for _ in 0..3 {
        std::hint::black_box(symphony_render::render_camera(&s.doc, 1, 1920, 1080, None));
    }
    println!("render_camera after erasing: {:?}", start.elapsed() / 3);
}

#[test]
#[ignore = "benchmark"]
fn outline_cost() {
    use symphony_core::stroke::{Point, Stroke, StrokeTexture};
    let mut s = crate::session::Session::new_scene();
    let st = Stroke {
        id: s.doc.ids.fresh(),
        kind: StrokeKind::Brush,
        art: Default::default(),
        swatch: s.swatch,
        min_width: 10.0,
        max_width: 30.0,
        points: (0..120)
            .map(|k| Point {
                x: k as f32 * 2.5,
                y: (k as f32 * 0.2).sin() * 15.0,
                pressure: 0.5 + (k as f32 * 0.1).sin() * 0.4,
                width_offset: 0.0,
                pen: Default::default(),
            })
            .collect(),
        tips: Default::default(),
        texture: Some(StrokeTexture::default()),
        shape: Vec::new(),
    };
    let t = std::time::Instant::now();
    let o = symphony_vector::shape::outline(&st);
    let pts: usize = o.iter().flatten().map(Vec::len).sum();
    println!("outline: {:?}, {pts} points", t.elapsed());
    let eraser =
        symphony_vector::shape::eraser_shape(&[([100.0, 0.0], 25.0), ([108.0, 1.0], 25.0)]);
    let t = std::time::Instant::now();
    let _ = symphony_vector::shape::erase(&o[0], &eraser);
    println!("one cut: {:?}", t.elapsed());
}

/// TGA (no file signature) and SVG (vector) import as pictures.
#[test]
fn tga_and_svg_import() {
    let dir = std::env::temp_dir().join(format!("symphony-tga-svg-{}", std::process::id()));
    let cache = dir.join("cache");
    std::fs::create_dir_all(&dir).unwrap();
    let tga = dir.join("bg.tga");
    image::RgbImage::from_pixel(32, 18, image::Rgb([10, 200, 30]))
        .save(&tga)
        .unwrap();
    let svg = dir.join("logo.svg");
    std::fs::write(
        &svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="#e03020"/></svg>"##,
    )
    .unwrap();
    let out = crate::import::stage_images_into(&[tga, svg], &cache);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    // The TGA is a picture; the SVG is a vector drawing (editable).
    let frames: Vec<_> = out.groups.iter().flat_map(|g| g.frames.iter()).collect();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].name, "bg");
    assert_eq!(out.vectors.len(), 1);
    assert_eq!(out.vectors[0].name, "logo");
    let art = &out.vectors[0].frames[0];
    assert_eq!(art.size, [100.0, 50.0]);
    assert_eq!(art.pieces.len(), 1);
    assert_eq!(art.pieces[0].rgba, [224, 48, 32, 255]);
    std::fs::remove_dir_all(&dir).ok();
}

/// The Line tool: a straight line whatever path the pen takes; Shift
/// snaps its angle to 22.5° steps; Alt bends it through the pen.
#[test]
fn the_line_tool_draws_straight_snapped_and_bent_lines() {
    use crate::session::Tool;
    // A fresh layer: its peg is untouched, so drawing space is scene space.
    let mut h = rig();
    h.state_mut().s.add_layer();
    let layer = h.state().s.selected;
    let last = move |h: &Harness<'static, Rig>| strokes(h, layer).last().cloned().expect("a line");
    h.state_mut().s.tool = Tool::Line;
    let before = strokes(&h, layer).len();
    // A wobbly path: the line goes straight from start to end.
    drag(
        &mut h,
        &[(-100.0, 0.0), (-20.0, 40.0), (40.0, -30.0), (100.0, 0.0)],
        1.0,
        PenTool::Pen,
    );
    assert_eq!(strokes(&h, layer).len(), before + 1);
    let st = last(&h);
    assert!(st.points.iter().all(|p| p.y.abs() < 0.5), "straight");
    let (a, b) = (st.points[0], *st.points.last().unwrap());
    assert!((a.x + 100.0).abs() < 1.0 && (b.x - 100.0).abs() < 1.0);
    // Shift: 100 across and 30 down (about 17°) snaps to 22.5°.
    h.input_mut()
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    drag(
        &mut h,
        &[(0.0, 0.0), (100.0, 30.0), (100.0, 30.0)],
        1.0,
        PenTool::Pen,
    );
    h.input_mut()
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    let st = last(&h);
    let (a, b) = (st.points[0], *st.points.last().unwrap());
    let angle = (b.y - a.y).atan2(b.x - a.x).to_degrees();
    assert!((angle - 22.5).abs() < 0.5, "snapped: {angle}");
    // Alt: after setting the end, the pen bends the line through itself.
    let to = |h: &Harness<'static, Rig>, x, y| h.state().canvas.to_screen(x, y);
    let steps: [((f32, f32), Phase, bool); 4] = [
        ((-100.0, 100.0), Phase::Down, false),
        ((100.0, 100.0), Phase::Move, false),
        ((0.0, 40.0), Phase::Move, true),
        ((0.0, 40.0), Phase::Up, true),
    ];
    for ((x, y), phase, alt) in steps {
        let p = to(&h, x, y);
        h.input_mut()
            .events
            .push(egui::Event::ModifiersChanged(if alt {
                egui::Modifiers::ALT
            } else {
                egui::Modifiers::NONE
            }));
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.state_mut()
            .samples
            .push(sample(p, phase, 1.0, PenTool::Pen));
        h.step();
    }
    h.input_mut()
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(2);
    let st = last(&h);
    let mid = st.points[st.points.len() / 2];
    assert!(
        mid.x.abs() < 3.0 && (mid.y - 40.0).abs() < 3.0,
        "bent through the pen: {mid:?}"
    );
    let (a, b) = (st.points[0], *st.points.last().unwrap());
    assert!(
        (a.y - 100.0).abs() < 1.0 && (b.y - 100.0).abs() < 1.0,
        "ends stay put"
    );
}

#[test]
fn textured_brush_list_keeps_presets_with_weak_outline_conversions() {
    use crate::presets::Preset;
    use crate::views::panels::brush_list;
    let s = crate::session::Session::new_scene();
    let clean = Preset::new("Ink", s.brush);
    let mut stamped = Preset::new("Grainy", s.brush);
    stamped.settings.texture = Some(symphony_core::stroke::StrokeTexture::default());
    stamped.vector_conversion = Some(true);
    let mut soft = stamped.clone();
    soft.name = "Powder".into();
    soft.vector_conversion = Some(false);
    let all = vec![clean, stamped, soft];
    let names = |l: Vec<Preset>| l.into_iter().map(|p| p.name).collect::<Vec<_>>();
    assert_eq!(names(brush_list(&all, true)), ["Grainy", "Powder"]);
    let vector = brush_list(&all, false);
    assert_eq!(names(vector.clone()), ["Ink", "Grainy"]);
    assert!(vector[1].settings.texture.is_some_and(|t| t.vector));
}

/// The pen's tilt and rotation are kept on the line's points (so brushes
/// that follow them still do after editing) and survive saving; lines
/// from a mouse store nothing extra.
#[test]
fn strokes_keep_how_the_pen_was_held() {
    let mut h = rig();
    h.state_mut().s.add_layer();
    let layer = h.state().s.selected;
    h.state_mut().s.tool = crate::session::Tool::Brush;
    let pts = line((-80.0, 0.0), (80.0, 0.0), 8);
    let n = pts.len();
    for (i, &(x, y)) in pts.iter().enumerate() {
        let p = h.state().canvas.to_screen(x, y);
        let phase = match i {
            0 => Phase::Down,
            _ if i + 1 == n => Phase::Up,
            _ => Phase::Move,
        };
        let mut sm = sample(p, phase, 0.8, PenTool::Pen);
        sm.tilt_x = 0.0;
        sm.tilt_y = 35.0;
        sm.rotation = 90.0;
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.state_mut().samples.push(sm);
        h.step();
    }
    h.run_steps(2);
    let st = strokes(&h, layer).last().cloned().expect("a stroke");
    assert!(
        st.points.iter().all(|p| (p.pen.tilt - 35.0).abs() < 0.5),
        "tilt kept"
    );
    assert!(
        st.points.iter().all(|p| (p.pen.azimuth - 90.0).abs() < 0.5),
        "lean direction kept"
    );
    assert!(
        st.points
            .iter()
            .all(|p| (p.pen.rotation - 90.0).abs() < 0.5),
        "barrel kept"
    );
    let json = serde_json::to_string(&st).unwrap();
    let back: symphony_core::stroke::Stroke = serde_json::from_str(&json).unwrap();
    assert_eq!(back.points, st.points, "survives saving");
    // A mouse line saves points without pen data at all.
    let mut flat = st.clone();
    for p in &mut flat.points {
        p.pen = Default::default();
    }
    assert!(!serde_json::to_string(&flat).unwrap().contains("\"pen\""));
}

/// A vector brush (a bitmap brush's tip stamped as shapes): drawn in the
/// Camera view it renders solid where the line is, and the eraser cuts
/// its merged outline into pieces.
#[test]
fn vector_brushes_draw_solid_shapes_and_erase_cleanly() {
    let mut h = rig();
    h.state_mut().s.add_layer();
    let layer = h.state().s.selected;
    {
        let s = &mut h.state_mut().s;
        s.tool = crate::session::Tool::Brush;
        s.brush.min_width = 16.0;
        s.brush.max_width = 16.0;
        s.brush.texture = Some(symphony_core::stroke::StrokeTexture {
            spacing: 0.2,
            vector: true,
            ..Default::default()
        });
    }
    drag(
        &mut h,
        &line((-200.0, 0.0), (200.0, 0.0), 20),
        1.0,
        PenTool::Pen,
    );
    let st = strokes(&h, layer).last().cloned().expect("a stroke");
    assert!(st.texture.is_some_and(|t| t.vector));
    let s = &h.state().s;
    let (w, ht) = (s.doc.settings.width, s.doc.settings.height);
    let img = symphony_render::render_camera(&s.doc, 1, w, ht, None).unwrap();
    // Scene origin is the frame centre; the line runs along y = 0.
    let px = |x: f32, y: f32| {
        let (cx, cy) = ((w as f32 / 2.0 + x) as u32, (ht as f32 / 2.0 + y) as u32);
        img.pixel(cx, cy).unwrap().alpha()
    };
    assert!(px(0.0, 0.0) > 200, "solid on the line");
    assert!(px(0.0, 30.0) < 10, "nothing well off it");
    // Erase across the middle: two pieces, each an outline.
    let d = h.state().s.doc.exposed(layer, 1).unwrap();
    let eraser: Vec<symphony_vector::cut::Disc> = (0..10)
        .map(|i| ([0.0, -20.0 + i as f32 * 4.0], 10.0))
        .collect();
    h.state_mut().s.erase(d, &eraser);
    let pieces = strokes(&h, layer);
    let cut: Vec<_> = pieces
        .iter()
        .filter(|p| p.texture.is_some_and(|t| t.vector))
        .collect();
    assert_eq!(cut.len(), 2, "split in two");
    assert!(
        cut.iter().all(|p| !p.shape.is_empty()),
        "each piece is its outline"
    );
}

/// Real-project stamping cost: `SYMPHONY_PERF_OPEN=<project> cargo test
/// --release -p symphony-app real_scene_stamp_cost -- --ignored --nocapture`.
/// Times stamping every textured stroke at a typical screen scale, one
/// stroke at a time on one thread (the old way) vs in parallel bands.
#[test]
#[ignore = "needs a real project"]
fn real_scene_stamp_cost() {
    let Some(path) = std::env::var_os("SYMPHONY_PERF_OPEN") else {
        return;
    };
    let scene = symphony_io::open(std::path::Path::new(&path)).unwrap();
    let m = symphony_core::math::Affine::translate(1200.0, 700.0)
        .compose(symphony_core::math::Affine::scale(0.9, 0.9));
    let clip = [0, 0, 2600, 1500];
    let strokes: Vec<_> = scene
        .drawings
        .values()
        .flat_map(|d| d.strokes.iter())
        .filter(|s| s.texture.is_some_and(|t| !t.vector))
        .collect();
    let tex = |k: Option<u64>| k.and_then(|k| scene.textures.get(&k));
    let start = std::time::Instant::now();
    for st in &strokes {
        let t = st.texture.unwrap();
        let mut s = symphony_vector::stamp::Stamper::new(t, m, clip);
        let curved = symphony_core::stroke::Stroke {
            points: symphony_vector::curve::spline(&st.points, 0.75 / 0.9),
            ..(*st).clone()
        };
        s.extend(&curved, tex(t.tip), tex(t.grain));
        std::hint::black_box(s.coverage());
    }
    let one = start.elapsed();
    let start = std::time::Instant::now();
    for st in &strokes {
        let t = st.texture.unwrap();
        std::hint::black_box(symphony_vector::stamp::rasterize(
            st,
            &t,
            tex(t.tip),
            tex(t.grain),
            m,
            clip,
        ));
    }
    let bands = start.elapsed();
    let start = std::time::Instant::now();
    let reps: u32 = std::env::var("SYMPHONY_PERF_REPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    for _ in 0..reps {
        std::hint::black_box(symphony_render::render_camera(&scene, 1, 1920, 1080, None));
    }
    println!(
        "{} textured strokes: one thread {:?}, parallel bands {:?}; full camera render 1080p {:?}",
        strokes.len(),
        one,
        bands,
        start.elapsed() / reps
    );
}

/// Export speed on a real project: frames one at a time (the old way) vs
/// a PNG sequence and a GIF through the batched export. `SYMPHONY_PERF_OPEN=
/// <project> cargo test --release -p symphony-app real_scene_export_cost --
/// --ignored --nocapture`.
#[test]
#[ignore = "needs a real project"]
fn real_scene_export_cost() {
    let Some(path) = std::env::var_os("SYMPHONY_PERF_OPEN") else {
        return;
    };
    let scene = symphony_io::open(std::path::Path::new(&path)).unwrap();
    let last = scene.settings.length.clamp(1, 24);
    let (w, h) = (scene.settings.width, scene.settings.height);
    let start = std::time::Instant::now();
    for f in 1..=last {
        std::hint::black_box(symphony_render::render_frame(&scene, f, w, h));
    }
    let one = start.elapsed();
    let dir = std::env::temp_dir().join(format!("symphony-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut times = Vec::new();
    for (format, name) in [
        (symphony_render::Format::PngSequence, "f.png"),
        (symphony_render::Format::AnimatedGif, "a.gif"),
    ] {
        let job = symphony_render::ExportJob {
            format,
            path: dir.join(name),
            first: 1,
            last,
            scale: 1.0,
            codec: None,
            movie_fps: None,
            include_sketch: false,
        };
        let start = std::time::Instant::now();
        symphony_render::export(
            &scene,
            &job,
            &std::sync::atomic::AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        times.push(start.elapsed());
    }
    let _ = std::fs::remove_dir_all(&dir);
    let start = std::time::Instant::now();
    let key = symphony_render::checkpoint::fingerprint(&scene, w, h);
    let hashing = start.elapsed();
    println!(
        "{last} frames at {w}x{h}: rendering one at a time {one:?}; PNG export {:?}, GIF export {:?}; \
         scene fingerprint {hashing:?} ({} chars)",
        times[0],
        times[1],
        key.len()
    );
}

/// A real crash mid-export: run this, kill it (`kill -9`) part way, and
/// run it again; the second run reports the frames it reused.
/// `SYMPHONY_PERF_OPEN=<project> SYMPHONY_EXPORT_TO=<dir> cargo test
/// --release -p symphony-app export_after_a_crash -- --ignored --nocapture`.
#[test]
#[ignore = "needs a real project and a kill"]
fn export_after_a_crash() {
    let (Some(path), Some(to)) = (
        std::env::var_os("SYMPHONY_PERF_OPEN"),
        std::env::var_os("SYMPHONY_EXPORT_TO"),
    ) else {
        return;
    };
    let scene = symphony_io::open(std::path::Path::new(&path)).unwrap();
    let format = match std::env::var("SYMPHONY_EXPORT_FORMAT").as_deref() {
        Ok("gif") => symphony_render::Format::AnimatedGif,
        _ => symphony_render::Format::PngSequence,
    };
    let name = if format == symphony_render::Format::AnimatedGif {
        "shot.gif"
    } else {
        "shot.png"
    };
    let job = symphony_render::ExportJob {
        format,
        path: std::path::Path::new(&to).join(name),
        first: 1,
        last: 120,
        scale: 1.0,
        codec: None,
        movie_fps: None,
        include_sketch: false,
    };
    let done = symphony_render::export(
        &scene,
        &job,
        &std::sync::atomic::AtomicBool::new(false),
        &|d, t| eprintln!("frame {d} of {t}"),
    )
    .unwrap();
    println!("export finished, {} frames reused", done.reused);
}

/// SVG files and vectorized pictures come in as drawings the tools work
/// on: lines on Line Art and colour zones on Colour Art, in palette
/// colours. The eraser cuts both, the Paint tool repaints a zone, and one
/// undo takes the whole import back.
#[test]
fn imported_svg_and_traced_pictures_are_editable() {
    use crate::import::{stage_into, ImportOptions};
    use crate::vector_import::Vectorize;
    use symphony_core::stroke::ArtLayer;
    let dir = std::env::temp_dir().join(format!("symphony-vec-import-{}", std::process::id()));
    let cache = dir.join("cache");
    std::fs::create_dir_all(&dir).unwrap();
    let svg = dir.join("badge.svg");
    std::fs::write(
        &svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90">
            <rect x="20" y="15" width="120" height="60" fill="#3366cc"/>
            <path d="M 20 45 L 140 45" stroke="#111111" stroke-width="6"/>
        </svg>"##,
    )
    .unwrap();
    // Line art on paper, as a scan would be.
    let png = dir.join("sketch.png");
    let mut img = image::RgbaImage::from_pixel(160, 90, image::Rgba([250, 248, 240, 255]));
    for x in 10..150 {
        for y in 60..64 {
            img.put_pixel(x, y, image::Rgba([15, 15, 15, 255]));
        }
    }
    img.save(&png).unwrap();

    let mut s = crate::session::Session::new_scene();
    let swatches = s.doc.palette.swatches.len();
    let opts = ImportOptions {
        as_vectors: true,
        vectorize: Vectorize::LineArt { threshold: 0.5 },
        fps: 24.0,
    };
    let out = stage_into(&[svg, png], &cache, opts);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    assert!(out.groups.is_empty(), "nothing came in as a locked picture");
    assert_eq!(out.vectors.len(), 2);
    let layers = s.layer_count();
    assert_eq!(s.import_vectors(out.vectors), 2);
    assert_eq!(s.layer_count(), layers + 2);
    assert!(
        s.doc.palette.swatches.len() > swatches,
        "imported colours joined the palette"
    );

    // The SVG's drawing: one zone, one line, placed in the scene.
    let svg_layer = (0..s.layer_count())
        .find(|&l| {
            s.doc
                .exposed(l, 1)
                .and_then(|d| s.doc.drawings.get(&d))
                .is_some_and(|d| !d.fills.is_empty())
        })
        .expect("the SVG's layer");
    let d = s.doc.exposed(svg_layer, 1).unwrap();
    let dr = &s.doc.drawings[&d];
    assert_eq!(dr.fills.len(), 1);
    assert_eq!(dr.fills[0].art, ArtLayer::ColourArt);
    assert_eq!(dr.strokes.len(), 1);
    assert_eq!(dr.strokes[0].art, ArtLayer::LineArt);
    assert!(dr.image.is_none());
    let zone_area = |s: &crate::session::Session| -> f32 {
        s.doc.drawings[&d]
            .fills
            .iter()
            .map(|f| symphony_vector::shape::shape_area(&f.contours).abs())
            .sum()
    };
    let before = zone_area(&s);
    // The eraser cuts the line and the zone at the middle.
    s.art = ArtLayer::LineArt;
    s.erase(d, &[([0.0, 0.0], 40.0)]);
    s.end_gesture();
    let dr = &s.doc.drawings[&d];
    assert!(dr.strokes.len() >= 2, "the line was cut in two");
    s.art = ArtLayer::ColourArt;
    s.erase(d, &[([0.0, 0.0], 40.0)]);
    s.end_gesture();
    assert!(
        zone_area(&s) < before - 3000.0,
        "the zone lost the eraser's shape"
    );
    // The Paint tool repaints the zone.
    let red = s.doc.palette.swatches[0].id;
    s.swatch = red;
    let corner = s.doc.drawings[&d].fills[0].contours[0][0];
    let inside = [corner[0] * 0.9, corner[1] * 0.9];
    s.paint_at(svg_layer, 1, inside[0], inside[1], 1.0);
    assert!(s.doc.drawings[&d].fills.iter().any(|f| f.swatch == red));

    // The traced sketch: lines only, no paper.
    let sketch = (0..s.layer_count())
        .find(|&l| {
            l != svg_layer
                && s.doc.exposed(l, 1).is_some_and(|d| {
                    s.doc
                        .drawings
                        .get(&d)
                        .is_some_and(|d| !d.strokes.is_empty())
                })
        })
        .expect("the sketch's layer");
    let sd = &s.doc.drawings[&s.doc.exposed(sketch, 1).unwrap()];
    assert!(sd.fills.is_empty());
    assert!(sd.strokes.iter().all(|st| st.art == ArtLayer::LineArt));

    // Undo the edits: the imported zone renders in its colour; one more
    // undo takes the whole import back.
    while s.history.undo_name() != Some("Import as vector drawing") {
        assert!(
            s.history.undo_len() > 0,
            "the import step is in the history"
        );
        s.undo();
    }
    let img = symphony_render::render_frame(&s.doc, 1, 320, 180).unwrap();
    assert!(
        img.pixels().any(|p| p.0[2] > 150 && p.0[0] < 100),
        "the blue zone shows"
    );
    s.undo();
    assert_eq!(s.layer_count(), layers, "the import is one undo step");
    let _ = std::fs::remove_dir_all(&dir);
}

/// See how a picture traces: `SYMPHONY_TRACE_IN=<image> SYMPHONY_TRACE_OUT=
/// <png> [SYMPHONY_TRACE_COLOURS=8] cargo test --release -p symphony-app
/// trace_a_picture -- --ignored --nocapture`. Prints the time and pieces.
#[test]
#[ignore = "needs a picture"]
fn trace_a_picture() {
    use crate::vector_import::Vectorize;
    let (Some(input), Some(out)) = (
        std::env::var_os("SYMPHONY_TRACE_IN"),
        std::env::var_os("SYMPHONY_TRACE_OUT"),
    ) else {
        return;
    };
    let how = match std::env::var("SYMPHONY_TRACE_COLOURS")
        .ok()
        .and_then(|c| c.parse().ok())
    {
        Some(colours) => Vectorize::Colour { colours },
        None => Vectorize::LineArt { threshold: 0.5 },
    };
    let opts = crate::import::ImportOptions {
        as_vectors: true,
        vectorize: how,
        fps: 24.0,
    };
    let dir = std::env::temp_dir().join("symphony-trace-cache");
    let mut input = std::path::PathBuf::from(input);
    // An SVG is drawn into a picture first (a stand-in for a scan).
    if input.extension().is_some_and(|e| e == "svg") {
        let tree = resvg::usvg::Tree::from_data(
            &std::fs::read(&input).unwrap(),
            &resvg::usvg::Options::default(),
        )
        .unwrap();
        let (w, h) = (tree.size().width() as u32, tree.size().height() as u32);
        let mut pix = resvg::tiny_skia::Pixmap::new(w, h).unwrap();
        pix.fill(resvg::tiny_skia::Color::WHITE);
        resvg::render(&tree, Default::default(), &mut pix.as_mut());
        input = dir.join("drawn.png");
        std::fs::create_dir_all(&dir).unwrap();
        pix.save_png(&input).unwrap();
    }
    let start = std::time::Instant::now();
    let got = crate::import::stage_into(&[input], &dir, opts);
    let traced = start.elapsed();
    assert!(got.problems.is_empty(), "{:?}", got.problems);
    let pieces: usize = got
        .vectors
        .iter()
        .flat_map(|g| &g.frames)
        .map(|a| a.pieces.len())
        .sum();
    let mut s = crate::session::Session::new_scene();
    for l in (0..s.layer_count()).rev() {
        s.delete_layer(l);
    }
    s.import_vectors(got.vectors);
    let img = symphony_render::render_frame(&s.doc, 1, 1920, 1080).unwrap();
    img.save(out).unwrap();
    println!("traced in {traced:?}: {pieces} pieces");
}

/// The Select tool works on colour zones too (imported or painted):
/// clicking one selects it, dragging moves it, Delete removes it, and
/// select all includes zones on the current art layer.
#[test]
fn colour_zones_can_be_selected_moved_and_deleted() {
    use symphony_core::stroke::{ArtLayer, Fill};
    let mut h = rig();
    h.state_mut().s.add_layer();
    let layer = h.state().s.selected;
    // A square zone on Colour Art, through the importer's path.
    {
        let s = &mut h.state_mut().s;
        let col = s.doc.layers[layer].column;
        let d = s.doc.make_drawing(col);
        let did = d.id;
        s.doc.drawings.insert(did, d);
        s.doc.xsheet.column_mut(col).unwrap().set(1, Some(did));
        let swatch = s.doc.palette.swatches[1].id;
        let fill = Fill {
            linked: None,
            id: s.doc.ids.fresh(),
            swatch,
            art: ArtLayer::ColourArt,
            contours: vec![vec![
                [-40.0, -40.0],
                [40.0, -40.0],
                [40.0, 40.0],
                [-40.0, 40.0],
            ]],
        };
        s.doc.drawings.get_mut(&did).unwrap().fills.push(fill);
        s.art = ArtLayer::ColourArt;
        s.tool = Tool::Select;
        s.frame = 1;
    }
    h.run_steps(2);
    let centre = |h: &Harness<'static, Rig>| {
        let f = &fills(h, layer)[0];
        let c = &f.contours[0];
        (
            c.iter().map(|p| p[0]).sum::<f32>() / c.len() as f32,
            c.iter().map(|p| p[1]).sum::<f32>() / c.len() as f32,
        )
    };
    let start = centre(&h);
    // Press inside the zone and drag it 60 units right (the Select tool
    // follows the pointer's button).
    let path = line((0.0, 0.0), (60.0, 0.0), 8);
    for (i, &(x, y)) in path.iter().enumerate() {
        let pos = h.state().canvas.to_screen(x, y);
        h.input_mut().events.push(egui::Event::PointerMoved(pos));
        let press = match i {
            0 => Some(true),
            _ if i + 1 == path.len() => Some(false),
            _ => None,
        };
        if let Some(pressed) = press {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.step();
    }
    h.run_steps(2);
    assert_eq!(
        h.state().s.selection.strokes.len(),
        1,
        "the zone is selected"
    );
    let moved = centre(&h);
    assert!(
        (moved.0 - start.0 - 60.0).abs() < 3.0 && (moved.1 - start.1).abs() < 3.0,
        "{start:?} -> {moved:?}"
    );
    // Select all picks it again; Delete removes it.
    h.state_mut().s.deselect();
    h.state_mut().s.select_all();
    assert_eq!(h.state().s.selection.strokes.len(), 1);
    h.state_mut().s.delete_selection();
    assert!(fills(&h, layer).is_empty());
    h.state_mut().s.undo();
    assert_eq!(fills(&h, layer).len(), 1, "undo brings it back");
}

/// Layered files keep their stacking in the scene (the top layer is drawn
/// over the bottom one, even when both fill the frame), and an animated
/// GIF becomes one layer whose drawings are held as long as its frames.
#[test]
fn layered_files_stack_and_animations_keep_their_timing() {
    use crate::import::{stage_into, ImportOptions};
    let dir = std::env::temp_dir().join(format!("symphony-layered-{}", std::process::id()));
    let cache = dir.join("cache");
    std::fs::create_dir_all(&dir).unwrap();
    let psd = dir.join("rg.psd");
    std::fs::write(
        &psd,
        include_bytes!("../tests/fixtures/two-layers-red-green-1x1.psd"),
    )
    .unwrap();
    let gif = dir.join("blink.gif");
    {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame};
        let mut enc = GifEncoder::new(std::fs::File::create(&gif).unwrap());
        for (c, ms) in [(0u8, 250u32), (255, 125)] {
            let img = image::RgbaImage::from_pixel(16, 9, image::Rgba([c, c, c, 255]));
            enc.encode_frame(Frame::from_parts(
                img,
                0,
                0,
                Delay::from_numer_denom_ms(ms, 1),
            ))
            .unwrap();
        }
    }
    let mut s = crate::session::Session::new_scene();
    for l in (0..s.layer_count()).rev() {
        s.delete_layer(l);
    }
    let opts = ImportOptions {
        fps: 24.0,
        ..Default::default()
    };
    let out = stage_into(&[psd], &cache, opts);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    s.doc.media_dirs = vec![cache.clone()];
    assert_eq!(s.import_images(out.groups), 2);
    // Red is the PSD's top layer: it covers the green one.
    let img = symphony_render::render_frame(&s.doc, 1, 64, 36).unwrap();
    assert_eq!(img.get_pixel(32, 18).0, [255, 0, 0, 255]);

    let out = stage_into(&[gif], &cache, opts);
    assert_eq!(out.groups.len(), 1);
    // 250 ms then 125 ms at 24 fps: 6 frames then 3.
    assert_eq!(out.groups[0].frames.len(), 9);
    assert_eq!(out.groups[0].frames[0].key, out.groups[0].frames[5].key);
    assert_ne!(out.groups[0].frames[5].key, out.groups[0].frames[6].key);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Less common picture formats import too, kept as PNG in the project.
#[test]
fn more_picture_formats_import() {
    let dir = std::env::temp_dir().join(format!("symphony-formats-{}", std::process::id()));
    let cache = dir.join("cache");
    std::fs::create_dir_all(&dir).unwrap();
    let img = image::RgbaImage::from_pixel(12, 6, image::Rgba([40, 90, 200, 255]));
    let mut paths = Vec::new();
    for ext in ["qoi", "exr", "ico", "ppm", "ff", "hdr"] {
        let p = dir.join(format!("swatch-{ext}.{ext}"));
        let ok = match ext {
            "ppm" => image::DynamicImage::ImageRgba8(img.clone())
                .to_rgb8()
                .save(&p),
            "hdr" => image::DynamicImage::ImageRgba8(img.clone())
                .to_rgb32f()
                .save(&p),
            "exr" => image::DynamicImage::ImageRgba8(img.clone())
                .to_rgba32f()
                .save(&p),
            "ff" => image::DynamicImage::ImageRgba8(img.clone())
                .to_rgba16()
                .save(&p),
            _ => img.save(&p),
        };
        ok.unwrap_or_else(|e| panic!("{ext}: {e}"));
        paths.push(p);
    }
    let out = crate::import::stage_into(&paths, &cache, Default::default());
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    let frames: Vec<_> = out.groups.iter().flat_map(|g| &g.frames).collect();
    assert_eq!(frames.len(), 6);
    for f in frames {
        assert!(f.file.ends_with(".png"), "{}", f.file);
        assert_eq!(f.size, [12, 6]);
        let px = image::open(cache.join(&f.file)).unwrap().to_rgba8();
        let p = px.get_pixel(3, 3).0;
        assert!(p[2] > 150 && p[0] < 80, "{}: {p:?}", f.name);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A Mesh Warp bends the drawing under it in renders: a straight line
/// with the grid's middle point pulled down comes out curved, its middle
/// lowered and its ends where they were; the drawing itself is unchanged.
#[test]
fn mesh_warp_bends_the_drawing_in_renders() {
    use symphony_core::graph::NodeKind;
    use symphony_core::stroke::{Point, Stroke};
    let mut s = crate::session::Session::new_scene();
    for l in (1..s.layer_count()).rev() {
        s.delete_layer(l);
    }
    let layer = 0;
    let p = |x: f32| Point {
        x,
        y: 0.0,
        pressure: 1.0,
        width_offset: 0.0,
        pen: Default::default(),
    };
    // Clear the layer's own drawing, then one straight line across.
    let col = s.doc.layers[layer].column;
    let d = s.doc.make_drawing(col);
    let did = d.id;
    s.doc.drawings.insert(did, d);
    s.doc.xsheet.column_mut(col).unwrap().set(1, Some(did));
    let st = Stroke {
        id: s.doc.ids.fresh(),
        kind: StrokeKind::Brush,
        art: Default::default(),
        swatch: s.doc.palette.swatches[0].id,
        min_width: 12.0,
        max_width: 12.0,
        points: vec![p(-600.0), p(600.0)],
        tips: Default::default(),
        texture: None,
        shape: Vec::new(),
    };
    s.doc.drawings.get_mut(&did).unwrap().strokes.push(st);
    s.frame = 1;
    let dark_rows = |s: &crate::session::Session, x: u32| -> Vec<u32> {
        let img = symphony_render::render_frame(&s.doc, 1, 1920, 1080).unwrap();
        (0..1080)
            .filter(|&y| {
                let p = img.get_pixel(x, y).0;
                (p[0] as u32 + p[1] as u32 + p[2] as u32) < 300
            })
            .collect()
    };
    let flat = dark_rows(&s, 960);
    assert!(!flat.is_empty(), "the line shows");
    let node = s.doc.layers[layer].node;
    crate::views::node::insert_near(&mut s, node, crate::views::node::mesh_warp(1920, 1080));
    let warp = s.doc.graph.input(node, 0).unwrap();
    assert_eq!(dark_rows(&s, 960), flat, "a flat grid changes nothing");
    // Pull the middle point (row 2, column 2 of the 4 x 4 grid) down.
    let mut before = s.doc.graph.node(warp).unwrap().clone();
    if let NodeKind::MeshWarp(w) = &mut before.kind {
        w.points[2 * 5 + 2][1] = symphony_core::anim::Value::Constant(150.0);
    }
    *s.doc.graph.node_mut(warp).unwrap() = before;
    let bent = dark_rows(&s, 960);
    let shift = bent[0] as i64 - flat[0] as i64;
    assert!(
        (shift - 150).abs() <= 3,
        "the middle follows the point: {shift}"
    );
    // Near the end (x = 400 + 960), the line hardly moves.
    let end = dark_rows(&s, 960 + 590);
    assert!(end
        .first()
        .is_some_and(|y| (*y as i64 - flat[0] as i64).abs() < 40));
    // The drawing itself is as drawn.
    assert_eq!(s.doc.drawings[&did].strokes[0].points.len(), 2);
}

/// The Text tool: click, type, ⌘↩: the letters land in the drawing as
/// vector shapes in the current colour, on the current art layer, near
/// where you clicked, as one undo step. Esc cancels.
#[test]
fn the_text_tool_types_vector_letters() {
    let mut h = rig();
    h.state_mut().s.add_layer();
    let layer = h.state().s.selected;
    h.state_mut().s.tool = Tool::Text;
    h.run_steps(2);
    let before = strokes(&h, layer).len();
    let at = h.state().canvas.to_screen(-200.0, -50.0);
    let press = |h: &mut Harness<'static, Rig>, pressed: bool| {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    };
    h.input_mut().events.push(egui::Event::PointerMoved(at));
    press(&mut h, true);
    h.step();
    press(&mut h, false);
    h.run_steps(3);
    h.input_mut().events.push(egui::Event::Text("Hi".into()));
    h.run_steps(2);
    h.input_mut().events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    h.run_steps(3);
    let after = strokes(&h, layer);
    if after.len() == before {
        // No fonts on this machine (headless CI): nothing to type with.
        assert!(crate::vector_import::text_shapes("Hi", &Default::default()).is_empty());
        return;
    }
    let new: Vec<_> = after[before..].to_vec();
    assert!(new.len() >= 2, "H and i (with its dot): {}", new.len());
    let s = &h.state().s;
    assert!(new
        .iter()
        .all(|st| st.swatch == s.swatch && st.art == s.art && !st.shape.is_empty()));
    // Near the click (the drawing's own space here is scene space).
    let (lo, _) = symphony_vector::bounds_of(&new).unwrap();
    assert!(
        (lo[0] + 200.0).abs() < 30.0 && (lo[1] + 50.0).abs() < 60.0,
        "{lo:?}"
    );
    h.state_mut().s.undo();
    assert_eq!(strokes(&h, layer).len(), before, "one undo step");
}

/// Mesh Warp in Points mode, puppet style: points placed on an "arm"
/// (a thick line), a mesh built over the artwork, the end point lifted:
/// the arm swings up in renders, its base stays, and a separate shape no
/// point is on (a "ball" below) doesn't move.
#[test]
fn points_warp_bends_only_the_connected_artwork() {
    use symphony_core::graph::NodeKind;
    use symphony_core::stroke::{Point, Stroke};
    use symphony_core::warp::WarpKind;
    let mut s = crate::session::Session::new_scene();
    for l in (1..s.layer_count()).rev() {
        s.delete_layer(l);
    }
    let col = s.doc.layers[0].column;
    let d = s.doc.make_drawing(col);
    let did = d.id;
    s.doc.drawings.insert(did, d);
    s.doc.xsheet.column_mut(col).unwrap().set(1, Some(did));
    let line = |s: &mut crate::session::Session, a: (f32, f32), b: (f32, f32), w: f32| {
        let p = |(x, y): (f32, f32)| Point {
            x,
            y,
            pressure: 1.0,
            width_offset: 0.0,
            pen: Default::default(),
        };
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch: s.doc.palette.swatches[0].id,
            min_width: w,
            max_width: w,
            points: vec![p(a), p(b)],
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        s.doc.drawings.get_mut(&did).unwrap().strokes.push(st);
    };
    line(&mut s, (-400.0, 0.0), (400.0, 0.0), 40.0); // the arm
    line(&mut s, (0.0, 300.0), (10.0, 300.0), 60.0); // the ball
    s.frame = 1;
    let node = s.doc.layers[0].node;
    crate::views::node::insert_near(&mut s, node, crate::views::node::mesh_warp(1920, 1080));
    let warp = s.doc.graph.input(node, 0).unwrap();
    s.select_graph_node(warp, false);
    // Points mode: the shoulder held by two points, the hand at the end.
    if let NodeKind::MeshWarp(w) = &mut s.doc.graph.node_mut(warp).unwrap().kind {
        w.kind = WarpKind::Points;
        w.pins = vec![[-400.0, -10.0], [-400.0, 10.0], [400.0, 0.0]];
        w.pin_moves = vec![
            [
                symphony_core::anim::Value::Constant(0.0),
                symphony_core::anim::Value::Constant(0.0),
            ];
            3
        ];
    }
    let ink_at = |s: &crate::session::Session, x: u32, y: u32| {
        let img = symphony_render::render_frame(&s.doc, 1, 1920, 1080).unwrap();
        let p = img.get_pixel(x, y).0;
        (p[0] as u32 + p[1] as u32 + p[2] as u32) < 300
    };
    // Scene (x, y) is pixel (960 + x, 540 + y) here.
    assert!(ink_at(&s, 960 + 350, 540), "the arm's end, before");
    crate::views::warp_edit::build_mesh(&mut s, warp).unwrap();
    assert!(ink_at(&s, 960 + 350, 540), "building changes nothing yet");
    // Lift the hand 300 up.
    if let NodeKind::MeshWarp(w) = &mut s.doc.graph.node_mut(warp).unwrap().kind {
        w.pin_moves[2][1] = symphony_core::anim::Value::Constant(-300.0);
    }
    let img = symphony_render::render_frame(&s.doc, 1, 1920, 1080).unwrap();
    let ink = |x: u32, y: u32| {
        let p = img.get_pixel(x, y).0;
        (p[0] as u32 + p[1] as u32 + p[2] as u32) < 300
    };
    assert!(!ink(960 + 390, 540), "the end left its old place");
    assert!(
        (180..260).any(|y| ink(960 + 360, y)) || (200..300).any(|y| ink(960 + 300, y)),
        "the end went up"
    );
    assert!(ink(960 - 380, 540), "the shoulder stayed");
    assert!(ink(965, 840), "the ball (no point on it) didn't move");
}

/// Shift+drag from one chart point to the next draws that segment's path:
/// the chart then arcs where the stroke went, as one undo step.
#[test]
fn a_chart_path_is_drawn_between_two_points() {
    use symphony_core::chart::PathKind;
    use symphony_core::graph::NodeKind;
    let mut h = rig();
    let id = {
        let s = &mut h.state_mut().s;
        let mut nodes = crate::views::node::NodeViewState::default();
        crate::views::node::add_from_search(s, &mut nodes, crate::views::node::smart_chart());
        let id = s.selected_node.unwrap();
        s.frame = 1;
        crate::views::chart_edit::place(s, id, [0.0, 0.0]);
        s.frame = 9;
        crate::views::chart_edit::place(s, id, [200.0, 0.0]);
        s.end_gesture();
        id
    };
    h.run_steps(2);
    let chart = |h: &Harness<'static, Rig>| match &h.state().s.doc.graph.node(id).unwrap().kind {
        NodeKind::Chart(c) => (**c).clone(),
        _ => unreachable!(),
    };
    let undo = h.state().s.history.undo_len();
    // An arc 80 up (or down) from the line between the points, in stage units.
    let canvas = &h.state().canvas;
    let points: Vec<egui::Pos2> = (0..=24)
        .map(|i| {
            let t = i as f32 / 24.0;
            canvas.to_screen(t * 200.0, (t * std::f32::consts::PI).sin() * 80.0)
        })
        .collect();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::SHIFT,
    };
    h.input_mut()
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    h.input_mut().events.extend([
        egui::Event::PointerMoved(points[0]),
        button(points[0], true),
    ]);
    h.step();
    for &p in &points[1..] {
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.step();
    }
    h.input_mut().events.push(button(points[24], false));
    h.run_steps(2);
    h.input_mut()
        .events
        .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    let c = chart(&h);
    assert_eq!(c.points[0].path, PathKind::Drawn, "the segment is drawn");
    assert_eq!(c.points.len(), 2, "drawing adds no point");
    let mid = symphony_core::chart::ChartCurve::new(&c)
        .position(5.0)
        .unwrap();
    assert!(
        (mid[1].abs() - 80.0).abs() < 10.0 && (mid[0] - 100.0).abs() < 8.0,
        "{mid:?}"
    );
    assert_eq!(h.state().s.history.undo_len(), undo + 1, "one undo step");
}

/// With Timing on, a drawn path also records how fast it was drawn: a
/// stroke that starts slowly and speeds up puts the chart a quarter of
/// the way along at the middle frame.
#[test]
fn a_drawn_path_can_record_its_timing() {
    use symphony_core::graph::NodeKind;
    let mut h = rig();
    let id = {
        let s = &mut h.state_mut().s;
        let mut nodes = crate::views::node::NodeViewState::default();
        crate::views::node::add_from_search(s, &mut nodes, crate::views::node::smart_chart());
        let id = s.selected_node.unwrap();
        s.frame = 1;
        crate::views::chart_edit::place(s, id, [0.0, 0.0]);
        s.frame = 11;
        crate::views::chart_edit::place(s, id, [200.0, 0.0]);
        s.end_gesture();
        id
    };
    h.state_mut().canvas.chart_edit.draw_path = true;
    h.state_mut().canvas.chart_edit.record_timing = true;
    h.run_steps(2);
    let canvas = &h.state().canvas;
    // Each step is the same time: distance grows as time squared.
    let steps = 40;
    let points: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            canvas.to_screen(t * t * 200.0, 0.0)
        })
        .collect();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.input_mut().events.extend([
        egui::Event::PointerMoved(points[0]),
        button(points[0], true),
    ]);
    h.step();
    for &p in &points[1..] {
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.step();
    }
    h.input_mut().events.push(button(points[steps], false));
    h.run_steps(2);
    let c = match &h.state().s.doc.graph.node(id).unwrap().kind {
        NodeKind::Chart(c) => (**c).clone(),
        _ => unreachable!(),
    };
    assert!(!c.points[0].timing.spacing.is_empty(), "timing recorded");
    let mid = symphony_core::chart::ChartCurve::new(&c)
        .position(6.0)
        .unwrap();
    assert!(
        (mid[0] - 50.0).abs() < 15.0,
        "a quarter along at the middle: {mid:?}"
    );
}

/// A quick drag takes the Mesh Warp point under the press, even when the
/// pointer is nearer a neighbour by the time the drag starts.
#[test]
fn a_quick_warp_drag_moves_the_pressed_point() {
    use symphony_core::graph::NodeKind;
    use symphony_core::warp::WarpKind;
    let mut h = rig();
    let warp = {
        let s = &mut h.state_mut().s;
        let node = s.doc.layers[0].node;
        crate::views::node::insert_near(s, node, crate::views::node::mesh_warp(1920, 1080));
        let warp = s.doc.graph.input(node, 0).unwrap();
        s.select_graph_node(warp, false);
        s.tool = Tool::Transform;
        warp
    };
    h.run_steps(2);
    // Two points 16 screen pixels apart.
    let a = h.state().canvas.to_screen(0.0, 0.0);
    let unit = (h.state().canvas.to_screen(1.0, 0.0) - a).length();
    let gap = 16.0 / unit;
    if let NodeKind::MeshWarp(w) = &mut h.state_mut().s.doc.graph.node_mut(warp).unwrap().kind {
        w.kind = WarpKind::Points;
        w.pins = vec![[0.0, 0.0], [gap, 0.0]];
        w.pin_moves = vec![
            [
                symphony_core::anim::Value::Constant(0.0),
                symphony_core::anim::Value::Constant(0.0),
            ];
            2
        ];
    }
    h.run_steps(2);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.input_mut()
        .events
        .extend([egui::Event::PointerMoved(a), button(a, true)]);
    h.step();
    // The first move lands nearer the second point; then down 60.
    for p in [
        a + egui::vec2(12.0, 0.0),
        a + egui::vec2(12.0, 30.0),
        a + egui::vec2(0.0, 60.0),
    ] {
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.step();
    }
    h.input_mut()
        .events
        .push(button(a + egui::vec2(0.0, 60.0), false));
    h.run_steps(2);
    let NodeKind::MeshWarp(w) = &h.state().s.doc.graph.node(warp).unwrap().kind else {
        unreachable!()
    };
    assert!(
        w.pins[0][1].abs() > 10.0 / unit,
        "the pressed point moved: {:?}",
        w.pins
    );
    assert_eq!(w.pins[1], [gap, 0.0], "its neighbour stayed");
}

/// Deleting from the Node view and Timeline: an added peg or Mesh Warp
/// goes and its chain closes up (the drawing stays under the layer's
/// peg); a Drawing node takes its layer; the Camera and a layer's own peg
/// refuse; one undo brings a whole delete back. Cells and sounds delete
/// too.
#[test]
fn nodes_cells_and_sounds_can_be_deleted_and_undone() {
    use crate::views::node::{delete_nodes, insert_near, mesh_warp};
    use symphony_core::graph::NodeKind;
    let mut s = crate::session::Session::new_scene();
    let layer = s.doc.layers[0];
    let before_links = s.doc.graph.links().to_vec();
    insert_near(&mut s, layer.node, mesh_warp(100, 100));
    insert_near(&mut s, layer.node, NodeKind::Peg(Default::default()));
    let peg = s.doc.graph.input(layer.node, 0).unwrap();
    let warp = s.doc.graph.input(peg, 0).unwrap();
    assert!(matches!(
        s.doc.graph.node(warp).unwrap().kind,
        NodeKind::MeshWarp(_)
    ));
    let version = s.history.undo_len();
    assert_eq!(delete_nodes(&mut s, &[peg, warp]), 2);
    assert!(s.doc.graph.node(peg).is_none() && s.doc.graph.node(warp).is_none());
    assert_eq!(
        s.doc.graph.input(layer.node, 0),
        Some(layer.peg),
        "the chain closed up"
    );
    let mut now = s.doc.graph.links().to_vec();
    let mut was = before_links.clone();
    now.sort_by_key(|l| (l.from, l.to, l.port));
    was.sort_by_key(|l| (l.from, l.to, l.port));
    assert_eq!(now, was);
    assert_eq!(s.history.undo_len(), version + 1, "one undo step");
    s.undo();
    assert!(s.doc.graph.node(peg).is_some() && s.doc.graph.node(warp).is_some());
    assert_eq!(s.doc.graph.input(layer.node, 0), Some(peg));
    // The Camera and a layer's own peg stay.
    let display = s.doc.display;
    assert_eq!(delete_nodes(&mut s, &[display, layer.peg]), 0);
    // A Drawing node takes its layer.
    // The only layer can't go; with another one it can.
    assert_eq!(delete_nodes(&mut s, &[layer.node]), 0);
    s.add_layer();
    let layers = s.layer_count();
    assert_eq!(delete_nodes(&mut s, &[layer.node]), 1);
    assert_eq!(s.layer_count(), layers - 1);
    s.undo();
    assert_eq!(s.layer_count(), layers);
    // Cells: clear keeps the frame, remove pulls the rest back.
    s.selected = s
        .doc
        .layers
        .iter()
        .position(|l| l.node == layer.node)
        .unwrap();
    let col = s.doc.layers[s.selected].column;
    let row = s.selected;
    s.frame = 1;
    let st = symphony_core::stroke::Stroke {
        id: s.doc.ids.fresh(),
        kind: StrokeKind::Brush,
        art: Default::default(),
        swatch: s.swatch,
        min_width: 2.0,
        max_width: 2.0,
        points: vec![
            symphony_core::stroke::Point {
                x: 0.0,
                y: 0.0,
                pressure: 1.0,
                width_offset: 0.0,
                pen: Default::default(),
            };
            2
        ],
        tips: Default::default(),
        texture: None,
        shape: Vec::new(),
    };
    s.commit_stroke(row, 1, st);
    s.change_exposure(1);
    s.change_exposure(1);
    let len = s.doc.xsheet.column(col).unwrap().len();
    assert!(len >= 3, "{len}");
    s.clear_cell();
    assert!(s.doc.exposed(row, 1).is_none());
    assert_eq!(s.doc.xsheet.column(col).unwrap().len(), len);
    s.undo();
    s.remove_frame();
    assert_eq!(s.doc.xsheet.column(col).unwrap().len(), len - 1);
    s.undo();
    assert_eq!(s.doc.xsheet.column(col).unwrap().len(), len);
}

/// The Sketch art layer: drawn on like any other, faint while inking
/// (full while sketching), left out of renders and exports unless asked
/// for, and faded as a whole (two overlapping rough lines don't build up
/// darker where they cross).
#[test]
fn sketches_stay_out_of_exports_unless_included() {
    use symphony_core::stroke::{ArtLayer, Point, Stroke};
    let mut s = crate::session::Session::new_scene();
    s.set_art(ArtLayer::Sketch);
    assert_eq!(s.sketch_opacity(), 1.0, "full while sketching");
    let line = |s: &mut crate::session::Session, a: (f32, f32), b: (f32, f32)| {
        let p = |(x, y): (f32, f32)| Point {
            x,
            y,
            pressure: 1.0,
            width_offset: 0.0,
            pen: Default::default(),
        };
        let st = Stroke {
            id: s.doc.ids.fresh(),
            kind: StrokeKind::Brush,
            art: ArtLayer::Sketch,
            swatch: s.doc.palette.swatches[0].id,
            min_width: 40.0,
            max_width: 40.0,
            points: vec![p(a), p(b)],
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        let layer = s.selected;
        s.commit_stroke(layer, 1, st);
    };
    line(&mut s, (-300.0, 0.0), (300.0, 0.0));
    line(&mut s, (0.0, -300.0), (0.0, 300.0));
    s.set_art(ArtLayer::LineArt);
    assert!(s.sketch_opacity() < 0.5, "faint while inking");
    let dark = |img: &image::RgbaImage, x: u32, y: u32| img.get_pixel(x, y).0[0];
    let plain = symphony_render::render_frame(&s.doc, 1, 960, 540).unwrap();
    assert!(dark(&plain, 480 + 100, 270) > 240, "left out by default");
    let with = symphony_render::render_frame_with(&s.doc, 1, 960, 540, Some(0.4)).unwrap();
    let (one, both) = (dark(&with, 480 + 100, 270), dark(&with, 480, 270));
    assert!(one < 240, "drawn when asked for: {one}");
    assert!(
        (one as i32 - both as i32).abs() <= 2,
        "faded as a whole: {one} on one line, {both} where they cross"
    );
    // Export: only with Include Sketch.
    let dir = std::env::temp_dir().join(format!("symphony-sketch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut job = symphony_render::ExportJob {
        format: symphony_render::Format::PngSequence,
        path: dir.join("f.png"),
        first: 1,
        last: 1,
        scale: 0.5,
        codec: None,
        movie_fps: None,
        include_sketch: false,
    };
    let go = std::sync::atomic::AtomicBool::new(false);
    symphony_render::export(&s.doc, &job, &go, &|_, _| {}).unwrap();
    let out = image::open(dir.join("f_0001.png")).unwrap().to_rgba8();
    assert!(dark(&out, 480 + 50, 270) > 240);
    job.include_sketch = true;
    symphony_render::export(&s.doc, &job, &go, &|_, _| {}).unwrap();
    let out = image::open(dir.join("f_0001.png")).unwrap().to_rgba8();
    assert!(
        dark(&out, 480 + 50, 270) < 128,
        "included: {}",
        dark(&out, 530, 270)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Smart rigs in the app: with the foot anchored, dragging the knee
/// re-poses the leg in one undo step; A cycles the selected bone's anchor
/// through Locked, Aim and none.
#[test]
fn smart_rig_drags_and_anchor_keys() {
    use crate::views::rig_edit::{cycle_anchor, pose_to};
    use symphony_core::graph::{NodeKind, PegParams};
    use symphony_core::rig::{AnchorKind, Bone};
    let mut s = crate::session::Session::new_scene();
    let skeleton = s
        .doc
        .graph
        .add("Skeleton", NodeKind::Skeleton(PegParams::default()));
    let mut up = skeleton;
    let mut bones = Vec::new();
    for i in 0..3 {
        let b = s.doc.graph.add(
            format!("Bone {i}"),
            NodeKind::Bone(Bone {
                length: 100.0,
                ..Bone::default()
            }),
        );
        s.doc.graph.connect(up, b, 0);
        bones.push(b);
        up = b;
    }
    let (knee, foot) = (bones[1], bones[2]);
    s.selected_node = Some(foot);
    let kind = |s: &crate::session::Session| {
        s.doc
            .graph
            .bone(foot)
            .unwrap()
            .anchor
            .as_ref()
            .map(|a| a.kind)
    };
    cycle_anchor(&mut s);
    assert_eq!(kind(&s), Some(AnchorKind::Locked));
    // Pinned a little in from the outstretched tip, so the leg has slack.
    if let Some(NodeKind::Bone(b)) = s.doc.graph.node_mut(foot).map(|n| &mut n.kind) {
        b.anchor.as_mut().unwrap().target = [
            symphony_core::anim::Value::Constant(270.0),
            symphony_core::anim::Value::Constant(0.0),
        ];
    }
    let steps = s.history.undo_len();
    // Two points of one drag, each 100 (the foot's length) from the pin.
    pose_to(&mut s, knee, [170.0, 0.0], false);
    pose_to(&mut s, knee, [175.0, 31.22], false);
    s.end_gesture();
    assert_eq!(s.history.undo_len(), steps + 1, "a drag is one step");
    let knee_tip = s.doc.graph.bone_pose(knee, 1).unwrap().tip();
    assert!((knee_tip.0 - 175.0).abs() < 0.5 && (knee_tip.1 - 31.22).abs() < 0.5);
    let tip = s.doc.graph.bone_pose(foot, 1).unwrap().tip();
    assert!(
        (tip.0 - 270.0).abs() < 0.5 && tip.1.abs() < 0.5,
        "the foot stayed: {tip:?}"
    );
    s.undo();
    assert_eq!(s.doc.graph.bone(knee).unwrap().rotation.at(1), 0.0);
    cycle_anchor(&mut s);
    assert_eq!(kind(&s), Some(AnchorKind::Aim));
    cycle_anchor(&mut s);
    assert_eq!(kind(&s), None);
}

#[test]
fn onion_alignment_moves_the_ghost_and_escape_restores_it() {
    let mut harness = rig();
    harness.state_mut().s.begin_onion_alignment();
    harness.run_steps(2);
    let start = harness.state().canvas.to_screen(0.0, 0.0);
    let end = start + Vec2::new(40.0, 18.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    harness
        .input_mut()
        .events
        .extend([egui::Event::PointerMoved(start), button(start, true)]);
    harness.step();
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(end));
    harness.step();
    harness.input_mut().events.push(button(end, false));
    harness.step();
    assert!(harness.state().s.onion.alignment[0].offset[0] > 0.0);
    harness.state_mut().s.begin_onion_alignment();
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.state().s.onion.alignment_edit.is_none());
    assert_eq!(harness.state().s.onion.alignment[0].offset, [0.0, 0.0]);
}

/// Smart Charts on the canvas: with a new chart selected (Transform),
/// clicking places a point on the current frame; dragging a point moves
/// it as one undo step; the tool stays Transform while the chart is
/// selected.
#[test]
fn a_smart_chart_is_placed_and_dragged_on_the_canvas() {
    use symphony_core::graph::NodeKind;
    let mut h = rig();
    {
        let s = &mut h.state_mut().s;
        let mut nodes = crate::views::node::NodeViewState::default();
        crate::views::node::add_from_search(s, &mut nodes, crate::views::node::smart_chart());
        s.fit_tool_to_context();
        assert_eq!(s.tool, Tool::Transform, "a chart keeps Transform");
    }
    let id = h.state().s.selected_node.unwrap();
    h.run_steps(2);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let press = |h: &mut Harness<'static, Rig>, x: f32, y: f32| {
        let p = h.state().canvas.to_screen(x, y);
        h.input_mut()
            .events
            .extend([egui::Event::PointerMoved(p), button(p, true)]);
        h.step();
        h.input_mut().events.push(button(p, false));
        h.step();
        h.run_steps(1);
    };
    let chart = |h: &Harness<'static, Rig>| match &h.state().s.doc.graph.node(id).unwrap().kind {
        NodeKind::Chart(c) => (**c).clone(),
        _ => unreachable!(),
    };
    h.state_mut().s.frame = 1;
    press(&mut h, 0.0, 0.0);
    h.state_mut().s.frame = 9;
    press(&mut h, 200.0, 0.0);
    let c = chart(&h);
    let placed: Vec<(u32, [i32; 2])> = c
        .points
        .iter()
        .map(|p| (p.frame, [p.pos[0].round() as i32, p.pos[1].round() as i32]))
        .collect();
    assert_eq!(placed, vec![(1, [0, 0]), (9, [200, 0])]);
    // Drag the second point down 100.
    let undo = h.state().s.history.undo_len();
    let start = h.state().canvas.to_screen(200.0, 0.0);
    let end = h.state().canvas.to_screen(200.0, 100.0);
    h.input_mut()
        .events
        .extend([egui::Event::PointerMoved(start), button(start, true)]);
    h.step();
    for i in 1..=5 {
        let p = start + (end - start) * (i as f32 / 5.0);
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.step();
    }
    h.input_mut().events.push(button(end, false));
    h.run_steps(2);
    let moved = chart(&h).point_on(9).unwrap().pos;
    assert!((moved[1] - 100.0).abs() < 1.0, "moved to {moved:?}");
    assert_eq!(chart(&h).points.len(), 2, "a drag adds no point");
    assert_eq!(h.state().s.history.undo_len(), undo + 1, "one undo step");
    // Slide frame 5's tick back towards frame 1: that frame's spacing
    // changes, no point is added.
    let curve = symphony_core::chart::ChartCurve::new(&chart(&h));
    let tick = curve.position(5.0).unwrap();
    let start = h.state().canvas.to_screen(tick[0], tick[1]);
    let back = curve.position(3.0).unwrap();
    let end = h.state().canvas.to_screen(back[0], back[1]);
    h.input_mut()
        .events
        .extend([egui::Event::PointerMoved(start), button(start, true)]);
    h.step();
    for i in 1..=5 {
        let p = start + (end - start) * (i as f32 / 5.0);
        h.input_mut().events.push(egui::Event::PointerMoved(p));
        h.step();
    }
    h.input_mut().events.push(button(end, false));
    h.run_steps(2);
    assert_eq!(chart(&h).points.len(), 2, "sliding a tick adds no point");
    let now = symphony_core::chart::ChartCurve::new(&chart(&h))
        .position(5.0)
        .unwrap();
    let (d_now, d_back) = (
        (now[0] - back[0]).hypot(now[1] - back[1]),
        (tick[0] - back[0]).hypot(tick[1] - back[1]),
    );
    assert!(d_now < d_back * 0.3, "frame 5 slid back: {now:?}");
    // On frame 9, turn the knob to point down the stage's +y axis (90°),
    // then pull the size square out to twice its length (200%).
    h.state_mut().s.frame = 9;
    // The needle shows once switched on (the bar's rotate button).
    h.state_mut().canvas.chart_edit.show_pose = true;
    h.run_steps(2);
    let drag = |h: &mut Harness<'static, Rig>, start: egui::Pos2, end: egui::Pos2| {
        h.input_mut()
            .events
            .extend([egui::Event::PointerMoved(start), button(start, true)]);
        h.step();
        for i in 1..=6 {
            let p = start + (end - start) * (i as f32 / 6.0);
            h.input_mut().events.push(egui::Event::PointerMoved(p));
            h.step();
        }
        h.input_mut().events.push(button(end, false));
        h.run_steps(2);
    };
    let at = h.state().canvas.to_screen(200.0, 100.0);
    let along = |h: &Harness<'static, Rig>, x: f32, y: f32| {
        (h.state().canvas.to_screen(200.0 + x, 100.0 + y) - at).normalized()
    };
    // At 0° the needle points up on screen; 90° turns it a quarter.
    let (plus, minus) = (along(&h, 0.0, 1.0), along(&h, 0.0, -1.0));
    let (up, side) = if plus.y < minus.y {
        (plus, along(&h, -1.0, 0.0))
    } else {
        (minus, along(&h, 1.0, 0.0))
    };
    drag(&mut h, at + up * 56.0, at + side * 56.0);
    let turned = chart(&h).rotation.at(9);
    assert!((turned - 90.0).abs() < 2.0, "turned to {turned}");
    drag(&mut h, at + side * 30.0, at + side * 60.0);
    let scale = chart(&h).scale[0].at(9);
    assert!((scale - 2.0).abs() < 0.1, "scaled to {scale}");
    assert_eq!(
        chart(&h).points.len(),
        2,
        "turning and scaling add no point"
    );
}

/// The Colour view on its own, in List or Swatch mode.
fn colour_view(tiles: bool) -> Harness<'static, Session> {
    let mut h = Harness::builder()
        .with_size(Vec2::new(400.0, 400.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                ui.data_mut(|d| {
                    d.insert_persisted(egui::Id::unique("colour-view-swatch-mode"), tiles)
                });
                crate::views::panels::colour(ui, s);
            },
            Session::new_scene(),
        );
    h.run_steps(2);
    h
}

#[test]
fn a_colour_row_or_tile_picks_its_swatch_for_drawing() {
    for tiles in [false, true] {
        let mut h = colour_view(tiles);
        let shirt = h
            .state()
            .doc
            .palette
            .swatches
            .iter()
            .find(|sw| sw.name == "Shirt")
            .expect("demo palette has Shirt")
            .id;
        h.get_by_label("Shirt").click();
        h.run_steps(2);
        assert_eq!(h.state().swatch, shirt, "tiles: {tiles}");
    }
}

#[test]
fn the_colour_lab_renders_and_explains_a_picked_shadow() {
    use crate::views::colour_lab::{self, LabState};
    struct Lab {
        s: Session,
        lab: LabState,
    }
    let mut h = Harness::builder()
        .with_size(Vec2::new(900.0, 600.0))
        .build_ui_state(
            |ui, l: &mut Lab| colour_lab::ui(ui, &mut l.s, &mut l.lab),
            Lab {
                s: Session::new_scene(),
                lab: LabState::default(),
            },
        );
    // The render runs on a thread; the old picture shows meanwhile.
    for _ in 0..400 {
        h.run_steps(1);
        if h.state().lab.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(h.state().lab.ready(), "the Lab never finished rendering");
    // The shadow side of the sphere, low right: darker than the base, so
    // Multiply can paint it.
    h.state_mut().lab.pick([250, 250]);
    h.run_steps(2);
    h.get_by_label("Multiply");
    h.get_by_label("Add to palette").click();
    h.run_steps(2);
    let count = h.state().s.doc.palette.swatches.len();
    assert_eq!(count, Session::new_scene().doc.palette.swatches.len() + 1);
}

#[test]
fn the_quick_colour_picker_makes_a_new_colour_and_escape_closes_it() {
    use crate::views::colour_picker::Quick;
    struct Q {
        s: Session,
        quick: Quick,
    }
    let mut h = Harness::builder()
        .with_size(Vec2::new(900.0, 800.0))
        .build_ui_state(
            |ui, q: &mut Q| {
                let ctx = ui.ctx().clone();
                q.quick.ui(&ctx, &mut q.s);
            },
            Q {
                s: Session::new_scene(),
                quick: Quick::default(),
            },
        );
    let ctx = h.ctx.clone();
    let current = h.state().s.swatch;
    let before = h.state().s.doc.swatch_rgba(current);
    let count = h.state().s.doc.palette.swatches.len();
    h.state_mut().quick.toggle(&ctx, None);
    h.run_steps(3);
    assert!(h.state().quick.is_open());
    // Opening adds nothing.
    assert_eq!(h.state().s.doc.palette.swatches.len(), count);
    let [r, g, b, _] = before;
    let field = format!("#{r:02X}{g:02X}{b:02X}");
    h.get_all_by_value(&field)
        .next()
        .expect("hex field")
        .click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.get_all_by_value(&field)
        .next()
        .expect("hex field")
        .type_text("#FF8000");
    h.run_steps(2);
    // A new swatch, now current; the old one and its art are untouched.
    let s = &h.state().s;
    assert_eq!(s.doc.palette.swatches.len(), count + 1);
    assert_ne!(s.swatch, current);
    assert_eq!(s.doc.swatch_rgba(s.swatch), [255, 128, 0, before[3]]);
    assert_eq!(s.doc.swatch_rgba(current), before);
    // Escape leaves the field, then closes the picker.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(!h.state().quick.is_open());
    let s = &h.state().s;
    assert_eq!(s.doc.palette.swatches.len(), count + 1);
    assert_eq!(
        s.doc.palette.get(s.swatch).map(|sw| sw.name.as_str()),
        Some("#FF8000")
    );
}

#[test]
fn opening_the_colour_editor_never_changes_the_colour() {
    use crate::views::colour_picker::{layout_id, Quick};
    for layout in 0u8..3 {
        for rgb_sliders in [false, true] {
            let mut h = Harness::builder()
                .with_size(Vec2::new(900.0, 800.0))
                .build_ui_state(
                    move |ui, (s, quick): &mut (Session, Quick)| {
                        ui.data_mut(|d| {
                            d.insert_persisted(layout_id(), layout);
                            d.insert_persisted(egui::Id::unique("colour-editor-rgb"), rgb_sliders);
                        });
                        let ctx = ui.ctx().clone();
                        quick.ui(&ctx, s);
                    },
                    (Session::new_scene(), Quick::default()),
                );
            let ctx = h.ctx.clone();
            // An awkward colour: not on any whole step of H, S, B, L, C or %.
            let id = h.state().0.swatch;
            h.state_mut().0.set_swatch(id, [63, 112, 221, 130]);
            let before = h.state().0.doc.swatch_rgba(id);
            let count = h.state().0.doc.palette.swatches.len();
            h.state_mut().1.toggle(&ctx, None);
            h.run_steps(4);
            assert_eq!(h.state().0.doc.palette.swatches.len(), count);
            assert_eq!(
                h.state().0.doc.swatch_rgba(id),
                before,
                "layout {layout}, rgb {rgb_sliders}"
            );
        }
    }
}

fn quick_rig() -> Harness<'static, (Session, crate::views::colour_picker::Quick)> {
    let mut h = Harness::builder()
        .with_size(Vec2::new(900.0, 800.0))
        // Real frame times, so a tap is shorter than the hold time.
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, (s, quick): &mut (Session, crate::views::colour_picker::Quick)| {
                let ctx = ui.ctx().clone();
                quick.ui(&ctx, s);
            },
            (Session::new_scene(), Default::default()),
        );
    h.run_steps(1);
    h
}

#[test]
fn the_quick_picker_opens_with_the_colour_under_the_pointer() {
    let mut h = quick_rig();
    let pointer = egui::pos2(500.0, 420.0);
    h.hover_at(pointer);
    h.run_steps(1);
    let ctx = h.ctx.clone();
    h.state_mut().1.toggle(&ctx, None);
    h.run_steps(4);
    let marker = ctx
        .data(|d| d.get_temp::<egui::Pos2>(egui::Id::unique("quick-colour-picker").with("marker")))
        .expect("marker");
    assert!(
        (marker - pointer).length() < 1.5,
        "{marker:?} vs {pointer:?}"
    );
}

#[test]
fn holding_the_key_picks_and_letting_go_closes() {
    let key = egui::Key::Q;
    let press = |h: &mut Harness<'static, (Session, crate::views::colour_picker::Quick)>,
                 pressed: bool| {
        h.event(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    };
    // A tap leaves it open.
    let mut h = quick_rig();
    let ctx = h.ctx.clone();
    press(&mut h, true);
    h.state_mut().1.toggle(&ctx, Some(key));
    h.run_steps(1);
    press(&mut h, false);
    h.run_steps(2);
    assert!(h.state().1.is_open(), "a tap keeps it open");
    // Held past the hold time, letting go closes it.
    let mut h = quick_rig();
    let ctx = h.ctx.clone();
    press(&mut h, true);
    h.state_mut().1.toggle(&ctx, Some(key));
    // Key repeat while held doesn't close it.
    h.state_mut().1.toggle(&ctx, Some(key));
    h.run_steps(30);
    assert!(h.state().1.is_open());
    press(&mut h, false);
    h.run_steps(2);
    assert!(!h.state().1.is_open(), "letting go of a held key closes it");
}

fn hold(h: &mut Harness<'static, Rig>, key: egui::Key, pressed: bool) {
    h.event(egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
}

fn wheel(h: &mut Harness<'static, Rig>, notches: f32) {
    let centre = h.state().canvas.to_screen(0.0, 0.0);
    h.event(egui::Event::PointerMoved(centre));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: Vec2::new(0.0, 40.0 * notches),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
}

#[test]
fn hold_r_and_scroll_changes_the_brush_size() {
    let mut h = rig_in(Profile::Symphony);
    h.state_mut().s.tool = Tool::Brush;
    let before = h.state().s.brush.max_width;
    let pan = h.state().canvas.to_screen(0.0, 0.0);
    hold(&mut h, egui::Key::R, true);
    wheel(&mut h, 3.0);
    hold(&mut h, egui::Key::R, false);
    h.run_steps(1);
    let after = h.state().s.brush.max_width;
    assert!(after > before * 1.2, "{before} -> {after}");
    // The wheel adjusted instead of panning.
    assert_eq!(h.state().canvas.to_screen(0.0, 0.0), pan);
}

#[test]
fn hold_w_and_scroll_makes_a_new_colour_with_another_hue() {
    use symphony_core::colour::Oklch;
    let mut h = rig_in(Profile::Symphony);
    let first = h.state().s.swatch;
    let before = h.state().s.doc.swatch_rgba(first);
    let count = h.state().s.doc.palette.swatches.len();
    hold(&mut h, egui::Key::W, true);
    wheel(&mut h, 10.0);
    wheel(&mut h, 5.0);
    hold(&mut h, egui::Key::W, false);
    h.run_steps(1);
    let s = &h.state().s;
    // One new colour for the whole hold; the old one is untouched.
    assert_eq!(s.doc.palette.swatches.len(), count + 1);
    assert_eq!(s.doc.swatch_rgba(first), before);
    assert_ne!(s.swatch, first);
    let hue = |c: [u8; 4]| Oklch::from_srgb([c[0], c[1], c[2]]).h;
    let moved = (hue(s.doc.swatch_rgba(s.swatch)) - hue(before) + 540.0).rem_euclid(360.0) - 180.0;
    assert!(moved.abs() > 10.0, "hue moved {moved}");
}

#[test]
fn a_held_adjust_key_stops_the_pen_drawing() {
    let mut h = rig_in(Profile::Symphony);
    h.state_mut().s.tool = Tool::Brush;
    hold(&mut h, egui::Key::R, true);
    drag(
        &mut h,
        &line((-100.0, 0.0), (100.0, 0.0), 10),
        1.0,
        PenTool::Pen,
    );
    hold(&mut h, egui::Key::R, false);
    assert!(strokes(&h, 0).is_empty());
    // Without the key, the same drag draws.
    drag(
        &mut h,
        &line((-100.0, 0.0), (100.0, 0.0), 10),
        1.0,
        PenTool::Pen,
    );
    assert_eq!(strokes(&h, 0).len(), 1);
}

#[test]
fn the_harmony_profile_keeps_plain_letters_and_scrolling() {
    let mut h = rig();
    h.state_mut().s.tool = Tool::Brush;
    let before = h.state().s.brush.max_width;
    hold(&mut h, egui::Key::R, true);
    wheel(&mut h, 3.0);
    hold(&mut h, egui::Key::R, false);
    assert_eq!(h.state().s.brush.max_width, before);
}

/// A mouse drag in screen points (a pen moves the system pointer too).
fn mouse_drag(h: &mut Harness<'static, Rig>, from: Pos2, to: Pos2, steps: usize) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let down = button(from, true);
    h.event(egui::Event::PointerMoved(from));
    h.event(down);
    for i in 1..=steps {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (i as f32 / steps as f32),
        ));
    }
    let up = button(to, false);
    h.event(up);
    h.run_steps(2);
}

/// The view's angle on screen, in degrees.
fn view_angle(h: &Harness<'static, Rig>) -> f32 {
    let d = h.state().canvas.to_screen(100.0, 0.0) - h.state().canvas.to_screen(0.0, 0.0);
    d.y.atan2(d.x).to_degrees()
}

/// Space is the temporary Hand in both profiles: Space+drag pans and
/// never draws, and letting go draws again.
#[test]
fn holding_space_pans_and_never_draws() {
    for profile in [Profile::Harmony, Profile::Symphony] {
        let mut h = rig_in(profile);
        h.state_mut().s.tool = Tool::Brush;
        let before = h.state().canvas.to_screen(0.0, 0.0);
        hold(&mut h, egui::Key::Space, true);
        mouse_drag(&mut h, before, before + Vec2::new(120.0, 40.0), 8);
        hold(&mut h, egui::Key::Space, false);
        h.run_steps(1);
        let moved = h.state().canvas.to_screen(0.0, 0.0) - before;
        assert!(
            (moved - Vec2::new(120.0, 40.0)).length() < 2.0,
            "{profile:?}: {moved:?}"
        );
        assert!(strokes(&h, 0).is_empty(), "{profile:?}: Space+drag drew");
        assert_eq!(h.state().s.tool, Tool::Brush, "{profile:?}: the tool stays");
    }
}

/// Shift+Space+drag turns the view (the temporary Rotate View).
#[test]
fn holding_shift_space_rotates_the_view() {
    for profile in [Profile::Harmony, Profile::Symphony] {
        let mut h = rig_in(profile);
        h.state_mut().s.tool = Tool::Brush;
        let centre = h.state().canvas.to_screen(0.0, 0.0);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
        hold(&mut h, egui::Key::Space, true);
        mouse_drag(
            &mut h,
            centre + Vec2::new(200.0, 0.0),
            centre + Vec2::new(0.0, 200.0),
            12,
        );
        hold(&mut h, egui::Key::Space, false);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
        let angle = view_angle(&h);
        assert!((angle - 90.0).abs() < 5.0, "{profile:?}: {angle}");
        assert!(
            strokes(&h, 0).is_empty(),
            "{profile:?}: Shift+Space+drag drew"
        );
    }
}

/// Typing in the Text tool: the letters are text, not held adjust keys.
#[test]
fn typing_adjust_letters_in_the_text_tool_adjusts_nothing() {
    let mut h = rig_in(Profile::Symphony);
    h.state_mut().s.tool = Tool::Text;
    h.run_steps(2);
    let at = h.state().canvas.to_screen(-200.0, -50.0);
    mouse_drag(&mut h, at, at, 1);
    h.run_steps(3);
    let swatches = h.state().s.doc.palette.swatches.len();
    let size = h.state().s.brush.max_width;
    for key in [egui::Key::W, egui::Key::R, egui::Key::I] {
        hold(&mut h, key, true);
        wheel(&mut h, 4.0);
        hold(&mut h, key, false);
    }
    h.run_steps(2);
    assert_eq!(h.state().s.doc.palette.swatches.len(), swatches);
    assert_eq!(h.state().s.brush.max_width, size);
}

/// Letting go of an adjust key gives the wheel back to panning straight
/// away (the smoothed-scroll tail aside).
#[test]
fn after_an_adjust_hold_the_wheel_pans_again() {
    let mut h = rig_in(Profile::Symphony);
    hold(&mut h, egui::Key::R, true);
    wheel(&mut h, 3.0);
    hold(&mut h, egui::Key::R, false);
    h.run_steps(30);
    let before = h.state().canvas.to_screen(0.0, 0.0);
    wheel(&mut h, 2.0);
    h.run_steps(30);
    assert_ne!(h.state().canvas.to_screen(0.0, 0.0), before);
}

/// A tool key held over the canvas (main.rs begins the hold; here it's
/// begun by hand): the wheel sizes the tool, the drag still draws.
#[test]
fn a_held_tool_key_sizes_the_tool_with_the_wheel_and_still_draws() {
    use crate::tool_hold::Holds;
    let mut h = rig_in(Profile::Symphony);
    h.state_mut().s.tool = Tool::Eraser;
    let ctx = h.ctx.clone();
    let mut holds: Holds<Tool> = Holds::default();
    hold(&mut h, egui::Key::E, true);
    holds.begin(&ctx, egui::Key::E, Tool::Brush, Tool::Eraser);
    let (eraser, brush) = (h.state().s.eraser.max_width, h.state().s.brush.max_width);
    let pan = h.state().canvas.to_screen(0.0, 0.0);
    wheel(&mut h, 3.0);
    assert!(h.state().s.eraser.max_width > eraser * 1.2);
    assert_eq!(h.state().s.brush.max_width, brush, "only the held tool");
    assert_eq!(
        h.state().canvas.to_screen(0.0, 0.0),
        pan,
        "the wheel didn't pan"
    );
    // Hold B on the Brush: the drag draws.
    h.state_mut().s.tool = Tool::Brush;
    drag(
        &mut h,
        &line((-100.0, 0.0), (100.0, 0.0), 10),
        1.0,
        PenTool::Pen,
    );
    assert_eq!(strokes(&h, 0).len(), 1);
    // Letting go: the resize made the hold temporary.
    hold(&mut h, egui::Key::E, false);
    h.run_steps(1);
    assert_eq!(holds.update(&ctx, Tool::Eraser), Some(Tool::Brush));
    assert!(!crate::tool_hold::key_down(&ctx));
}

/// Holding Zoom's key, the wheel zooms; holding Hand's, it turns the view.
#[test]
fn held_zoom_and_hand_keys_zoom_and_turn_with_the_wheel() {
    use crate::tool_hold::Holds;
    let mut h = rig_in(Profile::Symphony);
    let ctx = h.ctx.clone();
    let mut holds: Holds<Tool> = Holds::default();
    h.state_mut().s.tool = Tool::Zoom;
    hold(&mut h, egui::Key::Z, true);
    holds.begin(&ctx, egui::Key::Z, Tool::Brush, Tool::Zoom);
    let span = |h: &Harness<'static, Rig>| {
        (h.state().canvas.to_screen(100.0, 0.0) - h.state().canvas.to_screen(0.0, 0.0)).length()
    };
    let before = span(&h);
    wheel(&mut h, 4.0);
    assert!(span(&h) > before * 1.2, "{before} -> {}", span(&h));
    hold(&mut h, egui::Key::Z, false);
    h.run_steps(1);
    assert_eq!(holds.update(&ctx, Tool::Zoom), Some(Tool::Brush));
    h.run_steps(30);

    h.state_mut().s.tool = Tool::Hand;
    hold(&mut h, egui::Key::H, true);
    holds.begin(&ctx, egui::Key::H, Tool::Brush, Tool::Hand);
    let angle = view_angle(&h);
    wheel(&mut h, 5.0);
    assert!((view_angle(&h) - angle).abs() > 5.0);
}

/// The Zoom tool zooms by dragging too (right or up zooms in), for a pen.
#[test]
fn dragging_with_the_zoom_tool_zooms() {
    let mut h = rig_in(Profile::Symphony);
    h.state_mut().s.tool = Tool::Zoom;
    let at = h.state().canvas.to_screen(0.0, 0.0);
    let span = |h: &Harness<'static, Rig>| {
        (h.state().canvas.to_screen(100.0, 0.0) - h.state().canvas.to_screen(0.0, 0.0)).length()
    };
    let before = span(&h);
    mouse_drag(&mut h, at, at + Vec2::new(80.0, 0.0), 8);
    assert!(span(&h) > before * 1.5, "{before} -> {}", span(&h));
    assert!(strokes(&h, 0).is_empty());
}

/// The Line tool's shapes: dragged corner to corner as one closed stroke;
/// Shift makes them even (a circle, a square, an equal-sided triangle) and
/// Alt draws from the centre. A click alone draws nothing.
#[test]
fn the_line_tool_draws_closed_shapes() {
    use crate::session::LineShape;
    let mut h = rig();
    h.state_mut().s.add_layer();
    let layer = h.state().s.selected;
    h.state_mut().s.tool = Tool::Line;
    let mods = |h: &mut Harness<'static, Rig>, m: egui::Modifiers| {
        h.input_mut().events.push(egui::Event::ModifiersChanged(m));
    };
    let shape = |h: &mut Harness<'static, Rig>,
                 kind: LineShape,
                 m: egui::Modifiers,
                 from: (f32, f32),
                 to: (f32, f32)| {
        h.state_mut().s.line_shape = kind;
        let before = strokes(h, layer).len();
        mods(h, m);
        drag(
            h,
            &[from, ((from.0 + to.0) / 2.0, from.1), to, to],
            1.0,
            PenTool::Pen,
        );
        mods(h, egui::Modifiers::NONE);
        let all = strokes(h, layer);
        assert_eq!(all.len(), before + 1, "{kind:?}: one stroke");
        let st = all.last().cloned().unwrap();
        let (first, last) = (st.points[0], *st.points.last().unwrap());
        assert!(
            (first.x - last.x).abs() < 0.01 && (first.y - last.y).abs() < 0.01,
            "{kind:?}: closed"
        );
        let xs = st.points.iter().map(|p| p.x);
        let ys = st.points.iter().map(|p| p.y);
        let b = [
            xs.clone().fold(f32::MAX, f32::min),
            ys.clone().fold(f32::MAX, f32::min),
            xs.fold(f32::MIN, f32::max),
            ys.fold(f32::MIN, f32::max),
        ];
        (st, b)
    };
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.5);

    let (st, b) = shape(
        &mut h,
        LineShape::Rectangle,
        egui::Modifiers::NONE,
        (-100.0, -50.0),
        (100.0, 60.0),
    );
    assert!(near(b, [-100.0, -50.0, 100.0, 60.0]), "rectangle box {b:?}");
    for (cx, cy) in [
        (-100.0, -50.0),
        (100.0, -50.0),
        (100.0, 60.0),
        (-100.0, 60.0),
    ] {
        assert!(
            st.points
                .iter()
                .any(|p| (p.x - cx).abs() < 0.5 && (p.y - cy).abs() < 0.5),
            "a corner at {cx},{cy}"
        );
    }

    // Shift: a circle, as wide as the drag.
    let (st, b) = shape(
        &mut h,
        LineShape::Ellipse,
        egui::Modifiers::SHIFT,
        (0.0, 0.0),
        (120.0, 50.0),
    );
    assert!(near(b, [0.0, 0.0, 120.0, 120.0]), "circle box {b:?}");
    assert!(st
        .points
        .iter()
        .all(|p| ((p.x - 60.0).hypot(p.y - 60.0) - 60.0).abs() < 0.5));

    // Alt: from the centre; the apex is at the top.
    let (st, b) = shape(
        &mut h,
        LineShape::Triangle,
        egui::Modifiers::ALT,
        (0.0, 0.0),
        (60.0, 90.0),
    );
    assert!(near(b, [-60.0, -90.0, 60.0, 90.0]), "triangle box {b:?}");
    assert!(
        st.points
            .iter()
            .any(|p| p.x.abs() < 0.5 && (p.y + 90.0).abs() < 0.5),
        "apex"
    );

    // Shift: equal sides (height = width × √3/2).
    let (_, b) = shape(
        &mut h,
        LineShape::Triangle,
        egui::Modifiers::SHIFT,
        (0.0, 0.0),
        (100.0, 10.0),
    );
    assert!(
        near(b, [0.0, 0.0, 100.0, 100.0 * 3f32.sqrt() / 2.0]),
        "equilateral box {b:?}"
    );

    // A click is not a shape.
    h.state_mut().s.line_shape = LineShape::Rectangle;
    let before = strokes(&h, layer).len();
    drag(&mut h, &[(10.0, 10.0), (10.0, 10.0)], 1.0, PenTool::Pen);
    assert_eq!(strokes(&h, layer).len(), before);
}

/// Time-lapse: a finished stroke is recorded in Symphony's folder, the
/// project keeps only the link, and the recording moves into the project
/// folder and back on request.
#[test]
fn a_stroke_is_recorded_into_the_time_lapse_and_moves_with_the_project() {
    use crate::timelapse::{self, Recorder};
    use symphony_render::timelapse::Recording;
    let root = std::env::temp_dir().join(format!("symphony-tl-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut rec = Recorder::new(true, Some(root.join("store")));
    let mut h = rig();
    let settle = |rec: &Recorder| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while rec.busy() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!rec.busy(), "the recorder finished");
        assert_eq!(rec.take_problem(), None);
    };
    let ctx = h.ctx.clone();
    rec.tick(&mut h.state_mut().s, &ctx);
    assert!(
        h.state().s.doc.timelapse.is_none(),
        "nothing recorded before a change"
    );
    drag(
        &mut h,
        &line((-200.0, 0.0), (200.0, 80.0), 12),
        1.0,
        PenTool::Pen,
    );
    h.step();
    rec.tick(&mut h.state_mut().s, &ctx);
    settle(&rec);
    let folder = rec.folder_of(&h.state().s).expect("linked");
    assert!(
        folder.starts_with(root.join("store")),
        "kept in Symphony's folder"
    );
    let file = folder.join(symphony_render::timelapse::FILE);
    let mut r = Recording::open(&file).expect("recorded");
    assert_eq!(r.len(), 1);
    let picture = r.frame(0).unwrap();
    assert!(
        picture.pixels().any(|p| p.0[0] < 128),
        "the stroke is in the picture"
    );

    // Saved, the project holds the link and nothing else of it.
    let project = root.join("Shot.symphony");
    std::fs::create_dir_all(&project).unwrap();
    symphony_io::save(&h.state().s.doc, &project).unwrap();
    h.state_mut().s.path = Some(project.clone());
    assert!(!project.join(timelapse::IN_PROJECT).exists());

    rec.pack(&h.state().s, true);
    settle(&rec);
    assert!(timelapse::packed(&project));
    assert_eq!(
        rec.folder_of(&h.state().s),
        Some(project.join(timelapse::IN_PROJECT))
    );
    // It carries on recording where it is now.
    drag(
        &mut h,
        &line((-200.0, -90.0), (200.0, -90.0), 12),
        1.0,
        PenTool::Pen,
    );
    h.step();
    rec.tick(&mut h.state_mut().s, &ctx);
    settle(&rec);
    let inside = project
        .join(timelapse::IN_PROJECT)
        .join(symphony_render::timelapse::FILE);
    assert_eq!(Recording::open(&inside).unwrap().len(), 2);

    rec.pack(&h.state().s, false);
    settle(&rec);
    assert!(!timelapse::packed(&project));
    assert_eq!(Recording::open(&file).unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn onion_zero_omits_that_side_and_alignment_follows_the_visible_side() {
    let mut s = Session::new_scene();
    for frame in 1..=3 {
        s.frame = frame;
        s.new_drawing();
    }
    s.frame = 2;
    s.onion_set(true, 0);
    s.onion_set(false, 1);
    let next = s.doc.exposed(0, 3).unwrap();
    assert_eq!(s.onion_drawings(), (vec![], vec![next]));
    s.begin_onion_alignment();
    assert_eq!(s.onion.alignment_edit.unwrap().1, 1);
    s.onion_step(true, 1);
    s.onion_step(false, -1);
    assert_eq!(s.onion.alignment_edit.unwrap().1, 0);
    assert_eq!(
        s.onion_drawings(),
        (vec![s.doc.exposed(0, 1).unwrap()], vec![])
    );
    s.onion_step(true, -1);
    assert!(s.onion.alignment_edit.is_none());
    s.begin_onion_alignment();
    assert!(s.onion.alignment_edit.is_none());
    assert_eq!(s.onion_drawings(), (vec![], vec![]));
    s.onion_set(false, 1);
    s.onion_set(true, 1);
    s.frame = 1;
    s.begin_onion_alignment();
    assert_eq!(s.onion.alignment_edit.unwrap().1, 1);
    s.toggle_onion();
    assert!(s.onion.alignment_edit.is_none());
}

#[test]
fn repeated_save_keeps_the_latest_requested_snapshot_including_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Pose.symphony");
    let mut s = Session::new_scene();
    let ctx = egui::Context::default();
    let mut job = crate::Saving::start(&ctx, s.doc.clone(), path.clone(), true, None);
    job.queue(&s.doc);
    assert!(job.queued.is_none());
    s.new_drawing();
    job.queue(&s.doc);
    s.frame = 2;
    s.new_drawing();
    job.queue(&s.doc);
    s.undo();
    job.queue(&s.doc);
    s.redo();
    let timeout = std::time::Duration::from_secs(15);
    job.result.recv_timeout(timeout).unwrap().unwrap();
    assert!(symphony_io::open(&path).unwrap().exposed(0, 1).is_none());
    let latest = crate::Saving::start(&ctx, *job.queued.unwrap(), path.clone(), false, None);
    latest.result.recv_timeout(timeout).unwrap().unwrap();
    let saved = symphony_io::open(&path).unwrap();
    assert!(saved.exposed(0, 1).is_some());
    assert!(saved.exposed(0, 2).is_none());
    assert!(s.doc.exposed(0, 2).is_some());
}

#[test]
fn dropper_obeys_art_visibility_and_can_read_a_locked_layer() {
    let mut h = rig();
    let line_colour = h.state().s.swatch;
    brush_line(&mut h, (-100., 0.), (100., 0.));
    let s = &mut h.state_mut().s;
    let sketch = s.doc.palette.swatches[1].id;
    s.set_art(ArtLayer::Sketch);
    s.swatch = sketch;
    brush_line(&mut h, (-100., 0.), (100., 0.));
    let s = &mut h.state_mut().s;
    s.art_preview = false;
    s.swatch = line_colour;
    s.pick_colour(true, 0., 0., 1.);
    assert_eq!(s.swatch, sketch);
    let col = s.doc.layers[0].column;
    s.doc.xsheet.column_mut(col).unwrap().locked = true;
    s.tool = Tool::Dropper;
    let version = s.doc.version;
    click(&mut h, 0., 0.);
    assert_eq!(h.state().s.swatch, line_colour);
    assert_eq!(h.state().s.doc.version, version);
}

#[test]
fn locked_art_survives_selection_commands_and_erase_through_layers() {
    let mut h = rig();
    brush_line(&mut h, (-150., 0.), (150., 0.));
    let s = &mut h.state_mut().s;
    let col = s.doc.layers[0].column;
    s.select_all();
    s.doc.xsheet.column_mut(col).unwrap().locked = true;
    let version = s.doc.version;
    let ids = s.selection.strokes.clone();
    assert!(!ids.is_empty());
    s.swatch = s.doc.palette.swatches[1].id;
    s.fill_selection();
    s.flip_selection(true);
    s.create_colour_art(0, 1);
    s.delete_selection();
    s.cut_selection();
    s.new_drawing();
    s.copy_selection();
    s.paste();
    assert_eq!(s.doc.version, version);
    assert_eq!(s.selection.strokes, ids);
    s.deselect();
    s.copy_selection();
    s.add_layer();
    let top = s.selected;
    s.paste();
    assert_eq!(strokes(&h, top).len(), 1);
    let bottom = 1 - top;
    h.state_mut().s.erase_all_layers = true;
    h.state_mut().s.erase_all_frames = true;
    erase_line(&mut h, (0., -60.), (0., 60.));
    assert_eq!(strokes(&h, top).len(), 2);
    assert_eq!(strokes(&h, bottom).len(), 1);
    h.state_mut().s.undo();
    assert_eq!(strokes(&h, top).len(), 1);
    h.state_mut().s.redo();
    assert_eq!(strokes(&h, bottom).len(), 1);
}

#[test]
fn focused_segments_move_on_their_own_axis_and_stop_at_the_ends() {
    for (vertical, next, back) in [
        (false, egui::Key::ArrowRight, egui::Key::ArrowLeft),
        (true, egui::Key::ArrowDown, egui::Key::ArrowUp),
    ] {
        let mut h = Harness::builder()
            .with_size(Vec2::new(340., 190.))
            .build_ui_state(
                move |ui, value| {
                    symphony_ui::widgets::segmented(
                        ui,
                        "keys",
                        value,
                        &[(0, "First"), (1, "Second"), (2, "Third")],
                        vertical,
                    );
                },
                0,
            );
        h.run_steps(2);
        h.get_by_label("First").click();
        h.run_steps(3);
        for (key, expected) in [
            (next, 1),
            (next, 2),
            (next, 2),
            (back, 1),
            (back, 0),
            (back, 0),
        ] {
            h.key_press(key);
            h.run_steps(3);
            assert_eq!(*h.state(), expected);
        }
    }
}

#[test]
fn palette_actions_clear_the_mode_switch_in_a_small_dock() {
    let mut h = Harness::builder()
        .with_size(Vec2::new(182., 350.))
        .build_ui_state(crate::views::panels::colour, Session::new_scene());
    h.run_steps(3);
    let grid = h.get_by_label("Grid").rect();
    let add = h.get_by_label("Add colour").rect();
    assert!(!grid.intersects(add));
    assert!(h.get_by_label("Remove colour").rect().right() <= 182.);
}

#[test]
fn a_long_property_heading_reserves_a_help_target() {
    let title = "A production palette with an unusually long name";
    let mut h = Harness::builder()
        .with_size(Vec2::new(184., 180.))
        .build_ui(|ui| {
            symphony_ui::form::header(ui, title, true);
        });
    h.run_steps(3);
    let help = h
        .get_by_label(&format!("Open the manual at {title}"))
        .rect();
    assert!(help.right() <= 184. && help.width() >= 23.);
    assert!(h.get_by_label(title).rect().right() <= help.left());
}

fn add_guide(h: &mut Harness<'static, Rig>, kind: symphony_core::guide::GuideKind) {
    let s = &mut h.state_mut().s;
    s.add_guide(kind);
    let g = s.doc.guides.current_mut().unwrap();
    g.origin = [0.0, 0.0];
}

#[test]
fn a_symmetry_guide_mirrors_a_line_in_the_same_undo_step() {
    let mut h = rig();
    add_guide(&mut h, symphony_core::guide::GuideKind::Symmetry);
    brush_line(&mut h, (50.0, -40.0), (150.0, -40.0));
    let st = strokes(&h, 0);
    assert_eq!(st.len(), 2);
    let xs: Vec<f32> = st[1].points.iter().map(|p| p.x).collect();
    assert!(xs.iter().all(|&x| (-151.0..=-49.0).contains(&x)), "{xs:?}");
    h.state_mut().s.undo();
    assert!(strokes(&h, 0).is_empty());
}

#[test]
fn a_line_drawn_toward_a_vanishing_point_lands_on_its_ray() {
    let mut h = rig();
    add_guide(&mut h, symphony_core::guide::GuideKind::OnePoint);
    // Wobbly, heading roughly for the point at the middle.
    let pts: Vec<(f32, f32)> = (0..=20)
        .map(|i| {
            let t = i as f32 / 20.0;
            let wobble = if i % 2 == 0 { 6.0 } else { -6.0 };
            (400.0 - 300.0 * t, 300.0 - 225.0 * t + wobble * t)
        })
        .collect();
    h.state_mut().s.tool = Tool::Brush;
    drag(&mut h, &pts, 1.0, PenTool::Pen);
    let st = strokes(&h, 0);
    assert_eq!(st.len(), 1);
    for p in &st[0].points {
        // On the line from (400, 300) to the point at (0, 0).
        let cross = p.x * 300.0 - p.y * 400.0;
        assert!(cross.abs() / 500.0 < 1.5, "{p:?} is off the ray");
    }
}

#[test]
fn a_loop_carries_a_line_across_its_seam() {
    let mut h = rig();
    add_guide(&mut h, symphony_core::guide::GuideKind::Loop);
    let width = h.state().s.doc.guides.list[0].loop_width;
    h.state_mut().s.doc.guides.snap = false;
    brush_line(&mut h, (0.0, 100.0), (120.0, 100.0));
    let st = strokes(&h, 0);
    assert!(st.len() >= 3, "the line and a copy a turn either side");
    let starts: Vec<f32> = st.iter().map(|s| s.points[0].x).collect();
    assert!(starts.iter().any(|x| (x - width).abs() < 1.0), "{starts:?}");
    assert!(starts.iter().any(|x| (x + width).abs() < 1.0), "{starts:?}");
}

#[test]
fn erasing_with_a_mirror_erases_the_mirrored_line_too() {
    let mut h = rig();
    add_guide(&mut h, symphony_core::guide::GuideKind::Symmetry);
    h.state_mut().s.doc.guides.snap = false;
    brush_line(&mut h, (60.0, -100.0), (60.0, 100.0));
    assert_eq!(strokes(&h, 0).len(), 2);
    // Across the right-hand line only; the left one goes with it.
    erase_line(&mut h, (20.0, 0.0), (100.0, 0.0));
    let st = strokes(&h, 0);
    let left_cut = st
        .iter()
        .filter(|s| s.points.iter().all(|p| p.x < 0.0))
        .count();
    assert_eq!(
        left_cut,
        2,
        "the mirrored line is cut in two as well: {}",
        st.len()
    );
}

#[test]
fn a_fill_and_its_mirror_undo_together() {
    let mut h = rig();
    add_guide(&mut h, symphony_core::guide::GuideKind::Symmetry);
    h.state_mut().s.doc.guides.snap = false;
    draw_square(&mut h, 40.0, -60.0, 140.0, 60.0);
    h.state_mut().s.tool = Tool::Paint;
    click(&mut h, 90.0, 0.0);
    assert_eq!(fills(&h, 0).len(), 2);
    h.state_mut().s.undo();
    assert!(fills(&h, 0).is_empty());
    assert_eq!(strokes(&h, 0).len(), 2);
}

#[test]
fn a_picked_guide_direction_wins_over_the_closest() {
    let mut h = rig();
    add_guide(&mut h, symphony_core::guide::GuideKind::OnePoint);
    // One point's directions: along the horizon, upright, to the point.
    h.state_mut().s.guide_axis = Some(1);
    brush_line(&mut h, (100.0, 200.0), (300.0, 230.0));
    let st = strokes(&h, 0);
    assert!(
        st[0].points.iter().all(|p| (p.x - 100.0).abs() < 0.5),
        "upright, as picked: {:?}",
        st[0].points.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>()
    );
}

#[test]
fn two_sketched_edges_move_a_vanishing_point_where_they_meet() {
    let mut h = rig();
    add_guide(&mut h, symphony_core::guide::GuideKind::OnePoint);
    h.state_mut().s.tool = Tool::Guides;
    h.state_mut().s.guide_find = Some(Vec::new());
    h.run_steps(1);
    let at = |h: &Harness<'static, Rig>, x: f32, y: f32| h.state().canvas.to_screen(x, y);
    let (a, b) = (at(&h, -300.0, 200.0), at(&h, -150.0, 125.0));
    mouse_drag(&mut h, a, b, 6);
    let (a, b) = (at(&h, -300.0, -100.0), at(&h, -150.0, -25.0));
    mouse_drag(&mut h, a, b, 6);
    let s = &h.state().s;
    assert!(s.guide_find.is_none(), "done after two edges");
    let o = s.doc.guides.list[0].origin;
    assert!(
        (o[0] - 0.0).abs() < 2.0 && (o[1] - 50.0).abs() < 2.0,
        "{o:?}"
    );
    // One undo step puts it back.
    h.state_mut().s.undo();
    assert_eq!(h.state().s.doc.guides.list[0].origin, [0.0, 0.0]);
}

#[test]
fn dragging_a_guide_point_moves_it_and_undoes_in_one_step() {
    let mut h = rig();
    add_guide(&mut h, symphony_core::guide::GuideKind::OnePoint);
    h.state_mut().s.tool = Tool::Guides;
    h.run_steps(1);
    let at = |h: &Harness<'static, Rig>, x: f32, y: f32| h.state().canvas.to_screen(x, y);
    let (a, b) = (at(&h, 0.0, 0.0), at(&h, 120.0, -80.0));
    mouse_drag(&mut h, a, b, 8);
    let o = h.state().s.doc.guides.list[0].origin;
    assert!(
        (o[0] - 120.0).abs() < 2.0 && (o[1] + 80.0).abs() < 2.0,
        "{o:?}"
    );
    let steps = h.state().s.history.steps();
    h.state_mut().s.undo();
    assert_eq!(h.state().s.doc.guides.list[0].origin, [0.0, 0.0]);
    assert!(steps >= 1);
}
