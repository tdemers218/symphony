//! The Colour Lab view: a lit shape (sphere, cube, cylinder, cone, torus or
//! cloth) to find shading colours on, colours that go with the object's
//! colour, and for any colour picked off it, how to paint it over the flat
//! base with a blend mode and opacity. The maths is `symphony_core::lab`; this
//! file is its controls. Rendering runs on a background thread, and the UI
//! keeps showing the last image until the new one is ready.

use std::sync::mpsc::{channel, Receiver};

use eframe::egui::{self, Color32, Pos2, Sense, Stroke};
use symphony_core::lab::{self, Lab, Light, Shape, Surface, RECIPE_MODES};
use symphony_ui::{form, theme, widgets};

use super::colour_picker as picker;
use crate::session::Session;

/// A quick render's size in pixels, shown while settings change; the
/// sharp one follows at the size the picture is shown (`size`).
const PREVIEW: u32 = 360;
/// The sharpest render, in pixels.
const MOST: u32 = 1440;

/// Pixels to render for a picture `side` points wide: one per screen
/// pixel, in steps so resizing the view doesn't re-render all the time.
fn render_size(side: f32, pixels_per_point: f32) -> u32 {
    let px = (side * pixels_per_point).ceil() as u32;
    px.div_ceil(120).saturating_mul(120).clamp(PREVIEW, MOST)
}
/// Space around the render, and so its corner radius (D6.3).
const INSET: i8 = 4;

#[derive(Default)]
pub struct LabState {
    pub lab: Lab,
    /// Whether the object colour has been set yet (it starts as the
    /// current colour the first time the Lab opens).
    seeded: bool,
    shown: Option<Shown>,
    /// The layout the Lab is in, so its picture glides when that changes.
    mode: u64,
    job: Option<(Lab, Receiver<lab::Image>)>,
    /// Pixels the picture is shown at.
    size: u32,
    /// Where was picked, across and down the picture (0 to 1).
    picked: Option<[f32; 2]>,
    /// Recipe opacity, 0..=1.
    opacity: Option<f32>,
    /// The picture last chosen, to go back to when Picture is switched
    /// back on.
    last_picture: Option<lab::Picture>,
}

struct Shown {
    lab: Lab,
    image: lab::Image,
    texture: egui::TextureHandle,
}

/// Where the colour editor leaves a colour to open the Lab with.
pub fn open_request() -> egui::Id {
    egui::Id::unique("open-colour-lab")
}

impl LabState {
    /// Light this colour.
    pub fn use_colour(&mut self, rgb: [u8; 3]) {
        self.lab.object = rgb;
        self.seeded = true;
        self.picked = None;
    }

    /// Screenshot mode: pick a pixel of a quick render.
    pub fn pick(&mut self, pixel: [u32; 2]) {
        self.picked = Some(pixel.map(|p| (p as f32 + 0.5) / PREVIEW as f32));
    }

    /// Whether the current settings have been rendered.
    #[cfg(test)]
    pub fn ready(&self) -> bool {
        self.shown.as_ref().is_some_and(|s| s.lab == self.lab)
    }

