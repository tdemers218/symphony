//! Side panels: Tool Properties, Colour, Layer Properties, Preferences, and
//! placeholders for views that aren't built yet.

use eframe::egui;
use symphony_core::id::Id;
use symphony_pen::DeviceInfo;
use symphony_ui::icons::{self, Icon};
use symphony_ui::{form, theme, widgets};

use crate::keymap::{Action, Profile};
use crate::presets::{self, Preset, PresetTool, Presets};
use crate::session::{stencil_at, BrushSettings, PaintMode, Session, Tool};
use symphony_core::stroke::Tip;

/// Card content padding (D6.2).
fn padded<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin::same(theme::CARD_PAD))
        .show(ui, add)
        .inner
}

fn section(ui: &mut egui::Ui, title: &str) {
    form::heading(ui, title);
    ui.add_space(2.0);
}

/// A hint: in full where there's room, one line (whole on hover) in a
/// compact view (`symphony_ui::adaptive::hint`).
fn hint(ui: &mut egui::Ui, text: &str) {
    symphony_ui::adaptive::hint(ui, text);
}

/// The largest tool size that can be typed. The size sliders stop at a
/// recommended size that keeps drawing fast; bigger is allowed by typing.
pub const MAX_TOOL_SIZE: f32 = 2000.0;

/// A size slider: the track covers the recommended range, and the number
/// box accepts anything up to `MAX_TOOL_SIZE`.
/// The computer's font families, loaded once in the background (it can
/// take a moment): None until ready.
fn font_families(ctx: &egui::Context) -> Option<&'static [String]> {
    static FAMILIES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    if let Some(f) = FAMILIES.get() {
        return Some(f);
    }
    let ctx = ctx.clone();
    STARTED.call_once(move || {
        std::thread::spawn(move || {
            let _ = FAMILIES.set(crate::vector_import::font_families());
            ctx.request_repaint();
        });
    });
    None
}

fn text_controls(ui: &mut egui::Ui, s: &mut Session) {
    use crate::vector_import::TextAlign;
    form::how(
        ui,
        "Click in the drawing to type, or click text to edit it. Cmd+Enter (Ctrl+Enter) finishes, Esc cancels.",
    );
    let style = &mut s.text_style;
    form::row(ui, "Font", None, |ui| {
        let shown = if style.family.is_empty() {
            "System sans".to_owned()
        } else {
            style.family.clone()
        };
        egui::ComboBox::from_id_salt("text-font")
            .selected_text(shown)
            .height(320.0)
            .show_ui(ui, |ui| match font_families(ui.ctx()) {
                Some(families) => {
                    ui.selectable_value(&mut style.family, String::new(), "System sans");
                    let key = ui.scope_id().with("font-filter");
                    let mut filter = ui
                        .data(|data| data.get_temp::<String>(key))
                        .unwrap_or_default();
                    ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Filter fonts"));
                    ui.data_mut(|data| data.insert_temp(key, filter.clone()));
                    let filter = filter.to_lowercase();
                    for f in families
                        .iter()
                        .filter(|name| name.to_lowercase().contains(&filter))
                    {
                        ui.selectable_value(&mut style.family, f.clone(), f);
                    }
                    ui.separator();
                    ui.hyperlink_to("Browse Google Fonts", "https://fonts.google.com/")
                        .on_hover_text(
                            "Install a font on your computer, then reopen Symphony to use it.",
                        );
                }
                None => {
                    ui.label("Loading fonts…");
                }
            });
    });
    size_slider(ui, "Size", &mut style.size, 600.0);
    style.size = style.size.max(1.0);
    form::row(ui, "Style", None, |ui| {
        widgets::checkbox(ui, &mut style.bold, "Bold");
        widgets::checkbox(ui, &mut style.italic, "Italic");
    });
    form::choice(
        ui,
        "Alignment",
        None,
        &mut style.align,
        &[
            (TextAlign::Left, "Left"),
            (TextAlign::Center, "Centre"),
            (TextAlign::Right, "Right"),
        ],
    );
}

fn size_slider(ui: &mut egui::Ui, label: &str, v: &mut f32, recommended: f32) {
    form::slider_row(
        ui,
        label,
        None,
        egui::Slider::new(v, 0.0..=recommended)
            .step_by(0.1)
            .clamping(egui::SliderClamping::Never),
    )
    .on_hover_text(format!(
        "The slider goes to {recommended:.0}, a size that stays fast. Type a bigger number to go up to {MAX_TOOL_SIZE:.0}."
    ));
    *v = v.clamp(0.0, MAX_TOOL_SIZE);
}

/// A slider row. Clamp (and round to the step) only what the artist edits:
/// always clamping rounds a value just by drawing it (a preset's smoothing
/// of 0.4 became 0.399 and read as "Changed from").
fn slider(ui: &mut egui::Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    form::slider(ui, label, None, v, range, true);
}

/// A sample stroke that shows what the settings will do: pressure rises
/// and falls along it, unless a thickness stencil sets the thickness.
fn paint_sample(
    p: &egui::Painter,
    rect: egui::Rect,
    ink: egui::Color32,
    b: &BrushSettings,
    gamma: f32,
    pencil: bool,
) {
    if let (Some(tex), false) = (&b.texture, pencil) {
        super::textured::sample(p, rect, tex, b.min_width, b.max_width, ink);
        return;
    }
    let n = 48;
    let (minw, maxw) = (b.min_width, b.max_width.min(rect.height() - 8.0).max(0.5));
    let minw = minw.min(maxw);
    let wave = (rect.height() * 0.15).min(8.0);
    let pt = |i: usize| {
        let t = i as f32 / n as f32;
        let x = rect.left() + 12.0 + t * (rect.width() - 24.0);
        let y = rect.center().y + (t * std::f32::consts::TAU).sin() * wave;
        let pressure = match (&b.stencil, pencil) {
            (Some(st), true) => stencil_at(st, t),
            _ => symphony_vector::pressure_curve((t * std::f32::consts::PI).sin(), gamma),
        };
        (egui::pos2(x, y), minw + (maxw - minw) * pressure)
    };
    let round = |tip: Tip| !pencil || tip == Tip::Round;
    for i in 0..n {
        let ((a, wa), (c, wc)) = (pt(i), pt(i + 1));
        p.line_segment([a, c], egui::Stroke::new((wa + wc) * 0.5, ink));
        if i + 1 < n || round(b.tips.end) {
            p.circle_filled(c, wc * 0.5, ink);
        }
    }
    if round(b.tips.start) {
        let (a, wa) = pt(0);
        p.circle_filled(a, wa * 0.5, ink);
    }
}

