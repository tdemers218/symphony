//! A swatch's dynamic colours (docs/plans/colour-system.md, Phase 2), in
//! the colour editor: what changes the colour as it's painted, each with an
//! on/off switch, one Amount slider and its own few options, and a live
//! preview drawn through the same evaluator the canvas and the render use.

use eframe::egui::{self, Color32, Pos2, Sense};
use symphony_core::dynamics::{Behaviour, Dynamics, Frequency, Kind, StrokePaint};
use symphony_core::id::Id;
use symphony_core::stroke::{Point, Stroke, StrokeKind};
use symphony_ui::{theme, widgets};

use super::colour_picker as picker;

/// A behaviour offered: its name, what it does, and its starting values.
type Offer = (&'static str, &'static str, Behaviour);

/// The behaviours offered, in groups, with what they do.
fn offers(base: [u8; 4]) -> Vec<(&'static str, Vec<Offer>)> {
    let [r, g, b, _] = base;
    // A gradient's other end starts as a lighter, warmer version of the base.
    let warm = [
        r.saturating_add(70),
        g.saturating_add(40),
        b.saturating_sub(20),
    ];
    vec![
        (
            "Each stroke",
            vec![
                (
                    "Hue per stroke",
                    "Every stroke a different hue, all as light as each other",
                    Behaviour::hue_per_stroke(),
                ),
                (
                    "Value per stroke",
                    "Every stroke lighter or darker, all the same hue",
                    Behaviour::value_per_stroke(),
                ),
                (
                    "Mix of colours",
                    "Every stroke one of a few colours",
                    Behaviour::mix(vec![warm]),
                ),
                (
                    "Natural variation",
                    "A slight wobble in every stroke, like real paint",
                    Behaviour::natural(),
                ),
            ],
        ),
        (
            "Along the stroke",
            vec![
                (
                    "Hue along the stroke",
                    "The hue drifts as you draw, keeping its value",
                    Behaviour::hue_along(),
                ),
                (
                    "Value along the stroke",
                    "The value drifts as you draw, keeping its hue",
                    Behaviour::value_along(),
                ),
                (
                    "Gradient",
                    "From this colour to another along each stroke",
                    Behaviour::gradient(warm),
                ),
                (
                    "Pressure",
                    "Pressing harder paints darker and richer",
                    Behaviour::pressure_darkens(),
                ),
            ],
        ),
        (
            "Where and how you paint",
            vec![
                (
                    "Across the drawing",
                    "Lighter on one side of the drawing, darker on the other",
                    Behaviour::across(),
                ),
                (
                    "Patches",
                    "Soft patches by place: strokes in the same spot share a colour",
                    Behaviour::patches(),
                ),
                (
                    "Direction",
                    "Strokes one way take one tone, crossing strokes another",
                    Behaviour::direction(),
                ),
                (
                    "Tilt",
                    "Laying the pen on its side lightens it",
                    Behaviour::tilt(),
                ),
            ],
        ),
        (
            "In motion",
            vec![
                (
                    "Shine",
                    "Lighter as its pegs turn it towards the light, like a shiny object",
                    Behaviour::shine(),
                ),
                (
                    "Shimmer",
                    "A new variation every few frames, so it seems alive",
                    Behaviour::shimmer(),
                ),
            ],
        ),
    ]
}

/// A behaviour's name, as offered.
fn name_of(b: &Behaviour) -> &'static str {
    match &b.kind {
        Kind::Variation {
            lightness,
            chroma,
            hue,
            ..
        } => {
            let along = matches!(b.frequency, Some(Frequency::Continuous | Frequency::PerDab));
            match (*hue != 0.0, *lightness != 0.0 || *chroma != 0.0, along) {
                (true, false, false) => "Hue per stroke",
                (true, false, true) => "Hue along the stroke",
                (false, true, false) if *chroma == 0.0 => "Value per stroke",
                (false, true, true) if *chroma == 0.0 => "Value along the stroke",
                _ => "Natural variation",
            }
        }
        Kind::Pressure { .. } => "Pressure",
        Kind::Gradient { .. } => "Gradient",
        Kind::Across { .. } => "Across the drawing",
        Kind::Patches { .. } => "Patches",
        Kind::Direction { .. } => "Direction",
        Kind::Tilt { .. } => "Tilt",
        Kind::Shine { .. } => "Shine",
        Kind::Shimmer { .. } => "Shimmer",
        Kind::Mix { .. } => "Mix of colours",
    }
}