    /// Start a render when the settings changed and none is running; take
    /// a finished one.
    fn update(&mut self, ctx: &egui::Context) {
        if let Some((_, rx)) = &self.job {
            match rx.try_recv() {
                Ok(image) => {
                    let (lab, _) = self.job.take().expect("job");
                    let pixels = image
                        .pixels
                        .iter()
                        .map(|&[r, g, b]| Color32::from_rgb(r, g, b))
                        .collect();
                    let colour =
                        egui::ColorImage::new([image.size as usize, image.size as usize], pixels);
                    let texture = match self.shown.take() {
                        Some(mut shown) => {
                            shown.texture.set(colour, egui::TextureOptions::LINEAR);
                            shown.texture
                        }
                        None => {
                            ctx.load_texture("colour-lab", colour, egui::TextureOptions::LINEAR)
                        }
                    };
                    self.shown = Some(Shown {
                        lab,
                        image,
                        texture,
                    });
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.job = None,
            }
        }
        let current = self.shown.as_ref().is_some_and(|s| s.lab == self.lab);
        let sharp = self
            .shown
            .as_ref()
            .is_some_and(|s| s.image.size >= self.size.max(PREVIEW));
        if (!current || !sharp) && self.job.is_none() {
            // New settings show quickly, then sharpen once they stay put.
            let size = if current { self.size } else { PREVIEW };
            let lab = self.lab.clone();
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            let job = lab.clone();
            std::thread::spawn(move || {
                // The surroundings picture loads here, off the interface.
                let picture = job.picture.as_ref().and_then(pictures::load);
                let _ = tx.send(lab::render_with(&job, size, picture.as_deref()));
                ctx.request_repaint();
            });
            self.job = Some((lab, rx));
        }
    }
}

pub fn ui(ui: &mut egui::Ui, s: &mut Session, state: &mut LabState) {
    use symphony_ui::adaptive::Fit;
    if !state.seeded {
        let [r, g, b, _] = s.doc.swatch_rgba(s.swatch);
        state.lab.object = [r, g, b];
        state.seeded = true;
    }
    state.update(ui.ctx());
    egui::Frame::new()
        .inner_margin(egui::Margin::same(INSET))
        .show(ui, |ui| {
            let fit = Fit::of(ui);
            // Breakpoints that hold near their edge, and a cross-fade
            // when the arrangement changes.
            let past = |what: &str, value: f32, at: f32| {
                symphony_ui::adaptive::past(
                    ui.ctx(),
                    ui.make_persistent_id(("lab", what)),
                    value,
                    at,
                )
            };
            let beside = fit == Fit::Wide
                || (past("beside", ui.available_width(), 435.)
                    && !past("tall", ui.available_height(), 310.));
            let three = past("three", ui.available_width(), 1000.0);
            // The layout's name: the picture glides between its places
            // and the settings cross-fade, only when it changes.
            let mode = u64::from(beside) * 4 + u64::from(three) * 2 + u64::from(fit == Fit::Wide);
            state.mode = mode;
            let fade = ui.make_persistent_id("lab-layout");
            if beside {
                // The picture beside everything else; very wide, the
                // settings get a column of their own. The column's width
                // moves on a spring when it changes.
                let side_width = if three {
                    640.0
                } else if fit == Fit::Wide {
                    340.
                } else {
                    270.
                };
                let side_width = symphony_ui::adaptive::morph_value(
                    ui.ctx(),
                    ui.make_persistent_id("lab-side-width"),
                    side_width,
                    mode,
                );
                ui.horizontal_top(|ui| {
                    let side = (ui.available_width() - side_width)
                        .min(ui.available_height())
                        .max(48.0);
                    picture(ui, state, side);
                    // What was picked comes first: it's what the Lab is for.
                    symphony_ui::adaptive::fade_on_change(ui, fade, mode);
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("lab-side")
                            .show(ui, |ui| {
                                if three {
                                    ui.horizontal_top(|ui| {
                                        ui.vertical(|ui| {
                                            ui.set_width(300.0);
                                            picked(ui, s, state);
                                            goes_with(ui, s, state, 300.0);
                                        });
                                        ui.vertical(|ui| {
                                            ui.set_width(300.0);
                                            controls(ui, s, state, true);
                                        });
                                    });
                                } else {
                                    picked(ui, s, state);
                                    goes_with(ui, s, state, ui.available_width().min(320.));
                                    ui.separator();
                                    controls(ui, s, state, true);
                                }
                            })
                    });
                });
            } else {
                let limit = (ui.available_height() - 32.).clamp(96., 420.);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let side = ui.available_width().min(limit);
                    ui.vertical_centered(|ui| picture(ui, state, side));
                    symphony_ui::adaptive::fade_on_change(ui, fade, mode);
                    picked(ui, s, state);
                    let width = ui.available_width().min(420.0);
                    goes_with(ui, s, state, width);
                    // Narrow, the lights fold away: picking is what's
                    // used most.
                    controls(ui, s, state, fit != Fit::Compact);
                });
            }
        });
}