fn preview(ui: &mut egui::Ui, s: &Session, b: &BrushSettings, pencil: bool, height: f32) {
    use symphony_core::stroke::{Point, Stroke, StrokeKind};
    let id = ui.scope_id().with(("test-brush", pencil));
    let (mut open, mut path) = ui
        .data_mut(|d| d.remove_temp::<(bool, Vec<Point>)>(id))
        .unwrap_or_default();
    let max_height = (ui.available_height() * 0.36).clamp(height, 190.);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), if open { max_height } else { height }),
        egui::Sense::click_and_drag(),
    );
    let response = response.on_hover_text(if open {
        "Drag to replace the test stroke. Settings update this stroke."
    } else {
        "Click to test your brush."
    });
    if response.clicked() || response.drag_started() {
        open = true;
    }
    if response.drag_started() {
        path.clear();
    }
    if response.dragged() {
        if let Some(pos) = response.interact_pointer_pos() {
            let pt = rect.clamp(pos) - rect.min;
            let pressure = ui
                .input(|i| {
                    i.events.iter().rev().find_map(|e| match e {
                        egui::Event::Touch { force: Some(v), .. } => Some(*v),
                        _ => None,
                    })
                })
                .unwrap_or(1.);
            if path.len() < 2048
                && path
                    .last()
                    .is_none_or(|p| (p.x - pt.x).hypot(p.y - pt.y) > 0.6)
            {
                path.push(Point {
                    x: pt.x,
                    y: pt.y,
                    pressure: symphony_vector::pressure_curve(pressure, s.pressure_gamma),
                    width_offset: 0.,
                    pen: Default::default(),
                });
            }
        }
    }
    let p = ui.painter_at(rect);
    p.rect_filled(
        rect,
        theme::RADIUS_CONTROL as f32,
        crate::session::CanvasColours::get(s.colours.stage),
    );
    let [r, g, bl, a] = s.doc.swatch_rgba(s.swatch);
    let ink = egui::Color32::from_rgba_unmultiplied(r, g, bl, a);
    if !open || path.len() < 2 {
        paint_sample(&p, rect, ink, b, s.pressure_gamma, pencil);
    } else {
        let mut points = path.clone();
        if let Some(stencil) = &b.stencil {
            let n = (points.len() - 1) as f32;
            for (i, pt) in points.iter_mut().enumerate() {
                pt.pressure = stencil_at(stencil, i as f32 / n);
            }
        }
        let stroke = Stroke {
            id: Id(0),
            art: Default::default(),
            kind: if pencil {
                StrokeKind::Pencil
            } else {
                StrokeKind::Brush
            },
            swatch: s.swatch,
            min_width: b.min_width,
            max_width: b.max_width,
            points,
            tips: b.tips,
            texture: b.texture,
            shape: Vec::new(),
        };
        if let Some(tex) = b.texture {
            super::textured::sample_path(&p, rect, &tex, ink, stroke);
        } else {
            let mesh =
                symphony_vector::tessellate(&stroke, symphony_core::math::Affine::IDENTITY, 0.5);
            let mut out = egui::Mesh::default();
            for [x, y] in mesh.vertices {
                out.colored_vertex(rect.min + egui::vec2(x, y), ink);
            }
            out.indices = mesh.indices;
            p.add(egui::Shape::mesh(out));
        }
    }
    if open {
        ui.horizontal(|ui| {
            if ui.button("Clear").clicked() {
                path.clear();
            }
            if ui.button("Done").clicked() {
                open = false;
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(id, (open, path)));
}

/// Harmony's preset list, in its Stroke View: a sample stroke and a name
/// per preset, with New, Delete and a menu for the rest.
fn preset_list(ui: &mut egui::Ui, s: &mut Session, presets: &mut Presets, tool: PresetTool) {
    let pencil = tool == PresetTool::Pencil;
    let state = ui.scope_id().with(("presets", pencil));
    let rename = state.with("rename");
    let removed = state.with("removed");
    let current_settings = if pencil { s.pencil } else { s.brush };
    let current = presets.current(tool).map(str::to_owned);
    ui.horizontal(|ui| {
        hint(ui, "Presets");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.menu_button("More", |ui| {
                if let Some(saved) = current
                    .as_ref()
                    .and_then(|name| presets.list(tool).iter().find(|p| &p.name == name))
                {
                    if ui
                        .add_enabled(
                            saved.settings != current_settings,
                            egui::Button::new("Revert to saved"),
                        )
                        .clicked()
                    {
                        if pencil {
                            s.pencil = saved.settings;
                        } else {
                            apply_preset(s, saved.settings);
                        }
                        ui.close();
                    }
                }
                if ui
                    .add_enabled(current.is_some(), egui::Button::new("Rename preset"))
                    .clicked()
                {
                    if let Some(name) = &current {
                        ui.data_mut(|d| d.insert_temp(rename, (name.clone(), name.clone())));
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(current.is_some(), egui::Button::new("Update preset"))
                    .on_hover_text("Save the current settings into the selected preset")
                    .clicked()
                {
                    if let Some(p) = current.as_ref().and_then(|name| {
                        presets.list_mut(tool).iter_mut().find(|p| &p.name == name)
                    }) {
                        // Updating a bitmap brush from its vector version
                        // keeps the brush's stamps.
                        let texture = match current_settings.texture {
                            Some(t) if !t.vector => Some(t),
                            _ => p.settings.texture,
                        };
                        p.settings = current_settings;
                        p.settings.texture = texture;
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Import presets…").clicked() {
                    ui.close();
                    import_presets(s, presets);
                }
                if ui.button("Export presets…").clicked() {
                    ui.close();
                    export_presets(s, presets);
                }
            });
            if icons::button(ui, Icon::Minus, false, current.is_some(), "Delete preset").clicked() {
                if let Some(gone) = current.as_ref().and_then(|n| presets.remove(tool, n)) {
                    ui.data_mut(|d| d.insert_temp(removed, gone));
                }
            }
            if icons::button(
                ui,
                Icon::Plus,
                false,
                true,
                "New preset from these settings",
            )
            .clicked()
            {
                let name = presets.add(
                    tool,
                    current
                        .as_deref()
                        .unwrap_or(if pencil { "Pencil" } else { "Brush" }),
                    current_settings,
                );
                ui.data_mut(|d| d.insert_temp(rename, (name.clone(), name)));
            }
        });
    });
    // List (name beside its stroke) or Grid (more presets at a glance).
    ui.horizontal(|ui| {
        hint(ui, "View");
        widgets::segmented(
            ui,
            "preset-view",
            &mut presets.grid,
            &[(false, "List"), (true, "Grid")],
            false,
        );
    });
    let list = if pencil {
        presets.list(tool).to_vec()
    } else {
        let mut list = brush_list(presets.list(tool), is_textured_vector(&current_settings));
        if !s.pixel_brush {
            list.retain(|p| p.settings.texture.is_none_or(|t| t.medium == Medium::Ink));
        }
        list
    };
    let [r, g, b, a] = s.doc.swatch_rgba(s.swatch);
    let ink = egui::Color32::from_rgba_unmultiplied(r, g, b, a);
    egui::ScrollArea::vertical()
        .id_salt(("preset-scroll", pencil))
        .max_height(if presets.grid { 240.0 } else { 168.0 })
        .show(ui, |ui| {
            let grid = presets.grid;
            let mut body = |ui: &mut egui::Ui| {
                for preset in &list {
                    let selected = current.as_deref() == Some(preset.name.as_str());
                    let draft = ui.data(|d| d.get_temp::<(String, String)>(rename));
                    if let Some((from, mut text)) = draft.filter(|(from, _)| *from == preset.name) {
                        let edit = ui.text_edit_singleline(&mut text);
                        if !edit.has_focus() && !edit.lost_focus() {
                            edit.request_focus();
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            ui.data_mut(|d| d.remove::<(String, String)>(rename));
                        } else if edit.lost_focus() {
                            presets.rename(tool, &from, &text);
                            ui.data_mut(|d| d.remove::<(String, String)>(rename));
                        } else {
                            ui.data_mut(|d| d.insert_temp(rename, (from, text)));
                        }
                        continue;
                    }
                    let (rect, row) = if grid {
                        ui.allocate_exact_size(egui::vec2(88.0, 70.0), egui::Sense::click())
                    } else {
                        let width = ui.available_width();
                        ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click())
                    };
                    let fill = if selected {
                        theme::ACCENT_SELECT_FILL
                    } else if row.hovered() {
                        theme::BG_HOVER
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let p = ui.painter();
                    p.rect_filled(rect, theme::RADIUS_CONTROL as f32, fill);
                    let sample = if grid {
                        egui::Rect::from_min_size(
                            rect.min + egui::vec2(4.0, 4.0),
                            egui::vec2(rect.width() - 8.0, 42.0),
                        )
                    } else {
                        egui::Rect::from_min_size(
                            rect.min + egui::vec2(4.0, 3.0),
                            egui::vec2(72.0, rect.height() - 6.0),
                        )
                    };
                    p.rect_filled(
                        sample,
                        3.0,
                        crate::session::CanvasColours::get(s.colours.stage),
                    );
                    paint_sample(p, sample, ink, &preset.settings, 1.0, pencil);
                    let name_colour = if selected {
                        theme::ON_ACCENT
                    } else {
                        theme::TEXT_PRIMARY
                    };
                    if grid {
                        // Name under the stroke; the tooltip below has it in full.
                        widgets::fit_text(
                            ui,
                            p,
                            egui::pos2(rect.center().x, sample.bottom() + 11.0),
                            egui::Align2::CENTER_CENTER,
                            &preset.name,
                            theme::dense(),
                            name_colour,
                            rect.width() - 8.0,
                        );
                    } else {
                        // Long names end in an ellipsis; the row's tooltip below
                        // starts with the full name (D5.5).
                        let tag = if preset.settings.stencil.is_some() && pencil {
                            56.0
                        } else {
                            0.0
                        };
                        let left = sample.right() + 8.0;
                        widgets::fit_text(
                            ui,
                            p,
                            egui::pos2(left, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &preset.name,
                            theme::body(),
                            name_colour,
                            rect.right() - 6.0 - tag - left,
                        );
                        if preset.settings.stencil.is_some() && pencil {
                            p.text(
                                egui::pos2(rect.right() - 6.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                "Stencil",
                                theme::dense(),
                                if selected {
                                    theme::ON_ACCENT
                                } else {
                                    theme::TEXT_SECONDARY
                                },
                            );
                        }
                    }
                    let mut tip = preset.name.clone();
                    if let Some(src) = &preset.source {
                        tip.push_str(&format!("\nImported from {src}"));
                    }
                    tip.push_str(if pencil && preset.settings.stencil.is_some() {
                        "\nThickness stencil: ignores pen pressure"
                    } else {
                        "\nClick to use. Double-click to rename."
                    });
                    let row = row.on_hover_text(tip);
                    if row.clicked() {
                        if pencil {
                            s.pencil = preset.settings;
                        } else {
                            apply_preset(s, preset.settings);
                        }
                        presets.set_current(tool, Some(preset.name.clone()));
                    }
                    if row.double_clicked() {
                        ui.data_mut(|d| {
                            d.insert_temp(rename, (preset.name.clone(), preset.name.clone()))
                        });
                    }
                }
            };
            if grid {
                ui.horizontal_wrapped(|ui| body(ui));
            } else {
                body(ui);
            }
        });
    if let Some((index, gone)) = ui.data(|d| d.get_temp::<(usize, Preset)>(removed)) {
        ui.horizontal(|ui| {
            hint(ui, &format!("Deleted {}.", gone.name));
            if ui.small_button("Restore").clicked() {
                presets.restore(tool, index, gone.clone());
                ui.data_mut(|d| d.remove::<(usize, Preset)>(removed));
            }
        });
    }
    if let Some(name) = &current {
        let unchanged = presets
            .list(tool)
            .iter()
            .any(|p| &p.name == name && p.settings == current_settings);
        if !unchanged {
            hint(
                ui,
                &format!("Changed from {name}. Update it in More, or add a new preset."),
            );
        }
    }
}

fn import_presets(s: &mut Session, presets: &mut Presets) {
    let Some(path) = rfd::FileDialog::new()
        .set_title("Import presets")
        .add_filter("Symphony presets", &[presets::EXTENSION])
        .add_filter("Harmony brush presets", &["xml", "tbr"])
        .pick_file()
    else {
        return;
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("xml" | "tbr")) {
        s.notice = Some(
            "Symphony can't read Harmony brush files yet. That import is being worked on.".into(),
        );
        return;
    }
    s.notice = Some(match presets.import(&path) {
        Ok(1) => "Imported 1 preset".into(),
        Ok(n) => format!("Imported {n} presets"),
        Err(e) => e,
    });
}

fn export_presets(s: &mut Session, presets: &Presets) {
    let Some(mut path) = rfd::FileDialog::new()
        .set_title("Export presets")
        .set_file_name(format!("My presets.{}", presets::EXTENSION))
        .add_filter("Symphony presets", &[presets::EXTENSION])
        .save_file()
    else {
        return;
    };
    if path.extension().is_none() {
        path.set_extension(presets::EXTENSION);
    }
    s.notice = Some(match presets.export(&path) {
        Ok(()) => format!(
            "Exported {} brush and {} pencil presets",
            presets.brush.len(),
            presets.pencil.len()
        ),
        Err(e) => format!("Couldn't export the presets: {e}"),
    });
}

/// Keep useful outline conversions alongside native vector presets.
pub fn brush_list(all: &[Preset], textured: bool) -> Vec<Preset> {
    if textured {
        all.iter()
            .filter(|p| is_textured_vector(&p.settings))
            .cloned()
            .collect()
    } else {
        all.iter()
            .filter(|p| {
                !is_textured_vector(&p.settings)
                    || p.vector_conversion.unwrap_or_else(|| {
                        p.settings.texture.is_some_and(|t| {
                            t.medium == Medium::Ink
                                && t.opacity >= 0.6
                                && t.flow >= 0.4
                                && t.grain.is_none()
                        })
                    })
            })
            .map(vector_version)
            .collect()
    }
}

pub fn is_textured_vector(b: &BrushSettings) -> bool {
    b.texture.is_some_and(|t| !t.vector)
}

/// A vector conversion keeps the brush name, size,
/// tip and dynamics, but its tip's shape is stamped along the line and
/// merged into one clean outline instead of painting pixels.
fn vector_version(p: &Preset) -> Preset {
    let mut v = p.clone();
    if let Some(t) = &mut v.settings.texture {
        t.vector = true;
    }
    v
}

/// The Brush's kind: Harmony's Solid and Textured Vector brushes, and
/// pixel brushes, which paint a textured brush's stamps into pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushKind {
    Vector,
    Textured,
    Pixel,
}

use symphony_core::stroke::{Medium, StrokeTexture};
pub const SPECIAL: [(&str, Option<Medium>); 5] = [
    ("Lasso Fill", None),
    ("Airbrush", Some(Medium::Airbrush)),
    ("Watercolour Wash", Some(Medium::Wash)),
    ("Watercolour Bloom", Some(Medium::Bloom)),
    ("Smear", Some(Medium::Smear)),
];

pub fn special_brush(s: &mut Session, presets: &mut Presets, medium: Option<Medium>) {
    s.tool = Tool::Brush;
    s.lasso_fill = medium.is_none();
    let Some(medium) = medium else { return };
    s.pixel_brush = true;
    let (size, hardness, flow) = match medium {
        Medium::Airbrush => (54., 0., 0.035),
        Medium::Wash => (36., 0.65, 0.12),
        Medium::Bloom => (48., 0.38, 0.16),
        Medium::Smear => (28., 0.42, 0.35),
        Medium::Ink => (14., 1., 1.),
    };
    s.brush.max_width = size;
    s.brush.min_width = size * 0.35;
    s.brush.stencil = None;
    s.brush.texture = Some(StrokeTexture {
        medium,
        hardness,
        flow,
        spacing: 0.09,
        strength: 0.75,
        opacity_by_pressure: [0.06, 0.32, 0.68, 1.],
        ..Default::default()
    });
    presets.set_current(PresetTool::Brush, None);
}
pub fn apply_preset(s: &mut Session, b: BrushSettings) {
    s.lasso_fill = false;
    s.brush = b;
    if b.texture.is_some_and(|t| t.medium != Medium::Ink) {
        s.pixel_brush = true;
    }
}

impl BrushKind {
    pub const ALL: [BrushKind; 3] = [BrushKind::Vector, BrushKind::Textured, BrushKind::Pixel];

    pub fn title(self) -> &'static str {
        match self {
            BrushKind::Vector => "Vector",
            BrushKind::Textured => "Textured Vector",
            BrushKind::Pixel => "Pixel",
        }
    }
}

pub fn brush_kind(s: &Session) -> BrushKind {
    match (is_textured_vector(&s.brush), s.pixel_brush) {
        (false, _) => BrushKind::Vector,
        (true, false) => BrushKind::Textured,
        (true, true) => BrushKind::Pixel,
    }
}

/// Switch the Brush to `kind`, keeping the preset when it fits. Pixel
/// brushes use the textured presets (their tips and grain are the dabs).
pub fn select_kind(s: &mut Session, presets: &mut Presets, kind: BrushKind) {
    s.lasso_fill = false;
    if s.brush.texture.is_some_and(|t| t.medium != Medium::Ink) {
        s.brush.texture = None;
        presets.set_current(PresetTool::Brush, None);
    }
    select_brush_kind(s, presets, kind != BrushKind::Vector);
    s.pixel_brush = kind == BrushKind::Pixel;
}

pub fn select_brush_kind(s: &mut Session, presets: &mut Presets, textured: bool) {
    if textured == is_textured_vector(&s.brush) {
        return;
    }
    let tool = PresetTool::Brush;
    let want = textured;
    let mut list = brush_list(presets.list(tool), want);
    list.retain(|b| b.settings.texture.is_none_or(|t| t.medium == Medium::Ink));
    let current = presets.current(tool);
    let pick = list
        .iter()
        .find(|p| Some(p.name.as_str()) == current)
        .or_else(|| list.first())
        .cloned();
    match pick {
        Some(p) => {
            s.brush = p.settings;
            presets.set_current(tool, Some(p.name));
        }
        None => {
            s.brush.texture = want.then(|| symphony_core::stroke::StrokeTexture {
                spacing: 0.1,
                ..Default::default()
            });
            presets.set_current(tool, None);
        }
    }
}

/// Pixel art for the scene, where the Pixel brush is picked: whole,
/// hard-edged pixels on a grid of the chosen size.
fn pixel_art_controls(ui: &mut egui::Ui, s: &mut Session) {
    use symphony_core::history::Edit;
    let before = s.doc.settings.pixel_art;
    let mut art = before;
    form::toggle(
        ui,
        &mut art.on,
        "Pixel art",
        Some("Whole, hard-edged pixels on a grid, for sprites and pixel animation. For the whole scene."),
    );
    if art.on {
        let mut size = art.size as f32;
        if form::slider_row(
            ui,
            "Pixel size",
            Some("How many stage pixels one art pixel covers. Exports stay full size and sharp."),
            egui::Slider::new(&mut size, 1.0..=32.0)
                .fixed_decimals(0)
                .suffix(" px"),
        )
        .changed()
        {
            art.size = size.round().max(1.0) as u32;
        }
        let (w, h) = art.grid(s.doc.settings.width, s.doc.settings.height);
        form::value(ui, "Art size", &format!("{w} × {h} pixels"));
        form::toggle(
            ui,
            &mut art.perfect,
            "Pixel perfect",
            Some("One-pixel lines lose the doubled pixel at each corner."),
        );
        hint(
            ui,
            "The brush's size is the line's width in pixels. The Eraser clears whole pixels. The grid shows once pixels are big enough on screen.",
        );
    }
    if art != before {
        let edit = Edit::SetPixelArt { before, after: art };
        if ui.input(|i| i.pointer.any_down()) {
            s.history
                .apply_merged(&mut s.doc, "Pixel art", "pixel-art", edit);
        } else {
            s.history.apply(&mut s.doc, "Pixel art", vec![edit]);
        }
    }
}

fn brush_controls(ui: &mut egui::Ui, s: &mut Session, presets: &mut Presets, pencil: bool) {
    let tool = if pencil {
        PresetTool::Pencil
    } else {
        PresetTool::Brush
    };
    if !pencil && s.lasso_fill {
        hint(ui, "Lasso Fill");
        ui.label("Trace a region. Lift to close it and fill with the current colour.");
        slider(ui, "Smoothing", &mut s.brush.smoothing, 0.0..=0.95);
        if ui.button("Return to Brush").clicked() {
            s.lasso_fill = false;
        }
        return;
    }
    // What's changed most comes first and stays in sight (D3.25): size and
    // smoothing, then the kind of brush, since it decides the presets.
    let mut b = if pencil { s.pencil } else { s.brush };
    size_slider(ui, "Maximum size", &mut b.max_width, 60.0);
    b.max_width = b.max_width.max(0.5);
    size_slider(ui, "Minimum size", &mut b.min_width, 60.0);
    b.min_width = b.min_width.min(b.max_width);
    form::slider(
        ui,
        "Smoothing",
        Some("Filters small wobbles out of the path."),
        &mut b.smoothing,
        0.0..=0.95,
        true,
    );
    if s.art == symphony_core::stroke::ArtLayer::ColourArt {
        form::toggle(
            ui,
            &mut s.colour_inside_lines,
            "Colour inside lines",
            Some("Line Art stops the brush. Paint around an open end to reach the other side."),
        );
    }
    if pencil {
        s.pencil = b;
    } else {
        s.brush = b;
    }
    if !pencil {
        let kind = brush_kind(s);
        let mut want = kind;
        let options = BrushKind::ALL.map(|k| (k, k.title()));
        form::choice(
            ui,
            "Kind",
            Some("Vector lines; Textured Vector lines stamped with a tip and grain; or Pixel, which paints pixels into the drawing (the Eraser erases them)."),
            &mut want,
            &options,
        );
        if want != kind {
            select_kind(s, presets, want);
        }
        if brush_kind(s) == BrushKind::Pixel {
            let current = s.brush.texture.map_or(Medium::Ink, |t| t.medium);
            let mut want = current;
            form::choice(
                ui,
                "Paint",
                None,
                &mut want,
                &[
                    (Medium::Ink, "Ink"),
                    (Medium::Airbrush, "Airbrush"),
                    (Medium::Wash, "Watercolour Wash"),
                    (Medium::Bloom, "Watercolour Bloom"),
                    (Medium::Smear, "Smear"),
                ],
            );
            if want != current {
                special_brush(s, presets, Some(want));
            }
            if let Some(t) = s
                .brush
                .texture
                .as_mut()
                .filter(|_| matches!(want, Medium::Wash | Medium::Bloom | Medium::Smear))
            {
                slider(
                    ui,
                    if want == Medium::Smear {
                        "Pickup"
                    } else {
                        "Water"
                    },
                    &mut t.strength,
                    0.0..=1.0,
                );
            }
            if want == Medium::Ink {
                pixel_art_controls(ui, s);
            }
        }
    }
    ui.add_space(6.0);
    // Then the presets, then the rest by subject. With room, side by side.
    let wide = symphony_ui::adaptive::Fit::of(ui) == symphony_ui::adaptive::Fit::Wide;
    let list_width = (ui.available_width() * 0.45).clamp(220.0, 360.0);
    symphony_ui::adaptive::columns(
        ui,
        wide,
        list_width,
        &mut (s, presets),
        |ui, (s, presets)| preset_list(ui, s, presets, tool),
        |ui, (s, _)| brush_settings(ui, s, pencil),
    );
}

/// The Brush or Pencil's settings past the essentials, in sections.
fn brush_settings(ui: &mut egui::Ui, s: &mut Session, pencil: bool) {
    let mut b = if pencil { s.pencil } else { s.brush };
    use crate::session::Stabilization;
    form::section(ui, "brush-stroke", "Stroke", true, |ui| {
        form::choice(
            ui,
            "Stabilization",
            Some("Lets the pen lead the stroke, so lines come out steadier."),
            &mut b.stabilization,
            &[
                (Stabilization::Off, "Off"),
                (Stabilization::Light, "Light"),
                (Stabilization::Strong, "Strong"),
            ],
        );
        form::toggle(
            ui,
            &mut b.preserve_corners,
            "Preserve sharp turns",
            Some("Use less smoothing when the pen changes direction sharply."),
        );
        if b.texture.is_none() {
            for (label, tip) in [
                ("Start tip", &mut b.tips.start),
                ("End tip", &mut b.tips.end),
            ] {
                form::choice(
                    ui,
                    label,
                    None,
                    tip,
                    &[(Tip::Round, "Round"), (Tip::Flat, "Flat")],
                );
            }
        }
        if b.stencil.is_some() {
            form::actions(ui, |ui| {
                if ui
                    .button("Remove thickness stencil")
                    .on_hover_text(
                        "This preset's stencil sets the thickness between minimum and maximum, ignoring pen pressure.",
                    )
                    .clicked()
                {
                    b.stencil = None;
                }
            });
        }
    });
    if !pencil {
        if let Some(t) = &mut b.texture {
            form::section(ui, "brush-texture", "Texture", true, |ui| {
                for (label, slot, tip) in [
                    ("Tip image", &mut t.tip, true),
                    ("Grain image", &mut t.grain, false),
                ] {
                    ui.horizontal(|ui| {
                        if ui
                            .button(format!("{label}…"))
                            .on_hover_text(if tip {
                                "Transparent silhouette or dark marks on white."
                            } else {
                                "Light pixels deposit more paint."
                            })
                            .clicked()
                        {
                            match crate::brush_import::choose_mask(tip) {
                                Ok(Some(key)) => *slot = Some(key),
                                Err(e) => s.note(e),
                                _ => {}
                            }
                        }
                        if slot.is_some() && ui.button("Clear").clicked() {
                            *slot = None;
                        }
                    });
                }
                slider(ui, "Spacing", &mut t.spacing, 0.01..=3.0);
                form::slider(
                    ui,
                    "Flow",
                    Some("Below 1, each stamp lays down a little and overlaps build up."),
                    &mut t.flow,
                    0.01..=1.0,
                    true,
                );
                if t.tip.is_none() {
                    slider(ui, "Hardness", &mut t.hardness, 0.0..=1.0);
                }
                // One lever for how much light pressure fades the stroke.
                let mut fade = 1.0 - t.opacity_by_pressure[0];
                form::slider(
                    ui,
                    "Pressure fade",
                    Some("How much light pressure fades the stroke's opacity."),
                    &mut fade,
                    0.0..=1.0,
                    true,
                );
                let fade = fade.clamp(0.0, 1.0);
                let linear = [1.0 - fade, 1.0 - fade * 2.0 / 3.0, 1.0 - fade / 3.0, 1.0];
                if (linear[0] - t.opacity_by_pressure[0]).abs() > 1e-4 {
                    t.opacity_by_pressure = linear;
                }
                ui.collapsing("Stamp variation", |ui| {
                    slider(ui, "Scatter", &mut t.dynamics.scatter, 0.0..=3.0);
                    slider(ui, "Size jitter", &mut t.dynamics.size_jitter, 0.0..=1.0);
                    slider(
                        ui,
                        "Angle jitter",
                        &mut t.dynamics.angle_jitter,
                        0.0..=180.0,
                    );
                });
                slider(ui, "Tip angle", &mut t.angle, -180.0..=180.0);
                form::toggle(ui, &mut t.follow, "Turn tip with the stroke", None);
                if t.grain.is_some() {
                    slider(ui, "Grain scale", &mut t.grain_scale, 0.1..=8.0);
                }
            });
        }
    }
    if pencil {
        s.pencil = b;
    } else {
        s.brush = b;
    }
}

fn selected_brush_properties(ui: &mut egui::Ui, s: &mut Session, presets: &Presets) {
    s.validate_selection();
    if s.stylable_strokes().next().is_none() {
        return;
    }
    form::section(ui, "selected-strokes", "Selected strokes", true, |ui| {
        form::actions(ui, |ui| {
            ui.menu_button("Apply brush preset", |ui| {
                for (label, textured) in [("Vector", false), ("Textured Vector", true)] {
                    ui.menu_button(label, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(230.0)
                            .show(ui, |ui| {
                                for preset in brush_list(presets.list(PresetTool::Brush), textured)
                                    .into_iter()
                                    .filter(|p| {
                                        p.settings.texture.is_none_or(|t| t.medium == Medium::Ink)
                                    })
                                {
                                    if ui.button(&preset.name).clicked() {
                                        let settings = preset.settings;
                                        s.style_selected_strokes(|stroke| {
                                            stroke.kind = symphony_core::stroke::StrokeKind::Brush;
                                            stroke.min_width = settings.min_width;
                                            stroke.max_width = settings.max_width;
                                            stroke.texture = settings.texture;
                                            stroke.tips = settings.tips;
                                        });
                                        ui.close();
                                    }
                                }
                            });
                    });
                }
            })
            .response
            .on_hover_text("Change the mark while keeping its path and palette colour.")
        });
        for (label, start) in [("Start tip", true), ("End tip", false)] {
            let mut tips = s
                .stylable_strokes()
                .filter(|stroke| stroke.texture.is_none())
                .map(|stroke| {
                    if start {
                        stroke.tips.start
                    } else {
                        stroke.tips.end
                    }
                });
            let Some(first) = tips.next() else { continue };
            let mut tip = tips.all(|tip| tip == first).then_some(first);
            drop(tips);
            if form::choice(
                ui,
                label,
                None,
                &mut tip,
                &[(Some(Tip::Round), "Round"), (Some(Tip::Flat), "Flat")],
            ) {
                if let Some(tip) = tip {
                    s.style_selected_strokes(|stroke| {
                        if stroke.texture.is_none() {
                            if start {
                                stroke.tips.start = tip;
                            } else {
                                stroke.tips.end = tip;
                            }
                        }
                    });
                }
            }
        }
    });
}

pub fn undo_history(ui: &mut egui::Ui, s: &mut Session) {
    let current = s.history.undo_len();
    let mut target = None;
    egui::Frame::new()
        .inner_margin(theme::CARD_PAD)
        .show(ui, |ui| {
            if s.history.entries().next().is_none() {
                ui.label("No edits in this session.");
                return;
            }
            let revision = s.history.revision();
            let key = ui.scope_id().with(("history-reveal", &s.key));
            let reveal = ui.data_mut(|d| {
                if d.get_temp::<u64>(key) == Some(revision) {
                    return false;
                }
                d.insert_temp(key, revision);
                true
            });
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, name) in std::iter::once("Before retained edits")
                        .chain(s.history.entries())
                        .enumerate()
                    {
                        let entry = ui.add(
                            egui::Button::selectable(index == current, name)
                                .min_size(egui::vec2(ui.available_width(), theme::TOOLBAR_BUTTON)),
                        );
                        if reveal && index == current {
                            entry.scroll_to_me(None);
                        }
                        if entry.clicked() {
                            target = Some(index);
                        }
                    }
                });
        });
    if let Some(target) = target {
        for _ in target..current {
            s.undo();
        }
        for _ in current..target {
            s.redo();
        }
    }
}