/// The section, for the swatch whose colour is `base`. Returns true when
/// the dynamics changed.
pub fn section(
    ui: &mut egui::Ui,
    id: egui::Id,
    base: [u8; 4],
    dynamics: &mut Option<Box<Dynamics>>,
) -> bool {
    let mut changed = false;
    let active = dynamics.as_ref().is_some_and(|d| d.is_active());
    let title = if active {
        "Dynamic colour · on"
    } else {
        "Dynamic colour"
    };
    egui::CollapsingHeader::new(title)
        .id_salt(id.with("dynamics"))
        .default_open(active)
        .show(ui, |ui| {
            if let Some(d) = dynamics.as_deref() {
                if d.is_active() {
                    preview(ui, base, d);
                }
            }
            let mut remove = None;
            if let Some(d) = dynamics.as_deref_mut() {
                for (i, b) in d.behaviours.iter_mut().enumerate() {
                    let (row_changed, gone) = behaviour_row(ui, id.with(i), b);
                    changed |= row_changed;
                    if gone {
                        remove = Some(i);
                    }
                }
            }
            if let (Some(i), Some(d)) = (remove, dynamics.as_deref_mut()) {
                d.behaviours.remove(i);
                changed = true;
            }
            if dynamics.as_ref().is_some_and(|d| d.behaviours.is_empty()) {
                *dynamics = None;
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.menu_button("Add…", |ui| {
                    for (group, items) in offers(base) {
                        ui.label(egui::RichText::new(group).font(theme::dense()).color(theme::TEXT_SECONDARY));
                        for (name, tip, behaviour) in items {
                            if ui.button(name).on_hover_text(tip).clicked() {
                                dynamics.get_or_insert_with(Box::default).behaviours.push(behaviour);
                                changed = true;
                                ui.close();
                            }
                        }
                    }
                });
                if let Some(d) = dynamics.as_deref_mut() {
                    if ui
                        .button("Reroll")
                        .on_hover_text("A different set of random colours for every stroke")
                        .clicked()
                    {
                        d.seed_offset = d.seed_offset.wrapping_add(1);
                        changed = true;
                    }
                }
            });
            if dynamics.is_none() {
                ui.label(
                    egui::RichText::new(
                        "Make this colour change as you paint: per stroke, along a stroke, by place, or as its pegs move.",
                    )
                    .font(theme::dense())
                    .color(theme::TEXT_SECONDARY),
                );
            }
        });
    changed
}