/// Colours that go with the object's colour: click one to light it
/// instead, or add a set to the palette.
fn goes_with(ui: &mut egui::Ui, s: &mut Session, state: &mut LabState, width: f32) {
    egui::Frame::new()
        .inner_margin(egui::Margin::same(theme::CARD_PAD - INSET))
        .show(ui, |ui| {
            heading(ui, "Goes with");
            let base = state.lab.object;
            match picker::suggestion_rows(ui, base, width - 16.0, None, "Light this colour") {
                Some(picker::Suggested::Use(c)) => state.use_colour(c),
                Some(picker::Suggested::Add(name, colours)) => s.add_colours(
                    &format!("Add {name} colours"),
                    colours
                        .into_iter()
                        .map(|c| (hex(c), [c[0], c[1], c[2], 255]))
                        .collect(),
                ),
                None => {}
            }
        });
}

/// The render. Click or drag on it to pick a colour.
fn picture(ui: &mut egui::Ui, state: &mut LabState, side: f32) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), Sense::click_and_drag());
    let radius = theme::inside(theme::GLASS_RADIUS, INSET as u8);
    let Some(shown) = &state.shown else {
        ui.painter()
            .rect_filled(rect, radius, ui.visuals().extreme_bg_color);
        ui.put(rect, egui::Spinner::new());
        return;
    };
    // Drawn where it's gliding to when the layout changes (input uses
    // its final place).
    let drawn = symphony_ui::adaptive::morph_rect(
        ui.ctx(),
        egui::Id::unique("colour-lab-picture"),
        rect,
        state.mode,
    );
    egui::Image::new((shown.texture.id(), drawn.size()))
        .corner_radius(radius)
        .paint_at(ui, drawn);
    state.size = render_size(side, ui.ctx().pixels_per_point());
    let to_spot = |pos: Pos2| -> [f32; 2] {
        let spot = (pos - rect.min) / rect.size();
        [spot.x.clamp(0.0, 1.0), spot.y.clamp(0.0, 1.0)]
    };
    if response.clicked() || response.dragged() {
        if let Some(pos) = response.interact_pointer_pos() {
            state.picked = Some(to_spot(pos));
        }
    }
    let response = response.on_hover_text("Click to pick a colour and see how to paint it");
    if let Some(pos) = response.hover_pos() {
        // A crosshair marks the exact spot; the colour under it shows in
        // a chip beside it, clear of the pointer.
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if let Some((c, _)) = colour_at(&shown.image, to_spot(pos)) {
            let at = pos + egui::vec2(20.0, -20.0);
            ui.painter()
                .circle_filled(at, 10.0, Color32::from_rgb(c[0], c[1], c[2]));
            ui.painter()
                .circle_stroke(at, 10.0, Stroke::new(3.0, Color32::from_black_alpha(140)));
            ui.painter()
                .circle_stroke(at, 10.0, Stroke::new(1.5, Color32::WHITE));
        }
    }
    if let Some([x, y]) = state.picked {
        let at = rect.min + egui::vec2(x, y) * rect.size();
        ui.painter()
            .circle_stroke(at, 6.0, Stroke::new(3.0, Color32::BLACK));
        ui.painter()
            .circle_stroke(at, 6.0, Stroke::new(1.5, Color32::WHITE));
    }
}