pub(super) fn rotation_3d(ui: &mut egui::Ui, s: &mut Session) {
    let Some(peg) = s.transform_peg(s.selected) else {
        return;
    };
    let mut enabled = peg.tilt_enabled;
    let mut face_camera = peg.face_camera;
    let mut angles = peg
        .tilt
        .as_ref()
        .map_or([0.0; 2], |tilt| [tilt[0].at(s.frame), tilt[1].at(s.frame)]);
    let lock = s.doc.column(s.selected).is_some_and(|column| column.locked);
    ui.add_enabled_ui(!lock, |ui| {
        if widgets::checkbox(ui, &mut enabled, "3D rotation").changed() {
            s.set_selected_peg_tilt(enabled, angles);
            s.end_gesture();
        }
        if enabled {
            if widgets::checkbox(ui, &mut face_camera, "Face Camera")
                .on_hover_text("Tilt the stroke path while keeping its width facing Camera.")
                .changed()
            {
                s.set_selected_peg_face_camera(face_camera);
            }
            ui.horizontal_wrapped(|ui| {
                for (axis, label) in ["X ", "Y "].into_iter().enumerate() {
                    let response = ui.add(
                        egui::DragValue::new(&mut angles[axis])
                            .prefix(label)
                            .suffix("°")
                            .range(-180.0..=180.0),
                    );
                    if response.changed() {
                        s.set_selected_peg_tilt(true, angles);
                    }
                    if response.drag_stopped() || response.lost_focus() {
                        s.end_gesture();
                    }
                }
            });
        }
    });
    hint(
        ui,
        "Drag an axis ring on the canvas to rotate the peg. To move in depth, use 3D View.",
    );
}