/// One behaviour: its switch and name, Amount, its own options, and a
/// remove button. Returns (changed, removed).
fn behaviour_row(ui: &mut egui::Ui, id: egui::Id, b: &mut Behaviour) -> (bool, bool) {
    let mut changed = false;
    let mut removed = false;
    ui.horizontal(|ui| {
        let name = name_of(b);
        changed |= widgets::checkbox(ui, &mut b.enabled, name).changed();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if symphony_ui::icons::button(
                ui,
                symphony_ui::icons::Icon::Minus,
                false,
                true,
                "Remove",
            )
            .clicked()
            {
                removed = true;
            }
        });
    });
    let mut amount = b.amount * 100.0;
    if widgets::precise_slider(
        ui,
        egui::Slider::new(&mut amount, 0.0..=100.0)
            .clamping(egui::SliderClamping::Edits)
            .fixed_decimals(0)
            .suffix("%")
            .text("Amount"),
    )
    .changed()
    {
        b.amount = amount / 100.0;
        changed = true;
    }
    let angle = |ui: &mut egui::Ui, value: &mut f32, name: &str| {
        widgets::precise_slider(
            ui,
            egui::Slider::new(value, -180.0..=180.0)
                .clamping(egui::SliderClamping::Edits)
                .fixed_decimals(0)
                .suffix("°")
                .text(name),
        )
        .changed()
    };
    match &mut b.kind {
        Kind::Gradient { to, .. } => {
            ui.horizontal(|ui| {
                changed |= picker::rgb(ui, to).changed();
                ui.label(egui::RichText::new("To this colour").font(theme::dense()));
            });
        }
        Kind::Mix { colours } => {
            ui.horizontal_wrapped(|ui| {
                let mut gone = None;
                for (i, c) in colours.iter_mut().enumerate() {
                    let chip = picker::rgb(ui, c);
                    changed |= chip.changed();
                    chip.context_menu(|ui| {
                        if ui.button("Remove").clicked() {
                            gone = Some(i);
                            ui.close();
                        }
                    });
                }
                if let Some(i) = gone {
                    colours.remove(i);
                    changed = true;
                }
                if colours.len() < 8
                    && symphony_ui::icons::button(
                        ui,
                        symphony_ui::icons::Icon::Plus,
                        false,
                        true,
                        "Add a colour",
                    )
                    .clicked()
                {
                    let next = colours.last().copied().unwrap_or([128, 128, 128]);
                    colours.push(next);
                    changed = true;
                }
            });
        }
        Kind::Across { angle: a, .. } => changed |= angle(ui, a, "Light from"),
        Kind::Direction { angle: a, .. } => changed |= angle(ui, a, "Along"),
        Kind::Shine { angle: a, .. } => changed |= angle(ui, a, "Light from"),
        Kind::Shimmer { every, .. } => {
            changed |= widgets::precise_slider(
                ui,
                egui::Slider::new(every, 1..=12)
                    .clamping(egui::SliderClamping::Edits)
                    .text("Every frames"),
            )
            .changed();
        }
        _ => {}
    }
    let _ = id;
    (changed, removed)
}

/// Four short strokes painted with the dynamics through the real
/// evaluator: what drawing with this colour will look like.
fn preview(ui: &mut egui::Ui, base: [u8; 4], d: &Dynamics) {
    let width = ui.available_width().min(216.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 64.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, theme::RADIUS_CONTROL, theme::CANVAS_STAGE);
    let swatch = Id(1);
    for k in 0..4u64 {
        let y0 = 10.0 + k as f32 * 14.0;
        let points: Vec<Point> = (0..=40)
            .map(|i| {
                let t = i as f32 / 40.0;
                Point {
                    x: 10.0 + t * (width - 20.0),
                    y: y0 + (t * 6.0 + k as f32).sin() * 3.0,
                    pressure: (t * std::f32::consts::PI).sin(),
                    width_offset: 0.0,
                    pen: Default::default(),
                }
            })
            .collect();
        let stroke = Stroke {
            id: Id(100 + k),
            kind: StrokeKind::Brush,
            art: Default::default(),
            swatch,
            min_width: 2.0,
            max_width: 6.0,
            points,
            tips: Default::default(),
            texture: None,
            shape: Vec::new(),
        };
        let paint = StrokePaint::new(&stroke, base, d, swatch, 0, 0.0);
        // A ribbon along the points, coloured corner by corner.
        let mut mesh = egui::Mesh::default();
        let n = stroke.points.len();
        for i in 0..n {
            let p = &stroke.points[i];
            let q = &stroke.points[(i + 1).min(n - 1)];
            let o = &stroke.points[i.saturating_sub(1)];
            let (dx, dy) = (q.x - o.x, q.y - o.y);
            let len = dx.hypot(dy).max(1e-3);
            let half = stroke.width_at(p.pressure) / 2.0;
            let (nx, ny) = (-dy / len * half, dx / len * half);
            let [r, g, b, a] = paint.at([p.x, p.y]);
            let colour = Color32::from_rgba_unmultiplied(r, g, b, a);
            mesh.colored_vertex(
                Pos2::new(rect.left() + p.x + nx, rect.top() + p.y + ny),
                colour,
            );
            mesh.colored_vertex(
                Pos2::new(rect.left() + p.x - nx, rect.top() + p.y - ny),
                colour,
            );
            if i > 0 {
                let j = 2 * i as u32;
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j, j - 1, j + 1);
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
    }
}