/// The render's colour at a spot (0 to 1 across and down).
fn colour_at(image: &lab::Image, [x, y]: [f32; 2]) -> Option<([u8; 3], Surface)> {
    let last = image.size.saturating_sub(1) as f32;
    let px = |v: f32| (v * image.size as f32).clamp(0.0, last) as u32;
    image.at(px(x), px(y))
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn chip(ui: &mut egui::Ui, rgb: [u8; 3], size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    let [r, g, b] = rgb;
    picker::paint_chip(ui, rect, [r, g, b, 255], picker::CHIP_RADIUS);
    response
}

/// The picked colour: add it as a flat colour, or see how to paint it
/// over the base colour with each blend mode.
fn picked(ui: &mut egui::Ui, s: &mut Session, state: &mut LabState) {
    egui::Frame::new()
        .inner_margin(egui::Margin::same(theme::CARD_PAD - INSET))
        .show(ui, |ui| picked_body(ui, s, state));
}

fn picked_body(ui: &mut egui::Ui, s: &mut Session, state: &mut LabState) {
    let Some(shown) = &state.shown else { return };
    let Some((colour, surface)) = state.picked.and_then(|p| colour_at(&shown.image, p)) else {
        ui.weak("Click the picture to pick a colour. You can add it to the palette, or see how to paint it over the base colour with a blend mode.");
        return;
    };
    let (base, base_name) = match surface {
        Surface::Object => (shown.lab.object, "the object's colour"),
        Surface::Floor => (shown.lab.floor, "the floor's colour"),
    };
    ui.horizontal(|ui| {
        chip(ui, colour, 32.0);
        ui.vertical(|ui| {
            ui.strong(hex(colour));
            if ui
                .button("Add to palette")
                .on_hover_text("Add this colour as a flat swatch and make it current")
                .clicked()
            {
                s.add_colour(
                    "Add Lab colour",
                    hex(colour),
                    [colour[0], colour[1], colour[2], 255],
                );
            }
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Or paint it over");
        chip(ui, base, 16.0);
        ui.label(base_name);
    });
    let mut percent = state.opacity.unwrap_or(1.0) * 100.0;
    if form::slider_row(
        ui,
        "Opacity",
        None,
        egui::Slider::new(&mut percent, 1.0..=100.0)
            .step_by(1.0)
            .fixed_decimals(0)
            .suffix("%"),
    )
    .changed()
    {
        state.opacity = Some(percent / 100.0);
    }
    let opacity = percent / 100.0;
    let mut cannot = Vec::new();
    egui::Grid::new("lab-recipes")
        .num_columns(4)
        .spacing(egui::vec2(8.0, 4.0))
        .show(ui, |ui| {
            for mode in RECIPE_MODES {
                let r = lab::recipe(mode, base, colour, opacity);
                if !r.exact {
                    match lab::lowest_opacity(mode, base, colour) {
                        Some(p) => cannot.push(format!("{} needs at least {p}%", mode.title())),
                        None => cannot.push(format!("{} can't", mode.title())),
                    }
                    continue;
                }
                ui.label(mode.title());
                chip(ui, r.colour, 16.0).on_hover_text(hex(r.colour));
                ui.monospace(hex(r.colour));
                if ui
                    .small_button("Add")
                    .on_hover_text(format!(
                        "Add {} to the palette, to paint in a {} layer at {percent:.0}%",
                        hex(r.colour),
                        mode.title()
                    ))
                    .clicked()
                {
                    s.add_colour(
                        "Add Lab colour",
                        format!("{} {}", mode.title(), hex(r.colour)),
                        [r.colour[0], r.colour[1], r.colour[2], 255],
                    );
                }
                ui.end_row();
            }
        });
    if !cannot.is_empty() {
        ui.add_space(4.0);
        ui.weak(format!("At {percent:.0}%: {}.", cannot.join(", ")));
    }
}

/// Where a light comes from, seen from above: the viewer is at the
/// bottom, the centre is straight overhead. Drag the dot.
fn direction_dial(ui: &mut egui::Ui, light: &mut Light) {
    let size = 64.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Light direction"));
    let centre = rect.center();
    let reach = size / 2.0 - 6.0;
    let p = ui.painter();
    p.circle_stroke(
        centre,
        reach,
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
    // The object, and a tick where the viewer stands.
    p.circle_filled(centre, 5.0, ui.visuals().widgets.inactive.bg_fill);
    p.line_segment(
        [
            centre + egui::vec2(0.0, reach - 3.0),
            centre + egui::vec2(0.0, reach + 3.0),
        ],
        Stroke::new(1.5, ui.visuals().weak_text_color()),
    );
    if response.clicked() || response.dragged() {
        if let Some(pos) = response.interact_pointer_pos() {
            let v = (pos - centre) / reach;
            let distance = v.length().min(1.0);
            light.height = (1.0 - distance) * 90.0;
            if distance > 0.02 {
                light.around = v.x.atan2(v.y).to_degrees();
            }
        }
    }
    let distance = reach * (1.0 - light.height / 90.0);
    let (sa, ca) = light.around.to_radians().sin_cos();
    let dot = centre + egui::vec2(sa, ca) * distance;
    let [r, g, b] = light.colour;
    p.circle_filled(dot, 6.0, Color32::from_rgb(r, g, b));
    p.circle_stroke(dot, 6.0, Stroke::new(1.5, Color32::BLACK));
    response.on_hover_text(
        "Where the light comes from, seen from above. You stand at the bottom; the middle is \
         straight overhead, the top edge is behind the object.",
    );
}

fn light_controls(ui: &mut egui::Ui, light: &mut Light) {
    ui.horizontal(|ui| {
        direction_dial(ui, light);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                picker::rgb(ui, &mut light.colour).on_hover_text("Light colour");
                ui.weak("Colour");
            });
            ui.spacing_mut().slider_width = 110.0;
            form::slider_row(
                ui,
                "Strength",
                None,
                egui::Slider::new(&mut light.strength, 0.0..=2.0),
            );
            form::slider_row(
                ui,
                "Height",
                None,
                egui::Slider::new(&mut light.height, 0.0..=90.0)
                    .step_by(1.0)
                    .suffix("°"),
            );
        });
    });
}