/// The tool's name and the manual section the header's "?" opens.
fn tool_page(tool: Tool) -> (&'static str, &'static str, &'static str) {
    match tool {
        Tool::Select => ("Select", "drawing", "Select"),
        Tool::Transform => ("Transform", "drawing", "Select"),
        Tool::Brush => ("Brush", "drawing", "Brush"),
        Tool::Line => ("Line", "drawing", "Line"),
        Tool::Pencil => ("Pencil", "drawing", "Pencil"),
        Tool::Eraser => ("Eraser", "drawing", "Eraser"),
        Tool::Text => ("Text", "drawing", "Text"),
        Tool::Guides => ("Guides", "drawing", "Guides"),
        Tool::LineEditor => ("Line Editor", "drawing", "Line Editor"),
        Tool::Paint => ("Paint", "colour", "Paint"),
        Tool::CloseGap => ("Close Gap", "colour", "Close gaps"),
        Tool::Dropper => ("Dropper", "colour", "Pick a colour"),
        Tool::Hand => ("Hand", "workspace", "Navigate the canvas"),
        Tool::Zoom => ("Zoom", "workspace", "Navigate the canvas"),
    }
}

pub fn tool_properties(
    ui: &mut egui::Ui,
    s: &mut Session,
    presets: &mut Presets,
    _device: Option<&DeviceInfo>,
) {
    // The header (and the Brush, Line and Pencil's stroke preview) stay
    // pinned at the top, so changing any setting below shows its effect
    // right away (D3.25).
    let (title, page, heading) = tool_page(s.tool);
    let preview_height = (ui.available_height() * 0.14).clamp(28., 56.);
    padded(ui, |ui| {
        if form::header(ui, title, true) {
            s.manual_request = Some((page, Some(symphony_manual::anchor(heading))));
        }
        if matches!(s.tool, Tool::Brush | Tool::Line | Tool::Pencil)
            && !(s.tool == Tool::Brush && s.lasso_fill)
        {
            let pencil = s.tool == Tool::Pencil;
            let b = if pencil { s.pencil } else { s.brush };
            preview(ui, s, &b, pencil, preview_height);
        }
    });
    ui.separator();
    // Long tool settings scroll instead of being cut off, and a soft fade
    // at an edge says there's more that way.
    let out = egui::ScrollArea::vertical()
        .id_salt(("tool-properties", title))
        .auto_shrink([false, false])
        .show(ui, |ui| tool_properties_body(ui, s, presets));
    let view = out.inner_rect;
    let (offset, content) = (out.state.clamped_offset().y, out.content_size.y);
    let fade = 28.0_f32.min(view.height() * 0.25);
    let tint = theme::GLASS_PANEL;
    if offset > 1.0 {
        theme::fade_strip(
            ui.painter(),
            egui::Rect::from_min_size(view.min, egui::vec2(view.width(), fade)),
            tint,
            true,
        );
    }
    if offset + view.height() < content - 1.0 {
        theme::fade_strip(
            ui.painter(),
            egui::Rect::from_min_max(egui::pos2(view.left(), view.bottom() - fade), view.max),
            tint,
            false,
        );
    }
}