/// The shape to light: a short menu (six shapes are too many for a
/// switch).
pub fn shape_menu(ui: &mut egui::Ui, id: &str, shape: &mut Shape) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(shape.title())
        .show_ui(ui, |ui| {
            for s in Shape::ALL {
                ui.selectable_value(shape, s, s.title());
            }
        })
        .response
        // Screen readers announce it as "Shape".
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Shape"));
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(text)
            .font(theme::body())
            .color(theme::TEXT_PRIMARY),
    );
}

/// What a reflective object mirrors: the Lab's own sky and floor, or a
/// picture all around it (built in, or the artist's own).
fn surroundings(ui: &mut egui::Ui, lab: &mut Lab, last: &mut Option<lab::Picture>) {
    use lab::Picture;
    let mut on = lab.picture.is_some();
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Reflects")
                .font(theme::dense())
                .color(theme::TEXT_SECONDARY),
        );
        if widgets::segmented(
            ui,
            "lab-reflects",
            &mut on,
            &[(false, "Scene"), (true, "Picture")],
            false,
        ) {
            lab.picture = on.then(|| last.clone().unwrap_or(Picture::Studio));
        }
    })
    .response
    .on_hover_text(
        "Scene mirrors the Lab's own sky and floor. Picture surrounds the object with a \
         360° photo, as a real chrome object would mirror a room or a landscape.",
    );
    let Some(current) = lab.picture.clone() else {
        return;
    };
    *last = Some(current.clone());
    let mut chosen = current.clone();
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("lab-picture")
            .selected_text(current.title())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut chosen, Picture::Studio, "Studio")
                    .on_hover_text("A photo studio with softboxes");
                ui.selectable_value(&mut chosen, Picture::Outdoors, "Outdoors")
                    .on_hover_text("A field under an open sky");
                if let Picture::File(_) = &current {
                    ui.selectable_value(&mut chosen, current.clone(), current.title());
                }
                ui.separator();
                if ui
                    .button("Choose a picture…")
                    .on_hover_text(
                        "A 360° picture (2:1) wraps all the way round. HDR and EXR files \
                         keep bright lights bright; any photo works, wrapped round.",
                    )
                    .clicked()
                {
                    let dialog = rfd::FileDialog::new()
                        .set_title("Choose a picture to reflect")
                        .add_filter("Pictures", pictures::EXTENSIONS);
                    if let Some(path) = dialog.pick_file() {
                        chosen = Picture::File(path.to_string_lossy().into_owned());
                    }
                    ui.close();
                }
            })
            .response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Picture"));
    });
    if chosen != current {
        lab.picture = Some(chosen.clone());
        *last = Some(chosen);
    }
    form::slider_row(
        ui,
        "Turn",
        None,
        egui::Slider::new(&mut lab.picture_turn, -180.0..=180.0)
            .step_by(1.0)
            .suffix("°"),
    )
    .on_hover_text("Turn the picture around the object, to move its lights and horizon");
    if let Some(problem) = lab.picture.as_ref().and_then(pictures::problem) {
        ui.colored_label(
            theme::STATE_DANGER,
            format!("Couldn't use that picture ({problem}), so the scene shows instead."),
        );
    }
}

fn controls(ui: &mut egui::Ui, s: &mut Session, state: &mut LabState, open: bool) {
    use symphony_ui::adaptive::section;
    egui::Frame::new()
        .inner_margin(egui::Margin::same(theme::CARD_PAD - INSET))
        .show(ui, |ui| {
            let LabState {
                lab, last_picture, ..
            } = state;
            ui.horizontal(|ui| {
                shape_menu(ui, "lab-shape", &mut lab.shape);
                let mut cel = lab.bands >= 2;
                if widgets::segmented(
                    ui,
                    "lab-shading",
                    &mut cel,
                    &[(false, "Smooth"), (true, "Cel")],
                    false,
                ) {
                    lab.bands = if cel { 2 } else { 0 };
                }
            });
            if lab.bands >= 2 {
                let mut tones = lab.bands;
                form::slider_row(ui, "Tones", None, egui::Slider::new(&mut tones, 2..=5));
                lab.bands = tones;
            }

            section(ui, "lab-object", "Object", open, |ui| {
                ui.horizontal(|ui| {
                    picker::rgb(ui, &mut lab.object).on_hover_text("The flat base colour");
                    if ui
                        .button("Use current colour")
                        .on_hover_text("The colour selected in the Colour view")
                        .clicked()
                    {
                        let [r, g, b, _] = s.doc.swatch_rgba(s.swatch);
                        lab.object = [r, g, b];
                    }
                });
                form::slider_row(
                    ui,
                    "Highlight",
                    None,
                    egui::Slider::new(&mut lab.highlight, 0.0..=1.0),
                );
                form::slider_row(
                    ui,
                    "Gloss",
                    None,
                    egui::Slider::new(&mut lab.gloss, 0.0..=1.0),
                );
                // Named at its ends, since 0 and 100 are the finishes people
                // know: matte paint and chrome.
                let mut percent = lab.reflection * 100.0;
                if form::slider_row(
                    ui,
                    "Reflection",
                    None,
                    egui::Slider::new(&mut percent, 0.0..=100.0)
                        .step_by(1.0)
                        .custom_formatter(|v, _| match v.round() as i32 {
                            0 => "Matte".to_owned(),
                            100 => "Chrome".to_owned(),
                            n => format!("{n}%"),
                        })
                        .custom_parser(|text| {
                            let t = text.trim().to_lowercase();
                            match t.as_str() {
                                "matte" => Some(0.0),
                                "chrome" => Some(100.0),
                                _ => t.trim_end_matches('%').trim().parse().ok(),
                            }
                        }),
                )
                .on_hover_text(
                    "How much the object mirrors what's around it: matte paint only \
                     catches the light; chrome reflects the sky, the floor and the \
                     lights, in its own colour (grey for chrome, yellow for gold)",
                )
                .changed()
                {
                    lab.reflection = (percent / 100.0).clamp(0.0, 1.0);
                }
                if lab.reflection > 0.0 {
                    surroundings(ui, lab, last_picture);
                }
            });

            section(ui, "lab-lights", "Lights", open, |ui| {
                light_controls(ui, &mut lab.key);
                ui.add_space(8.0);
                ui.checkbox(&mut lab.second.on, "Second light")
                    .on_hover_text(
                        "A rim or fill light, often a cool colour against a warm main light",
                    );
                if lab.second.on {
                    light_controls(ui, &mut lab.second);
                }
            });

            section(ui, "lab-surroundings", "Surroundings", open, |ui| {
                ui.horizontal(|ui| {
                    picker::rgb(ui, &mut lab.ambient)
                        .on_hover_text("Sky colour: light from all around");
                    ui.spacing_mut().slider_width = 110.0;
                    form::slider_row(
                        ui,
                        "Sky light",
                        None,
                        egui::Slider::new(&mut lab.ambient_strength, 0.0..=1.0),
                    );
                });
                ui.horizontal(|ui| {
                    picker::rgb(ui, &mut lab.floor).on_hover_text("Floor colour");
                    ui.spacing_mut().slider_width = 110.0;
                    form::slider_row(
                        ui,
                        "Bounce",
                        None,
                        egui::Slider::new(&mut lab.bounce, 0.0..=1.0),
                    )
                    .on_hover_text("Light the floor throws back up onto the object");
                });
                ui.checkbox(&mut lab.shadows, "Cast shadows");
            });
            ui.add_space(8.0);
            if ui.button("Reset lights").clicked() {
                // The object stays as it is: only the lighting resets.
                *lab = Lab {
                    object: lab.object,
                    shape: lab.shape,
                    highlight: lab.highlight,
                    gloss: lab.gloss,
                    reflection: lab.reflection,
                    ..Lab::default()
                };
            }
        });
}