/// Each tool's settings in the same order (D3.25): one line on how to use
/// it, the settings changed most, then sections, then actions.
fn tool_properties_body(ui: &mut egui::Ui, s: &mut Session, presets: &mut Presets) {
    padded(ui, |ui| match s.tool {
        Tool::Brush => brush_controls(ui, s, presets, false),
        Tool::Pencil => brush_controls(ui, s, presets, true),
        Tool::Line => {
            use crate::session::LineShape;
            form::how(
                ui,
                if s.line_shape == LineShape::Line {
                    "Drag a line in the Brush's style. Shift snaps to 22.5° steps, Alt bends it into a curve."
                } else {
                    "Drag corner to corner in the Brush's style. Shift makes the sides equal, Alt draws from the centre."
                },
            );
            let options = LineShape::ALL.map(|shape| (shape, shape.title()));
            form::choice(
                ui,
                "Shape",
                Some("Shapes are closed, so Paint can fill them."),
                &mut s.line_shape,
                &options,
            );
            brush_controls(ui, s, presets, false);
        }
        Tool::Text => text_controls(ui, s),
        Tool::Guides => crate::views::guides::tool_ui(ui, s),
        Tool::Eraser => {
            form::how(
                ui,
                "Erases lines and paint it passes over. Pen pressure sets the size. The eraser end of your pen works with any tool.",
            );
            let e = &mut s.eraser;
            size_slider(ui, "Maximum size", &mut e.max_width, 120.0);
            e.max_width = e.max_width.max(1.0);
            size_slider(ui, "Minimum size", &mut e.min_width, 120.0);
            e.min_width = e.min_width.min(e.max_width);
            form::choice(
                ui,
                "Tip",
                Some("The shape left at the ends of a pencil line where you cut it. Brush lines and paint lose exactly the eraser's shape."),
                &mut s.eraser_tip,
                &[(Tip::Round, "Round"), (Tip::Flat, "Flat")],
            );
            form::section(ui, "eraser-reach", "Erase on", true, |ui| {
                form::toggle(
                    ui,
                    &mut s.erase_all_art,
                    "All art layers",
                    Some("Line Art, Colour Art, Overlay and Underlay together, like Harmony's Apply to Line and Colour Art."),
                );
                form::toggle(
                    ui,
                    &mut s.erase_all_layers,
                    "All layers",
                    Some("Every visible layer under the eraser, not only the selected one."),
                );
                form::toggle(
                    ui,
                    &mut s.erase_all_frames,
                    "All frames",
                    Some("The same place in every drawing of the layer, not only the one at this frame."),
                );
            });
        }
        Tool::Select | Tool::Transform => select_controls(ui, s, presets),
        Tool::Paint => {
            form::how(
                ui,
                match s.paint_mode {
                    PaintMode::Paint => {
                        "Fills a closed area, or recolours it. Click a line to recolour the line."
                    }
                    PaintMode::PaintUnpainted => {
                        "Fills only empty areas and leaves painted ones alone."
                    }
                    PaintMode::Repaint => "Recolours only areas that are already painted.",
                    PaintMode::Unpaint => "Removes the colour from an area.",
                },
            );
            let options = [
                PaintMode::Paint,
                PaintMode::PaintUnpainted,
                PaintMode::Repaint,
                PaintMode::Unpaint,
            ]
            .map(|mode| (mode, mode.title()));
            form::choice(ui, "Mode", None, &mut s.paint_mode, &options);
            form::toggle(
                ui,
                &mut s.link_bucket_fills,
                "Keep fills linked to lines",
                Some(
                    "Refits the fill when its boundary moves or is reshaped with the Line Editor.",
                ),
            );
            form::toggle(
                ui,
                &mut s.respect_protected,
                "Respect protected colours",
                Some("Leaves colours marked as protected in the Colour view alone (Shift+S)."),
            );
            form::toggle(
                ui,
                &mut s.show_strokes,
                "Show strokes",
                Some("Shows the invisible lines that close areas (K)."),
            );
        }
        Tool::CloseGap => {
            form::how(
                ui,
                "Draw a rough line near a gap: the two nearest line ends join with an invisible stroke, so the area can be painted.",
            );
            form::toggle(
                ui,
                &mut s.show_strokes,
                "Show strokes",
                Some("Shows the invisible lines that close areas (K)."),
            );
        }
        Tool::LineEditor => {
            use crate::session::LineSculpt;
            form::how(
                ui,
                "Drag over lines to reshape them. Shift-drag selects points; then drag moves only those.",
            );
            let mut mode = if s.line_sculpt == LineSculpt::SmoothPressure {
                LineSculpt::Smooth
            } else {
                s.line_sculpt
            };
            if form::choice(
                ui,
                "Mode",
                Some("Thicken and Thin change local width without moving the path or changing pressure."),
                &mut mode,
                &[
                    (LineSculpt::Push, "Push"),
                    (LineSculpt::Smooth, "Smooth"),
                    (LineSculpt::Thicken, "Thicken"),
                    (LineSculpt::Thin, "Thin"),
                ],
            ) {
                s.line_sculpt = mode;
                s.line_points.clear();
            }
            if matches!(
                s.line_sculpt,
                LineSculpt::Smooth | LineSculpt::SmoothPressure
            ) {
                form::choice(
                    ui,
                    "Smooth",
                    None,
                    &mut s.line_sculpt,
                    &[
                        (LineSculpt::Smooth, "Path"),
                        (LineSculpt::SmoothPressure, "Pressure"),
                    ],
                );
            }
            size_slider(ui, "Radius", &mut s.line_edit_radius, 200.0);
            s.line_edit_radius = s.line_edit_radius.max(1.0);
            slider(ui, "Strength", &mut s.line_edit_strength, 0.05..=1.0);
            let n = s.line_points.len();
            form::actions(ui, |ui| {
                if ui
                    .add_enabled(
                        n > 0,
                        egui::Button::new(format!("Clear point selection ({n})")),
                    )
                    .clicked()
                {
                    s.line_points.clear();
                }
            });
        }
        Tool::Dropper => {
            form::how(ui, "Click a line or painted area to pick up its colour.");
            #[cfg(target_os = "macos")]
            form::actions(ui, |ui| {
                if ui.button("Pick colour from screen").clicked() {
                    crate::screen_colour::pick(ui.ctx(), s.key.clone());
                }
            });
        }
        Tool::Hand => form::how(
            ui,
            "Drag to pan. Hold Space with any tool to pan, Shift+Space to rotate.",
        ),
        Tool::Zoom => form::how(
            ui,
            "Click to zoom in, Option/Alt-click to zoom out. Pinch or Cmd/Ctrl+scroll also zoom.",
        ),
    });
}

/// Select and Transform: how to use it, the mode, its options, then the
/// actions on the selection.
fn select_controls(ui: &mut egui::Ui, s: &mut Session, presets: &mut Presets) {
    let select = s.tool == Tool::Select;
    form::how(
        ui,
        if select {
            "Click or drag around artwork to select it, then drag, scale or rotate it. Option/Alt uses the other mode once."
        } else {
            "Click artwork to pick its layer. Drag to move, corner handles to scale, just outside a corner to rotate."
        },
    );
    form::choice(
        ui,
        "Mode",
        None,
        &mut s.marquee_mode,
        &[(false, "Lasso"), (true, "Marquee")],
    );
    if select {
        form::toggle(
            ui,
            &mut s.cutter_mode,
            "Cutter",
            Some("Draw a boundary to split the artwork and select the pieces inside."),
        );
        form::toggle(
            ui,
            &mut s.show_selected_points,
            "Show selected points",
            None,
        );
    }
    form::toggle(
        ui,
        &mut s.easy_drag,
        "Easy drag",
        Some("Drag the selection from anywhere inside its box, not only on the artwork."),
    );
    if !select {
        rotation_3d(ui, s);
    }
    ui.add_space(4.0);
    let n = s.selection.strokes.len();
    if select {
        form::value(
            ui,
            "Selected",
            &format!("{n} stroke{}", if n == 1 { "" } else { "s" }),
        );
    }
    form::actions(ui, |ui| {
        for (label, horizontal) in [("Flip horizontal", true), ("Flip vertical", false)] {
            if ui.button(label).clicked() {
                if select {
                    s.flip_selection(horizontal);
                } else {
                    let l = s.selected;
                    s.adjust_peg(l, |v| {
                        if horizontal {
                            v.scale_x = -v.scale_x;
                        } else {
                            v.scale_y = -v.scale_y;
                        }
                    });
                    s.end_gesture();
                }
            }
        }
        if select {
            let stencil = s.selected_stencil();
            let new_stencil = ui
                .add_enabled(
                    stencil.is_some(),
                    egui::Button::new("New thickness stencil"),
                )
                .on_hover_text("Save this pencil line's thickness as a Pencil preset")
                .on_disabled_hover_text("Select one pencil line first");
            if new_stencil.clicked() {
                if let Some(st) = stencil {
                    let mut settings = s.pencil;
                    settings.stencil = Some(st);
                    let name = presets.add(PresetTool::Pencil, "Stencil", settings);
                    s.notice = Some(format!("Added the pencil preset {name}"));
                }
            }
            // Removing comes last (D3.21).
            if ui.add_enabled(n > 0, egui::Button::new("Delete")).clicked() {
                s.delete_selection();
            }
        }
    });
    if select {
        selected_brush_properties(ui, s, presets);
    }
}

/// A colour chip edits the paint; its name selects the swatch for drawing.
pub fn colour(ui: &mut egui::Ui, s: &mut Session) {
    padded(ui, |ui| {
        let state = ui.scope_id().with(("colour-edit", &s.key));
        let rename = state.with("rename");
        let removal = state.with("remove");
        // Harmony's List and Swatch modes (Colours > Swatch Mode), kept
        // between sessions.
        let mode = egui::Id::unique("colour-view-swatch-mode");
        let mut tiles = ui.data_mut(|d| *d.get_persisted_mut_or_default::<bool>(mode));
        // The palette's name heads the view (D3.25); below it the list's
        // own bar: how it shows on the left, add and remove at the right
        // (D3.22).
        if form::header(ui, &s.doc.palette.name, true) {
            s.manual_request = Some(("colour", Some(symphony_manual::anchor("The palette"))));
        }
        let compact = ui.available_width() < 178.;
        let mode_label = if compact { "Grid" } else { "Swatches" };
        ui.horizontal_wrapped(|ui| {
            widgets::segmented(
                ui,
                "colour-mode",
                &mut tiles,
                &[(false, "List"), (true, mode_label)],
                false,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Right to left, so listed last to first.
                let options = &s.doc.palette.swatches;
                let can_remove = options.len() > 1;
                if icons::button(ui, Icon::Minus, false, can_remove, "Remove colour").clicked() {
                    if let Some(other) = options.iter().find(|sw| sw.id != s.swatch) {
                        ui.data_mut(|d| d.insert_temp(removal, (s.swatch, other.id)));
                    }
                }
                if icons::button(ui, Icon::Plus, false, true, "Add colour").clicked() {
                    s.add_swatch();
                    ui.data_mut(|d| d.insert_temp(rename, (s.swatch, String::from("New colour"))));
                }
            });
        });
        ui.data_mut(|d| d.insert_persisted(mode, tiles));
        let swatches = s.doc.palette.swatches.clone();
        // With room, the current colour's editor sits in the view: beside
        // the colours when wide, above them when tall. Narrow and short,
        // the chips open it as a popup.
        let (width, height) = (ui.available_width(), ui.available_height());
        let fit = symphony_ui::adaptive::Fit::of_width(width);
        let wide = fit == symphony_ui::adaptive::Fit::Wide;
        // Beside the colours it needs the height of its picker and a few
        // rows; above them, room for the list too.
        let wide = wide && height >= 400.0;
        let tall = height >= 620.0 && fit == symphony_ui::adaptive::Fit::Regular;
        let inline = wide || tall;
        let list = |ui: &mut egui::Ui, s: &mut Session| {
            egui::ScrollArea::vertical()
                .id_salt("colour-list")
                .show(ui, |ui| {
                    if tiles {
                        swatch_tiles(ui, s, &swatches, rename);
                    } else {
                        for (index, sw) in swatches.iter().enumerate() {
                            ui.push_id(sw.id.0, |ui| {
                                swatch_row(ui, s, sw, index, swatches.len(), rename, inline)
                            });
                        }
                    }
                });
        };
        if wide {
            let editor = if width >= 900.0 {
                540.0
            } else {
                (width * 0.55).clamp(250.0, 320.0)
            };
            symphony_ui::adaptive::columns(
                ui,
                true,
                editor,
                s,
                |ui, s| {
                    egui::ScrollArea::vertical()
                        .id_salt("colour-editor")
                        .show(ui, |ui| inline_editor(ui, s, editor - 8.0));
                },
                |ui, s| list(ui, s),
            );
        } else if tall {
            egui::ScrollArea::vertical()
                .id_salt("colour-editor")
                .max_height(height * 0.6)
                .show(ui, |ui| inline_editor(ui, s, width - 8.0));
            ui.separator();
            list(ui, s);
        } else {
            list(ui, s);
        }
        let pending = ui.data(|d| d.get_temp::<(Id, Id)>(removal));
        if let Some((id, mut next)) = pending {
            if let Some(sw_name) = s.doc.palette.get(id).map(|sw| sw.name.clone()) {
                theme::glass_modal(ui.ctx(), removal).show(ui.ctx(), |ui| {
                    ui.set_max_width(400.0);
                    ui.heading(format!("Remove {}?", sw_name));
                    ui.add_space(6.0);
                    ui.label("Use this colour for its strokes and fills:");
                    egui::ComboBox::from_id_salt("replacement")
                        .selected_text(s.doc.palette.get(next).map_or("", |sw| sw.name.as_str()))
                        .show_ui(ui, |ui| {
                            for item in swatches.iter().filter(|item| item.id != id) {
                                ui.selectable_value(&mut next, item.id, &item.name);
                            }
                        });
                    ui.data_mut(|d| d.insert_temp(removal, (id, next)));
                    widgets::dialog_row(ui, |ui| {
                        if ui.button("Remove colour").clicked() {
                            s.delete_swatch(id, next);
                            ui.data_mut(|d| d.remove::<(Id, Id)>(removal));
                        }
                        if ui.button("Cancel").clicked() || widgets::dialog_cancel(ui.ctx()) {
                            ui.data_mut(|d| d.remove::<(Id, Id)>(removal));
                        }
                    });
                });
            }
        }
    });
}

/// The current colour's editor, in the Colour view when it has room.
fn inline_editor(ui: &mut egui::Ui, s: &mut Session, width: f32) {
    use super::colour_picker as picker;
    let Some(sw) = s.doc.palette.get(s.swatch).cloned() else {
        return;
    };
    let id = egui::Id::unique(("colour-view-editor", sw.id.0));
    // Moving to another colour ends the last one's edit, which puts the
    // colour it was and the colour it became among the recent ones.
    let last_id = egui::Id::unique("colour-view-editor-last");
    let last = ui.data(|d| d.get_temp::<Id>(last_id));
    if let Some(last) = last.filter(|l| *l != sw.id) {
        let rgba = s.doc.swatch_rgba(last);
        picker::closed(
            ui.ctx(),
            egui::Id::unique(("colour-view-editor", last.0)),
            rgba,
        );
    }
    ui.data_mut(|d| d.insert_temp(last_id, sw.id));
    ui.horizontal(|ui| {
        hint(ui, "Editing");
        ui.add(egui::Label::new(&sw.name).truncate());
    });
    let mut rgba = sw.rgba();
    let mut dynamics = sw.dynamics.clone();
    let edited = picker::body(ui, id, &mut rgba, true, Some(&mut dynamics), width);
    if edited.colour {
        s.set_swatch(sw.id, rgba);
    }
    if edited.dynamics {
        s.set_swatch_dynamics(sw.id, dynamics);
    }
}

/// Space between a swatch and the row or tile around it.
const SWATCH_INSET: u8 = 4;

/// Rename, protect and reorder: the same menu in both modes.
fn swatch_menu(
    ui: &mut egui::Ui,
    s: &mut Session,
    sw: &symphony_core::palette::Swatch,
    index: usize,
    count: usize,
    rename: egui::Id,
) {
    if ui.button("Rename").clicked() {
        ui.data_mut(|d| d.insert_temp(rename, (sw.id, sw.name.clone())));
        ui.close();
    }
    let protect = if sw.protected {
        "Unprotect Colour"
    } else {
        "Protect Colour"
    };
    if ui.button(protect).clicked() {
        s.toggle_protect_swatch(sw.id);
        ui.close();
    }
    for (label, delta, enabled) in [
        ("Move up", -1, index > 0),
        ("Move down", 1, index + 1 < count),
    ] {
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            s.move_swatch(sw.id, delta);
            ui.close();
        }
    }
}

/// The name being typed for `sw`, in `rect`. Returns false when `sw` isn't
/// being renamed.
fn rename_field(
    ui: &mut egui::Ui,
    s: &mut Session,
    sw: &symphony_core::palette::Swatch,
    rename: egui::Id,
    rect: egui::Rect,
) -> bool {
    let draft = ui.data(|d| d.get_temp::<(Id, String)>(rename));
    let Some((id, mut text)) = draft.filter(|(id, _)| *id == sw.id) else {
        return false;
    };
    let edit = ui.put(rect, egui::TextEdit::singleline(&mut text));
    if !edit.has_focus() && !edit.lost_focus() {
        edit.request_focus();
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.data_mut(|d| d.remove::<(Id, String)>(rename));
    } else if edit.lost_focus() {
        s.rename_swatch(id, &text);
        ui.data_mut(|d| d.remove::<(Id, String)>(rename));
    } else {
        ui.data_mut(|d| d.insert_temp(rename, (id, text)));
    }
    true
}

/// List mode: one row per colour. The whole row selects the colour for
/// drawing; the chip opens its editor.
fn swatch_row(
    ui: &mut egui::Ui,
    s: &mut Session,
    sw: &symphony_core::palette::Swatch,
    index: usize,
    count: usize,
    rename: egui::Id,
    inline: bool,
) {
    use super::colour_picker::{self as picker, CHIP, CHIP_RADIUS};
    let inset = f32::from(SWATCH_INSET);
    let (rect, row) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), CHIP + 2.0 * inset),
        egui::Sense::click(),
    );
    let selected = s.swatch == sw.id;
    row.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &sw.name));
    let radius = theme::around(CHIP_RADIUS, SWATCH_INSET);
    if selected {
        ui.painter()
            .rect_filled(rect, radius, ui.visuals().selection.bg_fill);
    } else if row.hovered() {
        ui.painter()
            .rect_filled(rect, radius, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    theme::focus_ring(ui, &row);
    let chip_rect =
        egui::Rect::from_min_size(rect.min + egui::vec2(inset, inset), egui::vec2(CHIP, CHIP));
    picker::paint_swatch_chip(ui, chip_rect, sw, CHIP_RADIUS);
    let mut chip = ui
        .interact(chip_rect, ui.scope_id().with("chip"), egui::Sense::click())
        .accessible_name(format!(
            "{} {}",
            if inline { "Select" } else { "Edit" },
            sw.name
        ))
        .on_hover_text(if inline {
            picker::opacity_tip(sw.opacity)
        } else {
            format!("Edit colour · {}", picker::opacity_tip(sw.opacity))
        });
    theme::focus_ring(ui, &chip);
    let mut rgba = sw.rgba();
    // With the editor already in the view, the chip just picks the colour.
    let mut toggle = (chip.clicked() && !inline).then_some(egui::SetOpenCommand::Toggle);
    // Screenshot mode (SYMPHONY_SHOT_PICKER) opens the current colour's editor.
    if selected
        && !inline
        && ui
            .ctx()
            .data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("shot-open-colour-editor")))
            .is_some()
    {
        toggle = Some(egui::SetOpenCommand::Bool(true));
    }
    let mut dynamics = sw.dynamics.clone();
    if picker::editor_with(&mut chip, &mut rgba, true, toggle, Some(&mut dynamics)) {
        s.set_swatch_dynamics(sw.id, dynamics);
    }
    if chip.clicked() || chip.changed() || row.clicked() {
        s.swatch = sw.id;
    }
    if chip.changed() {
        s.set_swatch(sw.id, rgba);
    }
    // Harmony marks a protected colour with a red bar beside it.
    let mut name_right = rect.right() - inset;
    if sw.protected {
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.right() - inset - 3.0, chip_rect.top()),
            egui::vec2(3.0, CHIP),
        );
        ui.painter().rect_filled(bar, 1.0, theme::STATE_DANGER);
        ui.interact(bar, ui.scope_id().with("protected"), egui::Sense::hover())
            .on_hover_text("Protected colour");
        name_right = bar.left() - inset;
    }
    let name_rect = egui::Rect::from_min_max(
        egui::pos2(chip_rect.right() + 2.0 * inset, rect.top()),
        egui::pos2(name_right, rect.bottom()),
    );
    if rename_field(ui, s, sw, rename, name_rect.shrink2(egui::vec2(0.0, 2.0))) {
        return;
    }
    let text = if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    widgets::fitted_text(
        ui,
        ui.painter(),
        name_rect.left_center(),
        egui::Align2::LEFT_CENTER,
        &sw.name,
        theme::body(),
        text,
        name_rect.width().max(0.),
    );
    if row.double_clicked() {
        ui.data_mut(|d| d.insert_temp(rename, (sw.id, sw.name.clone())));
    }
    row.context_menu(|ui| swatch_menu(ui, s, sw, index, count, rename));
}