/// Surroundings pictures for reflective objects: the two built in
/// (`assets/environments`, CC0 photos from Poly Haven) and the artist's
/// own. Loaded on the render thread and kept, so each is read once.
pub mod pictures {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};

    use symphony_core::lab::{EnvMap, Picture};

    const STUDIO: &[u8] = include_bytes!("../../assets/environments/studio.hdr");
    const OUTDOORS: &[u8] = include_bytes!("../../assets/environments/outdoors.hdr");
    /// Bigger pictures are shrunk to this wide: reflections on the Lab's
    /// small render don't need more, and it keeps memory small.
    const MOST: u32 = 1024;

    type Loaded = Result<Arc<EnvMap>, String>;

    fn cache() -> &'static Mutex<HashMap<Picture, Loaded>> {
        static CACHE: OnceLock<Mutex<HashMap<Picture, Loaded>>> = OnceLock::new();
        CACHE.get_or_init(Default::default)
    }

    /// The picture, loading it the first time (slow: call off the
    /// interface). None when it can't be read; `problem` says why.
    pub fn load(picture: &Picture) -> Option<Arc<EnvMap>> {
        if let Some(done) = cache().lock().ok()?.get(picture) {
            return done.clone().ok();
        }
        let loaded = decode(picture);
        let result = loaded.clone().ok();
        if let Ok(mut c) = cache().lock() {
            c.insert(picture.clone(), loaded);
        }
        result
    }

    /// Why a picture couldn't be used, once it has been tried.
    pub fn problem(picture: &Picture) -> Option<String> {
        cache().lock().ok()?.get(picture)?.clone().err()
    }

    fn decode(picture: &Picture) -> Loaded {
        let image = match picture {
            Picture::Studio => image::load_from_memory(STUDIO),
            Picture::Outdoors => image::load_from_memory(OUTDOORS),
            Picture::File(path) => image::open(path),
        }
        .map_err(|e| e.to_string())?;
        let image = if image.width() > MOST {
            image.thumbnail(MOST, MOST)
        } else {
            image
        };
        // HDR and EXR files are already linear light; other pictures are
        // sRGB, which `to_rgb32f` only scales to 0..1.
        let linear = matches!(
            image,
            image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_)
        );
        let rgb = image.to_rgb32f();
        let (w, h) = (rgb.width() as usize, rgb.height() as usize);
        let pixels = rgb
            .pixels()
            .map(|p| {
                if linear {
                    p.0
                } else {
                    p.0.map(|c| symphony_core::colour::to_linear((c * 255.0).round() as u8))
                }
            })
            .collect();
        EnvMap::new(w, h, pixels)
            .map(Arc::new)
            .ok_or_else(|| "The picture is empty".to_owned())
    }

    /// The file types a surroundings picture can be.
    pub const EXTENSIONS: &[&str] = &["hdr", "exr", "png", "jpg", "jpeg", "webp", "tif", "tiff"];

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_built_in_pictures_load() {
            for p in [Picture::Studio, Picture::Outdoors] {
                let map = load(&p).expect("built-in picture");
                let c = map.sample([0.0, 1.0, 0.0], 0.0);
                assert!(c.iter().all(|v| v.is_finite()));
            }
        }

        #[test]
        fn a_missing_file_says_why() {
            let p = Picture::File("/nonexistent/symphony-test.hdr".to_owned());
            assert!(load(&p).is_none());
            assert!(problem(&p).is_some());
        }
    }
}