/// Swatch mode: the colours as a grid of squares, the name on hover.
/// Click picks a colour, double-click edits it.
fn swatch_tiles(
    ui: &mut egui::Ui,
    s: &mut Session,
    swatches: &[symphony_core::palette::Swatch],
    rename: egui::Id,
) {
    use super::colour_picker as picker;
    // Tool-button sized, with their corners.
    const TILE: f32 = theme::TOOL_BUTTON;
    const RADIUS: u8 = theme::GLASS_CONTROL_RADIUS;
    const RING_GAP: u8 = 2;
    let gap = f32::from(SWATCH_INSET);
    ui.add_space(f32::from(RING_GAP) + 1.5);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap + 1.5, gap + 1.5);
        ui.add_space(f32::from(RING_GAP) + 1.5);
        for (index, sw) in swatches.iter().enumerate() {
            ui.push_id(sw.id.0, |ui| {
                let (rect, tile) =
                    ui.allocate_exact_size(egui::vec2(TILE, TILE), egui::Sense::click());
                tile.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        true,
                        s.swatch == sw.id,
                        &sw.name,
                    )
                });
                picker::paint_swatch_chip(ui, rect, sw, RADIUS);
                if s.swatch == sw.id {
                    picker::paint_ring(ui, rect, RADIUS, RING_GAP);
                } else if tile.hovered() {
                    ui.painter().rect_stroke(
                        rect.expand(f32::from(RING_GAP)),
                        theme::around(RADIUS, RING_GAP),
                        egui::Stroke::new(1.0, ui.visuals().widgets.hovered.fg_stroke.color),
                        egui::StrokeKind::Outside,
                    );
                }
                if sw.protected {
                    // The same red bar as List mode, inside the tile.
                    let bar = egui::Rect::from_min_size(
                        egui::pos2(rect.right() - 6.0, rect.top() + 6.0),
                        egui::vec2(3.0, TILE - 12.0),
                    );
                    ui.painter().rect_filled(bar, 1.0, theme::STATE_DANGER);
                }
                theme::focus_ring(ui, &tile);
                let mut tile = tile.on_hover_text(if sw.protected {
                    format!(
                        "{} · protected · {}",
                        sw.name,
                        picker::opacity_tip(sw.opacity)
                    )
                } else {
                    format!("{} · {}", sw.name, picker::opacity_tip(sw.opacity))
                });
                let mut rgba = sw.rgba();
                let open = tile
                    .double_clicked()
                    .then_some(egui::SetOpenCommand::Bool(true));
                let mut dynamics = sw.dynamics.clone();
                if picker::editor_with(&mut tile, &mut rgba, true, open, Some(&mut dynamics)) {
                    s.set_swatch_dynamics(sw.id, dynamics);
                }
                if tile.clicked() || tile.changed() {
                    s.swatch = sw.id;
                }
                if tile.changed() {
                    s.set_swatch(sw.id, rgba);
                }
                tile.context_menu(|ui| {
                    let field = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(160.0, 22.0));
                    if !rename_field(ui, s, sw, rename, field) {
                        swatch_menu(ui, s, sw, index, swatches.len(), rename);
                    }
                });
            });
        }
    });
}

/// Preferences: Workflow (DESIGN §11) and AI (DESIGN §16).
/// Preferences > Drawing.
pub fn prefs_drawing(ui: &mut egui::Ui, s: &mut Session) {
    section(ui, "Lines");
    form::slider_row(
        ui,
        "Stroke detail",
        Some("How many of a line's pen points to keep. Lines are always drawn as smooth curves; lower detail makes them lighter and steadier, 100% keeps every point."),
        egui::Slider::new(&mut s.stroke_detail, 0.1..=1.0)
            .step_by(0.01)
            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
            .custom_parser(|t| {
                t.trim_end_matches('%')
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .map(|v| v / 100.0)
            }),
    );
    form::slider(
        ui,
        "Pressure response",
        Some("Lower makes light strokes heavier. 1.0 is linear."),
        &mut s.pressure_gamma,
        0.3..=3.0,
        true,
    );
    ui.add_space(8.0);
    section(ui, "Tools");
    form::toggle(
        ui,
        &mut s.brush_size_cursor,
        "Brush size cursor",
        Some("Shows the brush size as a circle around the cursor, as in Harmony."),
    );
    form::toggle(ui, &mut s.size_follows_zoom, "Brush size follows zoom", Some("On: a brush is the same size on screen at any zoom, so zoomed-in lines are finer. Off (default): sizes belong to the drawing, so zooming in makes the brush look bigger."));
    form::toggle(
        ui,
        &mut s.respect_protected,
        "Respect protected colours",
        Some("Painting leaves protected colours alone (Shift+S)."),
    );
    ui.add_space(8.0);
    section(ui, "Art layers");
    form::toggle(ui, &mut s.overlay_underlay, "Support Overlay and Underlay Arts", Some("Adds the Overlay and Underlay art layers to Line Art and Colour Art, as in Harmony's Advanced preferences."));
}

/// Preferences > Canvas.
pub fn prefs_canvas(ui: &mut egui::Ui, s: &mut Session) {
    section(ui, "Colours");
    let defaults = crate::session::CanvasColours::default();
    let c = &mut s.colours;
    for (label, value, default, tip) in [
        (
            "Stage",
            &mut c.stage,
            defaults.stage,
            "The empty stage behind your drawing. Exports still render on white.",
        ),
        (
            "Around the stage",
            &mut c.surround,
            defaults.surround,
            "The area outside the stage.",
        ),
        (
            "Onion skin: previous",
            &mut c.onion_before,
            defaults.onion_before,
            "Tint of earlier drawings.",
        ),
        (
            "Onion skin: next",
            &mut c.onion_after,
            defaults.onion_after,
            "Tint of later drawings.",
        ),
    ] {
        form::row(ui, label, Some(tip), |ui| {
            super::colour_picker::rgb(ui, value).on_hover_text(tip);
            if *value != default && ui.small_button("Reset").clicked() {
                *value = default;
            }
        });
    }
    // Show strokes and Preview all art layers live in View → Show
    // (one home, D3.30).
}

/// Preferences > Workflow and shortcuts. The list can be filtered.
pub fn prefs_workflow(ui: &mut egui::Ui, profile: &mut Profile) {
    section(ui, "Shortcut profile");
    form::choice(
        ui,
        "Profile",
        None,
        profile,
        &[Profile::Harmony, Profile::Symphony].map(|p| (p, p.title())),
    );
    hint(ui, profile.blurb());
    ui.add_space(8.0);
    section(ui, "Shortcuts");
    let id = ui.scope_id().with("shortcut-filter");
    let mut filter = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.add(
        egui::TextEdit::singleline(&mut filter)
            .hint_text("Filter, e.g. onion or Alt")
            .desired_width(f32::INFINITY),
    );
    ui.data_mut(|d| d.insert_temp(id, filter.clone()));
    let needle = filter.to_lowercase();
    egui::Grid::new("shortcuts")
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            for a in Action::ALL {
                let l = crate::keymap::label(*profile, a);
                let hay = format!("{} {} {}", a.name(), a.id(), l).to_lowercase();
                if !needle.is_empty() && !hay.contains(&needle) {
                    continue;
                }
                ui.label(a.name()).on_hover_text(a.id());
                ui.colored_label(
                    theme::TEXT_SECONDARY,
                    if l.is_empty() { "None".to_owned() } else { l },
                );
                ui.end_row();
            }
        });
    hint(
        ui,
        "Harmony shortcuts follow Harmony 27's published defaults.",
    );
}

/// Downloads of assisted-tool models, running on worker threads.
#[derive(Default)]
pub struct Models {
    jobs: Vec<ModelJob>,
    /// The last thing that went wrong, per model title.
    errors: Vec<(&'static str, String)>,
}

struct ModelJob {
    title: &'static str,
    done: std::sync::Arc<std::sync::atomic::AtomicU64>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    result: std::sync::mpsc::Receiver<Result<(), String>>,
}

impl Models {
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    fn start(&mut self, model: &'static symphony_assist::ModelInfo) {
        use std::sync::atomic::{AtomicBool, AtomicU64};
        let done = std::sync::Arc::new(AtomicU64::new(0));
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (d, c) = (done.clone(), cancel.clone());
        std::thread::spawn(move || {
            let _ = tx.send(symphony_assist::download(model, &d, &c));
        });
        self.errors.retain(|(t, _)| *t != model.title);
        self.jobs.push(ModelJob {
            title: model.title,
            done,
            cancel,
            result: rx,
        });
    }

    fn collect(&mut self) {
        let mut finished = Vec::new();
        self.jobs.retain(|job| match job.result.try_recv() {
            Ok(result) => {
                finished.push((job.title, result));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for (title, result) in finished {
            if let Err(e) = result {
                self.errors.push((title, e));
            }
        }
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1_000_000.0).round())
}

/// Preferences > AI.
/// One extra, as a card: its name, its facts, what it does, and actions.
fn extra_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(6.0);
    egui::Frame::new()
        .fill(theme::BG_RAISED)
        .corner_radius(theme::RADIUS_CONTROL)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// What a card says about where an extra comes from and whether it's
/// been checked (docs/plans/extra-tools.md).
fn extra_facts(ui: &mut egui::Ui, kind: &str, approved: bool, uses_ai: bool, from: &str) {
    ui.horizontal_wrapped(|ui| {
        let mut words = vec![kind.to_owned()];
        if !from.is_empty() {
            words.push(from.to_owned());
        }
        if uses_ai {
            words.push("Uses AI".into());
        }
        hint(ui, &words.join(" · "));
        if approved {
            ui.colored_label(theme::STATE_OK, "Approved");
        } else {
            ui.colored_label(theme::TEXT_SECONDARY, "Not reviewed").on_hover_text(
                "Symphony hasn't checked this one. Node groups are data only, and code nodes can only change pixels, but check where it comes from.",
            );
        }
    });
}

/// Preferences → Extra tools: a browser of plugins and tools made for
/// Symphony. Browse, download what you want, remove it any time.
pub fn prefs_extras(
    ui: &mut egui::Ui,
    use_no_ai: bool,
    models: &mut Models,
    browser: &mut crate::extras::Browser,
    installed: &mut Vec<crate::extras::Installed>,
) {
    use crate::extras;
    browser.poll();
    if std::mem::take(&mut browser.changed) {
        *installed = extras::installed();
    }
    // Opening the page is asking to browse: look once per session.
    // Screenshot runs and tests stay offline.
    let offline = cfg!(test) || std::env::var_os("SYMPHONY_SCREENSHOT").is_some();
    if !offline && browser.results.is_none() && !browser.busy() && browser.error.is_none() {
        browser.search(ui.ctx());
    }
    form::how(
        ui,
        "Plugins and tools made for Symphony. Download what you want; remove it any time.",
    );
    // Find and show (D3.25): a filter and what to list.
    let id = ui.scope_id().with("extras-filter");
    let (mut filter, mut mine) = ui
        .data(|d| d.get_temp::<(String, bool)>(id))
        .unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut filter)
                .hint_text("Find an extra")
                .desired_width(220.0),
        );
        widgets::segmented(
            ui,
            "extras-show",
            &mut mine,
            &[(false, "All"), (true, "Installed")],
            false,
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!browser.busy(), egui::Button::new("Refresh"))
                .clicked()
            {
                browser.search(ui.ctx());
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(id, (filter.clone(), mine)));
    let wanted = |text: &str| {
        let filter = filter.trim().to_lowercase();
        filter.is_empty() || text.to_lowercase().contains(&filter)
    };
    if browser.busy() {
        ui.horizontal(|ui| {
            ui.spinner();
            hint(
                ui,
                &match browser.installing() {
                    Some(repo) => format!("Downloading {repo}…"),
                    None => "Looking for extras…".to_owned(),
                },
            );
        });
    }
    if let Some(e) = &browser.error {
        ui.colored_label(theme::STATE_DANGER, e);
    }

    // Symphony's own extras first.
    let shown_models: Vec<_> = symphony_assist::MODELS
        .iter()
        .filter(|m| {
            (!mine || symphony_assist::installed(m))
                && wanted(&format!("{} {}", m.title, m.purpose))
        })
        .collect();
    model_cards(ui, use_no_ai, models, &shown_models);

    // Then what's installed from elsewhere, and everything on GitHub.
    let mut removed = None;
    for (i, extra) in installed.iter().enumerate() {
        let m = &extra.manifest;
        if !wanted(&format!("{} {}", m.name, m.description)) {
            continue;
        }
        extra_card(ui, |ui| {
            ui.label(egui::RichText::new(&m.name).strong());
            let from = if extra.source.repo.is_empty() {
                "from a folder".to_owned()
            } else {
                extra.source.repo.clone()
            };
            extra_facts(
                ui,
                m.kind_title().unwrap_or("Extra"),
                extra.source.approved.is_some(),
                m.uses_ai,
                &from,
            );
            if !m.description.is_empty() {
                ui.label(&m.description);
            }
            ui.horizontal(|ui| {
                hint(ui, "Installed");
                if ui.button("Remove").clicked() {
                    removed = Some(i);
                }
            });
        });
    }
    if let Some(i) = removed {
        if let Err(e) = extras::remove(&installed[i]) {
            browser.error = Some(e);
        }
        *installed = extras::installed();
    }
    let mut install = None;
    if !mine {
        if let Some(results) = &browser.results {
            for listing in results.iter().filter(|l| {
                !installed
                    .iter()
                    .any(|i| i.source.repo.eq_ignore_ascii_case(&l.repo))
                    && wanted(&format!("{} {}", l.repo, l.description))
            }) {
                extra_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&listing.repo).strong());
                        hint(ui, &format!("★ {}", listing.stars));
                    });
                    extra_facts(ui, "Extra", listing.approved.is_some(), false, "GitHub");
                    if !listing.description.is_empty() {
                        ui.label(&listing.description);
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!browser.busy(), egui::Button::new("Download"))
                            .clicked()
                        {
                            install = Some(listing.clone());
                        }
                        ui.hyperlink_to("Page", &listing.url);
                    });
                });
            }
        }
    }
    if let Some(listing) = install {
        browser.install(ui.ctx(), listing);
    }

    ui.add_space(10.0);
    form::actions(ui, |ui| {
        if ui
            .button("Add from a folder…")
            .on_hover_text(
                "Install an extra from this computer, for trying yours before you publish it",
            )
            .clicked()
        {
            if let Some(folder) = rfd::FileDialog::new()
                .set_title("Add an extra")
                .pick_folder()
            {
                match extras::install_folder(&folder) {
                    Ok(_) => *installed = extras::installed(),
                    Err(e) => browser.error = Some(e),
                }
            }
        }
    });
    hint(
        ui,
        "Make your own: in the Node view, right-click a group and choose Save as extra…, \
         then put the folder on GitHub with the topic symphony-extra.",
    );
}

/// Symphony's own optional models (Height Map's Estimate), as extras.
fn model_cards(
    ui: &mut egui::Ui,
    use_no_ai: bool,
    models: &mut Models,
    shown: &[&&'static symphony_assist::ModelInfo],
) {
    use std::sync::atomic::Ordering;
    models.collect();
    for &&model in shown {
        ui.add_space(8.0);
        egui::Frame::new()
            .fill(theme::BG_RAISED)
            .corner_radius(theme::RADIUS_CONTROL)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(model.title).strong());
                    if !model.commercial {
                        ui.colored_label(theme::STATE_DANGER, "Non-commercial only");
                    }
                });
                // The same facts as any extra.
                extra_facts(ui, "Model for Height Map", true, true, "By Symphony");
                ui.label(model.purpose);
                if !model.commercial {
                    hint(
                        ui,
                        "Its licence allows personal, school and other unpaid work only. \
                         Scenes it works on are marked, and shouldn't be used for paid \
                         work. Small is free for any use.",
                    );
                }
                hint(
                    ui,
                    &format!(
                        "Used by {}. {}. Licence {}. {}",
                        model.used_by,
                        megabytes(model.bytes),
                        model.licence,
                        model.hardware
                    ),
                );
                ui.hyperlink_to("Model page", model.page);
                let job = models
                    .jobs
                    .iter()
                    .find(|j| j.title == model.title)
                    .map(|j| (j.done.load(Ordering::Relaxed), j.cancel.clone()));
                ui.horizontal(|ui| {
                    if let Some((done, cancel)) = job {
                        ui.add(
                            egui::ProgressBar::new(done as f32 / model.bytes.max(1) as f32)
                                .desired_width(180.0)
                                .text(format!("{} of {}", megabytes(done), megabytes(model.bytes))),
                        );
                        if ui.button("Stop").clicked() {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    } else if symphony_assist::installed(model) {
                        let active = std::ptr::eq(symphony_assist::depth_model(), model);
                        let mut on = active;
                        if ui.radio_value(&mut on, true, "Use for Estimate").clicked() && !active {
                            symphony_assist::choose_depth(model.file);
                        }
                        if ui.button("Remove").clicked() {
                            if let Err(e) = symphony_assist::remove(model) {
                                models.errors.push((model.title, e));
                            }
                        }
                    } else if ui
                        .button(if model.commercial {
                            format!("Download ({})", megabytes(model.bytes))
                        } else {
                            format!("Download ({}, non-commercial)", megabytes(model.bytes))
                        })
                        .on_hover_text(format!("From {}", model.page))
                        .clicked()
                    {
                        models.start(model);
                    }
                });
                if let Some((_, e)) = models.errors.iter().find(|(t, _)| *t == model.title) {
                    ui.colored_label(theme::STATE_DANGER, e);
                }
                if use_no_ai && symphony_assist::installed(model) {
                    hint(ui, "Downloaded, but off while Use no AI is on.");
                }
            });
    }
}

/// Help > Icon sheet: every icon side by side for review (D7.7).
pub fn icon_sheet(ui: &mut egui::Ui) {
    egui::Grid::new("icon-proof")
        .spacing(egui::vec2(6.0, 4.0))
        .show(ui, |ui| {
            for group in Icon::ALL.chunks(9) {
                for &icon in group {
                    ui.vertical_centered(|ui| {
                        ui.set_width(74.0);
                        icons::button(ui, icon, false, true, &format!("{icon:?}"));
                        icons::tool_button(ui, icon, true, true, &format!("{icon:?}"));
                        let label = match icon {
                            Icon::FirstFrame => "First frame",
                            Icon::PrevFrame => "Previous frame",
                            Icon::NextFrame => "Next frame",
                            Icon::LastFrame => "Last frame",
                            Icon::EyeOff => "Hidden",
                            Icon::Eye => "Visible",
                            Icon::Onion => "Onion skin",
                            Icon::RotateLeft => "Rotate left",
                            Icon::RotateRight => "Rotate right",
                            Icon::ZoomOut => "Zoom out",
                            Icon::CloseGap => "Close gap",
                            _ => &format!("{icon:?}"),
                        };
                        ui.small(label);
                    });
                }
                ui.end_row();
            }
        });
}

pub fn planned(ui: &mut egui::Ui, what: &str, milestone: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(32.0);
        ui.label(egui::RichText::new(what).strong());
        ui.colored_label(
            theme::TEXT_SECONDARY,
            format!("Coming in {milestone}. See docs/ROADMAP.md."),
        );
    });
}
