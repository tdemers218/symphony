//! The colour editor: four picker layouts (Wheel, Square, Value,
//! Perceptual), then sections for exact numbers, colours that go with it,
//! its shades in the Colour Lab, a blend preview and (for swatches) its
//! dynamic colour. It lays itself out for the room it has.
use eframe::egui::{self, Color32, Pos2, Sense, Stroke};
use egui::ecolor::Hsva;
use symphony_core::id::Id;
use symphony_ui::theme;

/// A swatch chip: a rounded square. Whatever frames it (a row highlight,
/// the selection ring) takes `theme::around(radius, inset)`, so the curves
/// share a centre (DESIGN D6.3).
pub const CHIP: f32 = 20.0;
pub const CHIP_RADIUS: u8 = theme::RADIUS_CONTROL;

pub fn swatch(ui: &mut egui::Ui, rgba: &mut [u8; 4]) -> egui::Response {
    picker(ui, rgba, true)
}

pub fn rgb(ui: &mut egui::Ui, rgb: &mut [u8; 3]) -> egui::Response {
    let [r, g, b] = *rgb;
    let mut rgba = [r, g, b, 255];
    let response = picker(ui, &mut rgba, false);
    *rgb = [rgba[0], rgba[1], rgba[2]];
    response
}

/// The checkerboard a see-through colour is shown over, one 2×2 texture
/// repeated, so its cells follow the chip's rounded corners.
fn checker(ctx: &egui::Context) -> egui::TextureId {
    let id = egui::Id::unique("swatch-checker");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t.id();
    }
    let (light, dark) = (Color32::from_gray(200), Color32::from_gray(120));
    let image = egui::ColorImage::new([2, 2], vec![light, dark, dark, light]);
    let texture = ctx.load_texture(
        "swatch-checker",
        image,
        egui::TextureOptions::NEAREST_REPEAT,
    );
    let tid = texture.id();
    ctx.data_mut(|d| d.insert_temp(id, texture));
    tid
}

/// Paint a swatch: the colour at its own opacity, over a checkerboard when
/// it's see-through, with a thin rim so very dark or very light colours
/// never vanish into the panel.
pub fn paint_chip(ui: &egui::Ui, rect: egui::Rect, rgba: [u8; 4], radius: u8) {
    let [r, g, b, a] = rgba;
    let painter = ui.painter();
    if a < 255 {
        const CELL: f32 = 4.0;
        let uv = egui::Rect::from_min_size(Pos2::ZERO, rect.size() / (2.0 * CELL));
        painter.add(
            egui::epaint::RectShape::filled(rect, radius, Color32::WHITE)
                .with_texture(checker(ui.ctx()), uv),
        );
    }
    painter.rect_filled(rect, radius, Color32::from_rgba_unmultiplied(r, g, b, a));
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, Color32::from_white_alpha(46)),
        egui::StrokeKind::Inside,
    );
}

/// A swatch's chip. A dynamic colour shows it: the chip's lower right half
/// holds three of the colours its dynamics make, blended, so it reads as
/// "changes" at a glance without a label.
pub fn paint_swatch_chip(
    ui: &egui::Ui,
    rect: egui::Rect,
    sw: &symphony_core::palette::Swatch,
    radius: u8,
) {
    use symphony_core::dynamics::{colour_at, seed, Sample};
    paint_chip(ui, rect, sw.rgba(), radius);
    let Some(d) = sw.dynamics.as_deref().filter(|d| d.is_active()) else {
        return;
    };
    let base = sw.rgba();
    let variant = |k: u64| {
        let sample = Sample {
            pressure: [0.2, 1.0, 0.6][k as usize],
            distance: 180.0 * k as f32,
            along: [0.0, 1.0, 0.5][k as usize],
            position: [[-300.0, -300.0], [300.0, 300.0], [300.0, -300.0]][k as usize],
            direction: 60.0 * k as f32,
            tilt: 0.5 * k as f32,
            frame: 3 * k as u32,
            rotation: 120.0 * k as f32,
            dab: 0,
        };
        let [r, g, b, a] = colour_at(base, d, &sample, seed(Id(k + 1), sw.id, d.seed_offset));
        Color32::from_rgba_unmultiplied(r, g, b, a)
    };
    // Kept inside the rounded corner.
    let inset = f32::from(radius) * 0.3;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.right_top() + egui::vec2(-inset, inset), variant(0));
    mesh.colored_vertex(rect.right_bottom() - egui::vec2(inset, inset), variant(1));
    mesh.colored_vertex(rect.left_bottom() + egui::vec2(inset, -inset), variant(2));
    mesh.add_triangle(0, 1, 2);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// The ring around the selected swatch, `gap` outside its edge.
pub fn paint_ring(ui: &egui::Ui, rect: egui::Rect, radius: u8, gap: u8) {
    ui.painter().rect_stroke(
        rect.expand(f32::from(gap)),
        theme::around(radius, gap),
        Stroke::new(1.5, ui.visuals().selection.stroke.color),
        egui::StrokeKind::Outside,
    );
}

pub fn opacity_tip(a: u8) -> String {
    format!("{}% opacity", (u16::from(a) * 100 + 127) / 255)
}

fn picker(ui: &mut egui::Ui, rgba: &mut [u8; 4], edit_opacity: bool) -> egui::Response {
    let (rect, chip) = ui.allocate_exact_size(egui::vec2(CHIP, CHIP), Sense::click());
    paint_chip(ui, rect, *rgba, CHIP_RADIUS);
    let mut chip = chip.on_hover_text(format!("Edit colour · {}", opacity_tip(rgba[3])));
    let toggle = chip.clicked().then_some(egui::SetOpenCommand::Toggle);
    editor(&mut chip, rgba, edit_opacity, toggle);
    chip
}

/// The editor's layouts. Wheel (a hue ring around a saturation/brightness
/// square, as in Clip Studio, Krita and SAI) is the default; Square is the
/// Photoshop layout (a big square with a hue bar); Value shows every colour
/// of one lightness, in whatever shape they make, with a lightness bar
/// under it; Perceptual picks lightness and chroma at one OKLCH hue. The
/// numbers are what's remembered (4 was the Lab layout, which is now a
/// section under every layout, and reads as Wheel).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Wheel = 0,
    Square = 1,
    Perceptual = 2,
    Value = 3,
}

impl Layout {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Layout::Square,
            2 => Layout::Perceptual,
            3 => Layout::Value,
            _ => Layout::Wheel,
        }
    }
}

/// The remembered layout (kept between sessions).
pub fn layout_id() -> egui::Id {
    egui::Id::unique("colour-editor-layout-v2")
}

/// The colour editor popup under `chip`; `open` opens, closes or toggles
/// it (`None` leaves it as it is). Marks `chip` changed when the colour
/// changes.
pub fn editor(
    chip: &mut egui::Response,
    rgba: &mut [u8; 4],
    edit_opacity: bool,
    open: Option<egui::SetOpenCommand>,
) {
    editor_with(chip, rgba, edit_opacity, open, None);
}

/// `editor`, for a swatch: with its dynamic colour among the sections.
/// Returns true when the dynamics changed.
pub fn editor_with(
    chip: &mut egui::Response,
    rgba: &mut [u8; 4],
    edit_opacity: bool,
    open: Option<egui::SetOpenCommand>,
    dynamics: Option<&mut Option<Box<symphony_core::dynamics::Dynamics>>>,
) -> bool {
    let mut dynamics_changed = false;
    let id = chip.id;
    let close = if dropper::active(&chip.ctx) {
        // Picking from the screen: that click mustn't close the editor.
        egui::PopupCloseBehavior::IgnoreClicks
    } else {
        egui::PopupCloseBehavior::CloseOnClickOutside
    };
    let shown = egui::Popup::menu(chip)
        .open_memory(open)
        .close_behavior(close)
        .show(|ui| {
            let edited = body(ui, id, rgba, edit_opacity, dynamics, PICKER);
            if edited.colour {
                chip.mark_changed();
            }
            dynamics_changed = edited.dynamics;
        });
    if shown.is_none() {
        closed(&chip.ctx, id, *rgba);
    }
    dynamics_changed
}

/// What an editor changed.
#[derive(Clone, Copy, Default)]
pub struct Edited {
    pub colour: bool,
    pub dynamics: bool,
}

/// The editor's contents, shared by swatch popups, the quick picker (Q)
/// and the Colour view, laid out for `width`: one column with its extras
/// folded when narrow, or the picker beside its extras when there's room
/// (`symphony_ui::adaptive`).
pub fn body(
    ui: &mut egui::Ui,
    id: egui::Id,
    rgba: &mut [u8; 4],
    edit_opacity: bool,
    dynamics: Option<&mut Option<Box<symphony_core::dynamics::Dynamics>>>,
    width: f32,
) -> Edited {
    use symphony_ui::adaptive::{self, Fit};
    let fit = Fit::of_width(width);
    let wide = fit == Fit::Wide;
    // The picker grows with the room, up to where it stops helping.
    let picker = if wide {
        (width * 0.5).clamp(PICKER, 320.0)
    } else {
        width.clamp(PICKER, 320.0)
    };
    ui.set_width(width);
    // The colour when the editor opened, to compare and go back to.
    let before = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id.with("before"), || *rgba));
    let mut next = *rgba;
    if let Some([r, g, b]) = dropper::take(ui.ctx(), id) {
        next = [r, g, b, next[3]];
    }
    let mut dynamics_changed = false;
    adaptive::columns(
        ui,
        wide,
        picker,
        &mut next,
        |ui, next| essentials(ui, id, next, before, edit_opacity, picker),
        |ui, next| {
            // Extras start open only where there's room for them.
            let open = fit != Fit::Compact;
            let w = ui.available_width().min(width);
            adaptive::section(ui, "colour-numbers", "Numbers", open, |ui| {
                channel_sliders(ui, id, next, w);
            });
            adaptive::section(ui, "colour-goes-with", "Goes with", open, |ui| {
                goes_with(ui, id, next, w);
            });
            adaptive::section(ui, "colour-lab", "Colour Lab", open, |ui| {
                lab_shade(ui, id, next, w.min(320.0));
            });
            adaptive::section(
                ui,
                "colour-blend",
                "Preview with a blend mode",
                false,
                |ui| {
                    composite_preview(ui, *next);
                },
            );
            if let Some(d) = dynamics {
                dynamics_changed = super::dynamics_editor::section(ui, id, *next, d);
            }
        },
    );
    let colour = next != *rgba;
    *rgba = next;
    Edited {
        colour,
        dynamics: dynamics_changed,
    }
}

/// What every editor shows: the layout switch, the picker, the new and old
/// colour with its hex, opacity, and the recent colours.
fn essentials(
    ui: &mut egui::Ui,
    id: egui::Id,
    next: &mut [u8; 4],
    before: [u8; 4],
    edit_opacity: bool,
    width: f32,
) {
    let layout_id = layout_id();
    let mut layout =
        Layout::from_u8(ui.data_mut(|d| *d.get_persisted_mut_or_default::<u8>(layout_id)));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (value, name, tip) in [
            (
                Layout::Wheel,
                "Wheel",
                "A hue ring around a saturation and brightness square",
            ),
            (
                Layout::Square,
                "Square",
                "A large saturation and brightness square with a hue bar",
            ),
            (
                Layout::Value,
                "Value",
                "Every colour of one lightness, with a lightness bar under it",
            ),
            (
                Layout::Perceptual,
                "Perceptual",
                "Lightness and chroma at one hue, in OKLCH: making a colour darker keeps \
                 its hue",
            ),
        ] {
            ui.selectable_value(
                &mut layout,
                value,
                egui::RichText::new(name).font(theme::dense()),
            )
            .on_hover_text(tip);
        }
    });
    ui.data_mut(|d| d.insert_persisted(layout_id, layout as u8));
    match layout {
        Layout::Wheel => {
            let mut hsv = hsv_of(ui, id, *next);
            if wheel(ui, id, &mut hsv, width) {
                set_hsv(ui, id, next, hsv);
            }
        }
        Layout::Square => {
            let mut hsv = hsv_of(ui, id, *next);
            if square_and_bar(ui, id, &mut hsv, width) {
                set_hsv(ui, id, next, hsv);
            }
        }
        Layout::Value => {
            value_field(ui, id, next, width);
        }
        Layout::Perceptual => {
            perceptual(ui, id, next, width);
        }
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if new_and_current(ui, *next, before) {
            *next = before;
        }
        hex_field(ui, id, next);
        if symphony_ui::icons::button(
            ui,
            symphony_ui::icons::Icon::Dropper,
            dropper::waiting_for(ui.ctx()) == Some(id),
            true,
            "Pick a colour from anywhere in the window",
        )
        .clicked()
        {
            dropper::start(ui.ctx(), id);
        }
    });
    if edit_opacity {
        ui.spacing_mut().slider_width = width - 92.0;
        let shown = f32::from(next[3]) / 255.0 * 100.0;
        let mut opacity = shown;
        if symphony_ui::widgets::precise_slider(
            ui,
            egui::Slider::new(&mut opacity, 0.0..=100.0)
                .clamping(egui::SliderClamping::Edits)
                .fixed_decimals(0)
                .text("Opacity")
                .suffix("%"),
        )
        .changed()
            && (opacity - shown).abs() > 1e-3
        {
            next[3] = (opacity / 100.0 * 255.0).round() as u8;
        }
    }
    if let Some([r, g, b]) = recent(ui) {
        *next = [r, g, b, next[3]];
    }
}

/// The editor closed: forget where it started, and remember the colour
/// among the recent ones if it changed.
pub fn closed(ctx: &egui::Context, id: egui::Id, now: [u8; 4]) {
    let before = ctx.data_mut(|d| d.remove_temp::<[u8; 4]>(id.with("before")));
    if let Some(before) = before.filter(|b| b[..3] != now[..3]) {
        // Both, so the colour you left is one click away; the new one first.
        remember(ctx, [before[0], before[1], before[2]]);
        remember(ctx, [now[0], now[1], now[2]]);
    }
}

/// The width of the editor's contents.
const PICKER: f32 = 216.0;
/// How many recent colours the editor keeps.
const RECENT: usize = 12;

fn recent_id() -> egui::Id {
    egui::Id::unique("colour-recent")
}

fn remember(ctx: &egui::Context, rgb: [u8; 3]) {
    ctx.data_mut(|d| {
        let list = d.get_persisted_mut_or_default::<Vec<[u8; 3]>>(recent_id());
        list.retain(|c| *c != rgb);
        list.insert(0, rgb);
        list.truncate(RECENT);
    });
}

/// The recent colours as a row of chips; returns the one clicked.
fn recent(ui: &mut egui::Ui) -> Option<[u8; 3]> {
    let list = ui.data_mut(|d| d.get_persisted::<Vec<[u8; 3]>>(recent_id()))?;
    if list.is_empty() {
        return None;
    }
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
        for c in list {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(15.0, 15.0), Sense::click());
            paint_chip(ui, rect, [c[0], c[1], c[2], 255], CHIP_RADIUS / 2);
            if response.on_hover_text("A recent colour").clicked() {
                picked = Some(c);
            }
        }
    });
    picked
}

/// HSV for `rgba`, keeping the hue (and saturation) the artist set when
/// the colour is grey or black and so has none of its own.
fn hsv_of(ui: &egui::Ui, id: egui::Id, rgba: [u8; 4]) -> Hsva {
    let kept = ui
        .data(|d| d.get_temp::<[f32; 3]>(id.with("hsv")))
        .filter(|[h, s, v]| Hsva::new(*h, *s, *v, 1.0).to_srgba_unmultiplied()[..3] == rgba[..3]);
    match kept {
        Some([h, s, v]) => Hsva::new(h, s, v, f32::from(rgba[3]) / 255.0),
        None => Hsva::from_srgba_unmultiplied(rgba),
    }
}

fn set_hsv(ui: &egui::Ui, id: egui::Id, rgba: &mut [u8; 4], hsv: Hsva) {
    ui.data_mut(|d| d.insert_temp(id.with("hsv"), [hsv.h, hsv.s, hsv.v]));
    let [r, g, b, _] = Hsva::new(hsv.h, hsv.s, hsv.v, 1.0).to_srgba_unmultiplied();
    *rgba = [r, g, b, rgba[3]];
}

/// The saturation (right) by brightness (up) square at a hue, as a mesh.
fn paint_sv(painter: &egui::Painter, rect: egui::Rect, hue: f32) {
    const ROWS: u32 = 24;
    let mut mesh = egui::Mesh::default();
    for row in 0..=ROWS {
        let y = row as f32 / ROWS as f32;
        for x in [0.0, 1.0] {
            mesh.colored_vertex(
                Pos2::new(
                    rect.left() + x * rect.width(),
                    rect.top() + y * rect.height(),
                ),
                Color32::from(Hsva::new(hue, x, 1.0 - y, 1.0)),
            );
        }
        if row > 0 {
            let i = 2 * row;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i, i - 1, i + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Smooth a custom mesh's edge: egui smooths the edges of its own shapes
/// but not of meshes, which left the Wheel's ring and the Value and
/// Perceptual shapes with stair-stepped edges. This adds a band one
/// physical pixel (`aa`) wide just outside the edge through `points`,
/// fading from each point's colour to clear. `away` points out of the
/// shape near a point, so the band goes on the outside.
fn feather(
    mesh: &mut egui::Mesh,
    points: &[(Pos2, Color32)],
    away: impl Fn(Pos2) -> egui::Vec2,
    closed: bool,
    aa: f32,
) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let first = mesh.vertices.len() as u32;
    for i in 0..n {
        let (p, colour) = points[i];
        let prev = if i > 0 {
            points[i - 1].0
        } else if closed {
            points[n - 1].0
        } else {
            p
        };
        let next = if i + 1 < n {
            points[i + 1].0
        } else if closed {
            points[0].0
        } else {
            p
        };
        let along = (next - prev).normalized();
        let mut normal = egui::vec2(along.y, -along.x);
        if normal.dot(away(p)) < 0.0 {
            normal = -normal;
        }
        mesh.colored_vertex(p, colour);
        mesh.colored_vertex(p + normal * aa, Color32::TRANSPARENT);
    }
    let segments = if closed { n } else { n - 1 };
    for i in 0..segments as u32 {
        let j = (i + 1) % n as u32;
        let (a, a_out, b, b_out) = (
            first + 2 * i,
            first + 2 * i + 1,
            first + 2 * j,
            first + 2 * j + 1,
        );
        mesh.add_triangle(a, a_out, b);
        mesh.add_triangle(b, a_out, b_out);
    }
}

fn marker(painter: &egui::Painter, at: Pos2, radius: f32) {
    painter.circle_stroke(at, radius, Stroke::new(3.0, Color32::BLACK));
    painter.circle_stroke(at, radius, Stroke::new(1.4, Color32::WHITE));
}

/// Drag inside the saturation/brightness square.
fn pick_sv(rect: egui::Rect, pos: Pos2, hsv: &mut Hsva) {
    hsv.s = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    hsv.v = 1.0 - ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
}

/// A hue ring around a saturation/brightness square. A drag that starts on
/// the ring turns the hue; one that starts in the square picks inside it.
fn wheel(ui: &mut egui::Ui, id: egui::Id, hsv: &mut Hsva, size: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click_and_drag());
    let centre = rect.center();
    let outer = size / 2.0 - 2.0;
    let inner = outer - 18.0;
    let half = (inner - 6.0) / std::f32::consts::SQRT_2;
    let square = egui::Rect::from_center_size(centre, egui::vec2(half * 2.0, half * 2.0));
    let painter = ui.painter_at(rect);
    // Ring, red at the top going clockwise.
    let mut mesh = egui::Mesh::default();
    const SEGMENTS: u32 = 96;
    let (mut inside, mut outside) = (Vec::new(), Vec::new());
    for i in 0..=SEGMENTS {
        let hue = i as f32 / SEGMENTS as f32;
        let (sin, cos) = (hue * std::f32::consts::TAU).sin_cos();
        let dir = egui::vec2(sin, -cos);
        let colour = Color32::from(Hsva::new(hue, 1.0, 1.0, 1.0));
        mesh.colored_vertex(centre + dir * inner, colour);
        mesh.colored_vertex(centre + dir * outer, colour);
        if i > 0 {
            let k = 2 * i;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k, k - 1, k + 1);
        }
        if i < SEGMENTS {
            inside.push((centre + dir * inner, colour));
            outside.push((centre + dir * outer, colour));
        }
    }
    let aa = 1.0 / ui.ctx().pixels_per_point();
    feather(&mut mesh, &outside, |p| p - centre, true, aa);
    feather(&mut mesh, &inside, |p| centre - p, true, aa);
    painter.add(egui::Shape::mesh(mesh));
    paint_sv(&painter, square, hsv.h);

    let target = id.with("wheel-target");
    let mut changed = false;
    if let Some(pos) = response.interact_pointer_pos() {
        if response.drag_started() || response.clicked() || response.is_pointer_button_down_on() {
            // Which part the press began on decides what the drag edits.
            let on_ring = ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with(target, || (pos - centre).length() > inner - 2.0)
            });
            if on_ring {
                let v = pos - centre;
                hsv.h = (v.x.atan2(-v.y) / std::f32::consts::TAU).rem_euclid(1.0);
            } else {
                pick_sv(square, pos, hsv);
            }
            changed = true;
        }
    }
    if !response.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<bool>(target));
    }
    let (sin, cos) = (hsv.h * std::f32::consts::TAU).sin_cos();
    marker(
        &painter,
        centre + egui::vec2(sin, -cos) * (inner + outer) / 2.0,
        6.0,
    );
    let at = Pos2::new(
        square.left() + hsv.s * square.width(),
        square.top() + (1.0 - hsv.v) * square.height(),
    );
    marker(&painter, at, 5.0);
    report_marker(ui, id, at);
    changed
}

/// The Photoshop layout: a large square and a vertical hue bar.
fn square_and_bar(ui: &mut egui::Ui, id: egui::Id, hsv: &mut Hsva, width: f32) -> bool {
    let bar_width = 18.0;
    let gap = 8.0;
    // The square stays square: as tall as it is wide.
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, width - bar_width - gap),
        Sense::click_and_drag(),
    );
    let square = egui::Rect::from_min_max(
        rect.min,
        Pos2::new(rect.right() - bar_width - gap, rect.bottom()),
    );
    let bar = egui::Rect::from_min_max(Pos2::new(rect.right() - bar_width, rect.top()), rect.max);
    let painter = ui.painter_at(rect);
    paint_sv(&painter, square, hsv.h);
    let mut mesh = egui::Mesh::default();
    const STEPS: u32 = 36;
    for i in 0..=STEPS {
        let hue = i as f32 / STEPS as f32;
        let y = bar.top() + hue * bar.height();
        let colour = Color32::from(Hsva::new(hue, 1.0, 1.0, 1.0));
        mesh.colored_vertex(Pos2::new(bar.left(), y), colour);
        mesh.colored_vertex(Pos2::new(bar.right(), y), colour);
        if i > 0 {
            let k = 2 * i;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k, k - 1, k + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
    let target = id.with("square-target");
    let mut changed = false;
    if let Some(pos) = response.interact_pointer_pos() {
        if response.clicked() || response.is_pointer_button_down_on() {
            let on_bar = ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with(target, || pos.x > square.right() + gap / 2.0)
            });
            if on_bar {
                hsv.h = ((pos.y - bar.top()) / bar.height()).clamp(0.0, 0.9999);
            } else {
                pick_sv(square, pos, hsv);
            }
            changed = true;
        }
    }
    if !response.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<bool>(target));
    }
    let y = bar.top() + hsv.h * bar.height();
    painter.rect_stroke(
        egui::Rect::from_center_size(
            Pos2::new(bar.center().x, y),
            egui::vec2(bar_width + 4.0, 5.0),
        ),
        2.0,
        Stroke::new(1.4, Color32::WHITE),
        egui::StrokeKind::Middle,
    );
    let at = Pos2::new(
        square.left() + hsv.s * square.width(),
        square.top() + (1.0 - hsv.v) * square.height(),
    );
    marker(&painter, at, 5.0);
    report_marker(ui, id, at);
    changed
}

/// A mesh filling `rect` with `colour(x, y)` (both 0..=1), sampled on a
/// `cols` by `rows` grid.
fn paint_grid(
    painter: &egui::Painter,
    rect: egui::Rect,
    cols: u32,
    rows: u32,
    colour: impl Fn(f32, f32) -> Color32,
) {
    let mut mesh = egui::Mesh::default();
    for row in 0..=rows {
        let y = row as f32 / rows as f32;
        for col in 0..=cols {
            let x = col as f32 / cols as f32;
            mesh.colored_vertex(
                Pos2::new(
                    rect.left() + x * rect.width(),
                    rect.top() + y * rect.height(),
                ),
                colour(x, y),
            );
        }
    }
    let stride = cols + 1;
    for row in 0..rows {
        for col in 0..cols {
            let i = row * stride + col;
            mesh.add_triangle(i, i + 1, i + stride);
            mesh.add_triangle(i + 1, i + stride + 1, i + stride);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Value layout: every colour sRGB can show at one lightness, as a slice
/// through OKLab. Grey sits in the middle, hue goes round and chroma
/// outwards: wide where a hue can be vivid at this lightness (yellows when
/// light, blues when dark), narrow where it can't. The outline is that
/// shape with its corners softened (`soft_ring`), and each hue's colours
/// are spread from grey out to it, so its edge is still each hue's most
/// vivid colour: softening changes where colours sit, never which are
/// there. It's scaled so its widest hue reaches the edge. Under it, the
/// lightness bar, from black to white through the colour.
fn value_field(ui: &mut egui::Ui, id: egui::Id, rgba: &mut [u8; 4], width: f32) -> bool {
    use symphony_core::colour::Oklch;
    let [r, g, b, _] = *rgba;
    let lch_id = id.with("oklch");
    let mut lch = ui
        .data(|d| d.get_temp::<Oklch>(lch_id))
        .filter(|kept| kept.to_srgb() == [r, g, b])
        .unwrap_or_else(|| Oklch::from_srgb([r, g, b]));
    let bar_height = 18.0;
    let gap = 8.0;
    let side = width - 46.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, side + gap + bar_height),
        Sense::click_and_drag(),
    );
    let field = egui::Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + side / 2.0),
        egui::vec2(side, side),
    );
    let bar =
        egui::Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - bar_height), rect.max);
    let painter = ui.painter_at(rect);
    let shape = value_shape(lch.l);
    // The shape fills the field: its bounds are scaled to fit and
    // centred, so grey sits wherever the colours put it.
    let scale = (side - 4.0) / shape.size[0].max(shape.size[1]);
    let centre = field.center() - egui::vec2(shape.middle[0], -shape.middle[1]) * scale;
    // `t` is how far out (0 grey, 1 the edge), in the hue's direction.
    let point = |h: f32, t: f32| {
        let (sin, cos) = h.to_radians().sin_cos();
        let reach = t * shape.outline_at(h) * scale;
        Pos2::new(centre.x + cos * reach, centre.y - sin * reach)
    };
    // A fan per hue step, in rings from grey out to that hue's edge.
    const RINGS: u32 = 8;
    let mut mesh = egui::Mesh::default();
    let hues = shape.edges.len() as u32;
    let mut rim = Vec::with_capacity(shape.edges.len());
    for (i, &edge) in shape.edges.iter().enumerate() {
        let h = shape.hue(i);
        let (sin, cos) = h.to_radians().sin_cos();
        let reach = shape.outline[i] * scale;
        for ring in 0..=RINGS {
            let t = ring as f32 / RINGS as f32;
            let [r, g, b] = Oklch {
                l: lch.l,
                c: edge * t,
                h,
            }
            .to_srgb();
            let at = Pos2::new(centre.x + cos * reach * t, centre.y - sin * reach * t);
            mesh.colored_vertex(at, Color32::from_rgb(r, g, b));
            if ring == RINGS {
                rim.push((at, Color32::from_rgb(r, g, b)));
            }
        }
        let next = (i as u32 + 1) % hues;
        let (here, there) = (i as u32 * (RINGS + 1), next * (RINGS + 1));
        for ring in 0..RINGS {
            mesh.add_triangle(here + ring, there + ring, here + ring + 1);
            mesh.add_triangle(here + ring + 1, there + ring, there + ring + 1);
        }
    }
    let aa = 1.0 / ui.ctx().pixels_per_point();
    feather(&mut mesh, &rim, |p| p - centre, true, aa);
    painter.add(egui::Shape::mesh(mesh));
    // The lightness bar, at this hue and chroma (each step brought into
    // the gamut), from black to white.
    let (h, c) = (lch.h, lch.c);
    paint_grid(&painter, bar, 32, 1, |x, _| {
        let [r, g, b] = Oklch { l: x, c, h }.to_srgb();
        Color32::from_rgb(r, g, b)
    });
    let target = id.with("value-target");
    let mut changed = false;
    if let Some(pos) = response.interact_pointer_pos() {
        if response.clicked() || response.is_pointer_button_down_on() {
            let on_bar = ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with(target, || pos.y > field.bottom() + gap / 2.0)
            });
            if on_bar {
                lch.l = ((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
            } else {
                let v = pos - centre;
                lch.h = (-v.y).atan2(v.x).to_degrees().rem_euclid(360.0);
                // Past the edge picks the edge.
                let reach = shape.outline_at(lch.h) * scale;
                let t = (v.length() / reach.max(1e-3)).min(1.0);
                lch.c = t * Oklch::max_chroma(lch.l, lch.h);
            }
            changed = true;
        }
    }
    if !response.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<bool>(target));
    }
    let x = bar.left() + lch.l * bar.width();
    painter.rect_stroke(
        egui::Rect::from_center_size(
            Pos2::new(x, bar.center().y),
            egui::vec2(5.0, bar_height + 4.0),
        ),
        2.0,
        Stroke::new(1.4, Color32::WHITE),
        egui::StrokeKind::Middle,
    );
    let most = Oklch::max_chroma(lch.l, lch.h);
    let t = if most > 1e-4 {
        (lch.c / most).min(1.0)
    } else {
        0.0
    };
    let at = point(lch.h, t);
    marker(&painter, at, 5.0);
    report_marker(ui, id, at);
    if changed {
        ui.data_mut(|d| d.insert_temp(lch_id, lch));
        let [r, g, b] = lch.to_srgb();
        *rgba = [r, g, b, rgba[3]];
    }
    changed
}

/// The Value layout's shape at a lightness: each hue's most chroma
/// (`edges`), the softened outline drawn for it (`outline`), and the
/// outline's bounds in OKLab a and b (their size and middle), which the
/// field is fitted to.
struct ValueShape {
    edges: Vec<f32>,
    outline: Vec<f32>,
    size: [f32; 2],
    middle: [f32; 2],
}

/// Hue steps around the Value layout.
const VALUE_HUES: usize = 90;

impl ValueShape {
    fn hue(&self, i: usize) -> f32 {
        i as f32 * 360.0 / self.edges.len() as f32
    }

    /// The outline's distance from grey at any hue, between the steps.
    fn outline_at(&self, h: f32) -> f32 {
        let n = self.outline.len();
        let f = h.rem_euclid(360.0) / 360.0 * n as f32;
        let i = f.floor() as usize % n;
        let k = f - f.floor();
        self.outline[i] * (1.0 - k) + self.outline[(i + 1) % n] * k
    }
}

/// Soften a closed outline given as a distance per step around it: each
/// pass averages every step with its neighbours (1, 2, 1), so corners
/// round off and long straight runs stay as they were. About a sixth of a
/// turn is blurred in all, enough to round the gamut's corners without
/// losing its shape.
fn soft_ring(v: &[f32], passes: usize) -> Vec<f32> {
    let n = v.len();
    let mut a = v.to_vec();
    let mut b = vec![0.0; n];
    for _ in 0..passes {
        for i in 0..n {
            b[i] = (a[(i + n - 1) % n] + 2.0 * a[i] + a[(i + 1) % n]) / 4.0;
        }
        std::mem::swap(&mut a, &mut b);
    }
    a
}

/// `soft_ring` for an open run whose ends stay put (the Perceptual plane's
/// edge, which meets grey at black and at white).
fn soft_line(v: &[f32], passes: usize) -> Vec<f32> {
    let n = v.len();
    let mut a = v.to_vec();
    if n < 3 {
        return a;
    }
    let mut b = a.clone();
    for _ in 0..passes {
        for i in 1..n - 1 {
            b[i] = (a[i - 1] + 2.0 * a[i] + a[i + 1]) / 4.0;
        }
        std::mem::swap(&mut a, &mut b);
    }
    a
}

/// Passes of softening, for 90 steps around: a blur about 14° wide.
const SOFT_PASSES: usize = 24;

fn value_shape(l: f32) -> ValueShape {
    use symphony_core::colour::Oklch;
    let edges: Vec<f32> = (0..VALUE_HUES)
        .map(|i| Oklch::max_chroma(l, i as f32 * 360.0 / VALUE_HUES as f32))
        .collect();
    let outline = soft_ring(&edges, SOFT_PASSES);
    let (mut lo, mut hi) = ([0.0_f32; 2], [0.0_f32; 2]);
    for (i, &c) in outline.iter().enumerate() {
        let (sin, cos) = (i as f32 * 360.0 / VALUE_HUES as f32)
            .to_radians()
            .sin_cos();
        let p = [cos * c, sin * c];
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    // Black and white are a single point: keep a little room around grey.
    let size = [(hi[0] - lo[0]).max(0.04), (hi[1] - lo[1]).max(0.04)];
    let middle = [(hi[0] + lo[0]) / 2.0, (hi[1] + lo[1]) / 2.0];
    // Black and white have no outline at all: give them a small disc, so
    // there's something to drag back out of.
    let outline = outline.into_iter().map(|c| c.max(0.02)).collect();
    ValueShape {
        edges,
        outline,
        size,
        middle,
    }
}

/// The shape lit in the editors' Colour Lab section (remembered, as an
/// index into `Shape::ALL`).
pub fn lab_shape_id() -> egui::Id {
    egui::Id::unique("colour-editor-lab-shape")
}

/// The Colour Lab section's render, shared by every editor: what's shown,
/// and the render in progress on its own thread (the interface only
/// paints).
#[derive(Default)]
struct LabRender {
    shown: Option<(
        symphony_core::lab::Lab,
        symphony_core::lab::Image,
        egui::TextureHandle,
    )>,
    running: Option<(
        symphony_core::lab::Lab,
        std::sync::mpsc::Receiver<symphony_core::lab::Image>,
    )>,
}

/// Pixels across the Colour Lab section's render: one per screen pixel
/// (in steps, so it isn't re-rendered for every small resize).
fn lab_render_size(width: f32, pixels_per_point: f32) -> u32 {
    let px = (width * pixels_per_point).ceil() as u32;
    px.div_ceil(64).saturating_mul(64).clamp(256, 768)
}

/// A base colour a section works from, and the colour it last set: while
/// the editor's colour is still that one, the base stays, so picking from
/// the section doesn't move what it shows.
fn pinned_base(ui: &egui::Ui, key: egui::Id, rgb: [u8; 3]) -> ([u8; 3], Option<[u8; 3]>) {
    let (base, picked) = ui
        .data(|d| d.get_temp::<([u8; 3], Option<[u8; 3]>)>(key))
        .unwrap_or((rgb, None));
    if picked == Some(rgb) {
        (base, picked)
    } else {
        (rgb, None)
    }
}

/// The Colour Lab, in every editor: the colour lit on a shape; click or
/// drag on the object to take any shade of it. The shape is lit with the
/// colour the artist came with, so picking doesn't relight it. The full
/// Colour Lab (lights, blend recipes) is a click away.
fn lab_shade(ui: &mut egui::Ui, id: egui::Id, rgba: &mut [u8; 4], width: f32) -> bool {
    use std::sync::{Arc, Mutex};
    use symphony_core::lab::{self, Lab, Shape, Surface};
    let [r, g, b, _] = *rgba;
    let base_id = id.with("lab-base");
    let (base, picked) = pinned_base(ui, base_id, [r, g, b]);
    let shape_id = lab_shape_id();
    let mut shape =
        Shape::ALL[usize::from(ui.data_mut(|d| *d.get_persisted_mut_or_default::<u8>(shape_id)))
            .min(Shape::ALL.len() - 1)];
    let wanted = Lab {
        shape,
        object: base,
        ..Lab::default()
    };
    let job_id = egui::Id::unique("colour-editor-lab-render");
    let job = ui.data_mut(|d| {
        d.get_temp_mut_or_insert_with(job_id, || Arc::new(Mutex::new(LabRender::default())))
            .clone()
    });
    let Ok(mut job) = job.lock() else {
        return false;
    };
    // Take a finished render; start one when the settings changed.
    if let Some((done, rx)) = &job.running {
        if let Ok(image) = rx.try_recv() {
            let done = done.clone();
            let pixels = image
                .pixels
                .iter()
                .map(|&[r, g, b]| Color32::from_rgb(r, g, b))
                .collect();
            let size = image.size as usize;
            let texture = ui.ctx().load_texture(
                "colour-editor-lab",
                egui::ColorImage::new([size, size], pixels),
                egui::TextureOptions::LINEAR,
            );
            job.shown = Some((done, image, texture));
            job.running = None;
        }
    }
    let size = lab_render_size(width, ui.ctx().pixels_per_point());
    let shown_matches = job
        .shown
        .as_ref()
        .is_some_and(|(l, image, _)| *l == wanted && image.size >= size);
    // One render at a time: a stale one finishes, then the next starts.
    if !shown_matches && job.running.is_none() {
        let (tx, rx) = std::sync::mpsc::channel();
        let settings = wanted.clone();
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let _ = tx.send(lab::render(&settings, size));
            ctx.request_repaint();
        });
        job.running = Some((wanted.clone(), rx));
    }
    // A little shorter than wide: the floor below the shape is mostly
    // empty, so its bottom is cropped.
    let crop = 0.86;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, width * crop), Sense::click_and_drag());
    let radius = theme::RADIUS_CONTROL;
    let mut changed = false;
    match &job.shown {
        Some((_, image, texture)) => {
            egui::Image::new((texture.id(), rect.size()))
                .uv(egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, crop)))
                .corner_radius(radius)
                .paint_at(ui, rect);
            let to_pixel = |pos: Pos2| {
                let (n, last) = (image.size as f32, image.size.saturating_sub(1) as f32);
                let k = n / rect.width();
                [
                    ((pos.x - rect.left()) * k).clamp(0.0, last) as u32,
                    ((pos.y - rect.top()) * k).clamp(0.0, last) as u32,
                ]
            };
            if response.clicked() || response.is_pointer_button_down_on() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let [x, y] = to_pixel(pos);
                    if let Some((c, Surface::Object)) = image.at(x, y) {
                        *rgba = [c[0], c[1], c[2], rgba[3]];
                        ui.data_mut(|d| d.insert_temp(id.with("lab-at"), pos - rect.min));
                        changed = true;
                    }
                }
            }
            if let Some(at) = ui.data(|d| d.get_temp::<egui::Vec2>(id.with("lab-at"))) {
                if changed || picked.is_some() {
                    marker(ui.painter(), rect.min + at, 5.0);
                }
            }
        }
        None => {
            ui.painter()
                .rect_filled(rect, radius, ui.visuals().extreme_bg_color);
            ui.put(rect, egui::Spinner::new());
        }
    }
    drop(job);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    response.on_hover_text("Click the shape to take that shade");
    ui.horizontal(|ui| {
        let before = shape;
        super::colour_lab::shape_menu(ui, "colour-editor-lab-shape", &mut shape);
        if shape != before {
            let index = Shape::ALL.iter().position(|s| *s == shape).unwrap_or(0) as u8;
            ui.data_mut(|d| d.insert_persisted(shape_id, index));
        }
        if ui
            .button("Open Colour Lab…")
            .on_hover_text(
                "The full Colour Lab: move the lights, add a second one, and see how to paint \
                 a shade over the base with a blend mode",
            )
            .clicked()
        {
            ui.ctx()
                .data_mut(|d| d.insert_temp(super::colour_lab::open_request(), base));
            ui.close();
        }
    });
    // Remember the base, and the shade this section last set, so the next
    // frame knows the current colour is one of its shades.
    let [nr, ng, nb, _] = *rgba;
    let mine = if changed { Some([nr, ng, nb]) } else { picked };
    ui.data_mut(|d| d.insert_temp(base_id, (base, mine)));
    changed
}

/// Where a section asks for colours to be added to the palette; the app
/// takes them each frame (`take_add_requests`).
fn add_request_id() -> egui::Id {
    egui::Id::unique("colour-editor-add-request")
}

/// Ask for a set of colours to be added to the palette.
pub fn request_add(ctx: &egui::Context, name: &str, colours: &[[u8; 3]]) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<(String, Vec<[u8; 3]>)>>(add_request_id())
            .push((name.to_owned(), colours.to_vec()));
    });
}

/// The sets asked for since last time, to add to the palette.
pub fn take_add_requests(ctx: &egui::Context) -> Vec<(String, Vec<[u8; 3]>)> {
    ctx.data_mut(|d| d.remove_temp::<Vec<(String, Vec<[u8; 3]>)>>(add_request_id()))
        .unwrap_or_default()
}

/// Colours that go with this one (`symphony_core::harmony`): click one to
/// use it, or add a whole set to the palette. Like the Colour Lab section,
/// the suggestions stay those of the colour you came with while you try
/// them.
fn goes_with(ui: &mut egui::Ui, id: egui::Id, rgba: &mut [u8; 4], width: f32) -> bool {
    let [r, g, b, a] = *rgba;
    let base_id = id.with("goes-with-base");
    let (base, picked) = pinned_base(ui, base_id, [r, g, b]);
    let chosen = picked.is_some().then_some([r, g, b]);
    let mut changed = false;
    match suggestion_rows(ui, base, width, chosen, "Use this colour") {
        Some(Suggested::Use(c)) => {
            *rgba = [c[0], c[1], c[2], a];
            changed = true;
        }
        Some(Suggested::Add(name, colours)) => request_add(ui.ctx(), name, &colours),
        None => {}
    }
    let [nr, ng, nb, _] = *rgba;
    let mine = if changed { Some([nr, ng, nb]) } else { picked };
    ui.data_mut(|d| d.insert_temp(base_id, (base, mine)));
    changed
}

/// What was clicked in the suggestions.
pub enum Suggested {
    /// One colour.
    Use([u8; 3]),
    /// A set's add button.
    Add(&'static str, Vec<[u8; 3]>),
}

/// The colours that go with `base`, one set a row: its chips, its name
/// (the whole idea on hover) and a button that adds the set to the
/// palette. `chosen` is ringed; `use_tip` says what clicking a chip does.
pub fn suggestion_rows(
    ui: &mut egui::Ui,
    base: [u8; 3],
    width: f32,
    chosen: Option<[u8; 3]>,
    use_tip: &str,
) -> Option<Suggested> {
    const SIZE: f32 = 18.0;
    const GAP: f32 = 3.0;
    // Room for five chips, then the name in what's left before the button.
    let chips = 5.0 * (SIZE + GAP);
    let add = theme::TOOLBAR_BUTTON;
    let mut out = None;
    for set in symphony_core::harmony::suggestions(base) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for &c in &set.colours {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(SIZE, SIZE), Sense::click());
                paint_chip(ui, rect, [c[0], c[1], c[2], 255], CHIP_RADIUS / 2);
                if chosen == Some(c) {
                    paint_ring(ui, rect, CHIP_RADIUS / 2, 1);
                }
                let [cr, cg, cb] = c;
                if response
                    .on_hover_text(format!("{use_tip} · #{cr:02X}{cg:02X}{cb:02X}"))
                    .clicked()
                {
                    out = Some(Suggested::Use(c));
                }
            }
            ui.add_space(chips - set.colours.len() as f32 * (SIZE + GAP) + 4.0);
            let name_width = (width - chips - add - 12.0).max(0.0);
            ui.allocate_ui_with_layout(
                egui::vec2(name_width, SIZE),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(name_width);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(set.name)
                                .font(theme::dense())
                                .color(theme::TEXT_SECONDARY),
                        )
                        .truncate(),
                    )
                    .on_hover_text(set.tip);
                },
            );
            if symphony_ui::icons::button(
                ui,
                symphony_ui::icons::Icon::Plus,
                false,
                true,
                &format!("Add these {} colours to the palette", set.colours.len()),
            )
            .clicked()
            {
                out = Some(Suggested::Add(set.name, set.colours.clone()));
            }
        });
    }
    out
}

/// Where the picked colour's marker is, so the quick picker can open with
/// it under the pointer.
fn report_marker(ui: &egui::Ui, id: egui::Id, at: Pos2) {
    ui.data_mut(|d| d.insert_temp(id.with("marker"), at));
}

/// One chip split in two: the new colour on the left, the colour the
/// editor opened with on the right (click it to go back). Returns true
/// when the old half is clicked.
fn new_and_current(ui: &mut egui::Ui, now: [u8; 4], before: [u8; 4]) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(CHIP * 2.6, CHIP + 4.0), Sense::click());
    let radius = CHIP_RADIUS;
    paint_chip(ui, rect, before, radius);
    let left = egui::Rect::from_min_max(rect.min, Pos2::new(rect.center().x, rect.bottom()));
    let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    clipped.set_clip_rect(left.intersect(ui.clip_rect()));
    paint_chip(&clipped, rect, now, radius);
    let back = response.clicked()
        && response
            .interact_pointer_pos()
            .is_some_and(|p| p.x > rect.center().x);
    response.on_hover_text(
        "New · current: click the right half to go back to the colour you started with",
    );
    back
}

fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let t = text.trim().trim_start_matches('#');
    let digits: Vec<u8> = t
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    match digits.as_slice() {
        [r, g, b] => Some([r * 17, g * 17, b * 17]),
        [r1, r2, g1, g2, b1, b2] => Some([r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2]),
        _ => None,
    }
}

/// The colour as hex, to read, type or paste.
fn hex_field(ui: &mut egui::Ui, id: egui::Id, rgba: &mut [u8; 4]) {
    let [r, g, b, _] = *rgba;
    let draft_id = id.with("hex");
    let mut text = ui
        .data(|d| d.get_temp::<String>(draft_id))
        .unwrap_or_else(|| format!("#{r:02X}{g:02X}{b:02X}"));
    let edit = ui.add(
        egui::TextEdit::singleline(&mut text)
            .font(egui::TextStyle::Monospace)
            .desired_width(70.0)
            .char_limit(7),
    );
    if edit.has_focus() {
        ui.data_mut(|d| d.insert_temp(draft_id, text.clone()));
        if let Some([r, g, b]) = parse_hex(&text) {
            *rgba = [r, g, b, rgba[3]];
        }
    } else {
        ui.data_mut(|d| d.remove::<String>(draft_id));
    }
    edit.on_hover_text("Hex colour: type or paste, like #4C3A31 or 4c3");
}

/// How the Numbers section shows a colour.
#[derive(Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum Channels {
    #[default]
    Hsb,
    Rgb,
    Lch,
}

/// HSB, RGB or OKLCH sliders, with exact values.
fn channel_sliders(ui: &mut egui::Ui, id: egui::Id, rgba: &mut [u8; 4], width: f32) {
    let mode_id = egui::Id::unique("colour-editor-channels");
    let mut mode = ui.data_mut(|d| *d.get_persisted_mut_or_default::<Channels>(mode_id));
    symphony_ui::widgets::segmented(
        ui,
        "colour-channels",
        &mut mode,
        &[
            (Channels::Hsb, "HSB"),
            (Channels::Rgb, "RGB"),
            (Channels::Lch, "LCH"),
        ],
        false,
    );
    ui.data_mut(|d| d.insert_persisted(mode_id, mode));
    ui.spacing_mut().slider_width = (width - 92.0).max(80.0);
    // Clamping only on edits: with the default, egui re-rounds the value
    // to the shown decimals every frame and reports it as a change, which
    // nudged the colour just by opening the editor. Only a real move counts.
    let slider = |ui: &mut egui::Ui, value: &mut f32, max: f32, name: &str, suffix: &str| {
        let before = *value;
        symphony_ui::widgets::precise_slider(
            ui,
            egui::Slider::new(value, 0.0..=max)
                .clamping(egui::SliderClamping::Edits)
                .fixed_decimals(0)
                .suffix(suffix)
                .text(name),
        )
        .changed()
            && (*value - before).abs() > 1e-3
    };
    match mode {
        Channels::Rgb => {
            let mut c = rgba.map(f32::from);
            let mut changed = false;
            for (i, name) in ["R", "G", "B"].into_iter().enumerate() {
                changed |= slider(ui, &mut c[i], 255.0, name, "");
            }
            if changed {
                *rgba = [
                    c[0].round() as u8,
                    c[1].round() as u8,
                    c[2].round() as u8,
                    rgba[3],
                ];
            }
        }
        Channels::Hsb => {
            let hsv = hsv_of(ui, id, *rgba);
            let (mut h, mut sat, mut v) = (hsv.h * 360.0, hsv.s * 100.0, hsv.v * 100.0);
            let changed = slider(ui, &mut h, 360.0, "H", "°")
                | slider(ui, &mut sat, 100.0, "S", "%")
                | slider(ui, &mut v, 100.0, "B", "%");
            if changed {
                let hsv = Hsva::new((h / 360.0).rem_euclid(1.0), sat / 100.0, v / 100.0, 1.0);
                set_hsv(ui, id, rgba, hsv);
            }
        }
        Channels::Lch => lch_sliders(ui, id, rgba),
    }
}

/// The colour in OKLCH: kept as the artist set it while it still makes the
/// colour shown (greys have no hue, and 8-bit rounding loses a little).
fn lch_of(ui: &egui::Ui, id: egui::Id, rgba: [u8; 4]) -> symphony_core::colour::Oklch {
    use symphony_core::colour::Oklch;
    let [r, g, b, _] = rgba;
    ui.data(|d| d.get_temp::<Oklch>(id.with("oklch")))
        .filter(|kept| kept.to_srgb() == [r, g, b])
        .unwrap_or_else(|| Oklch::from_srgb([r, g, b]))
}

fn set_lch(ui: &egui::Ui, id: egui::Id, rgba: &mut [u8; 4], lch: symphony_core::colour::Oklch) {
    // Kept as set (a chroma past the edge comes back when the hue or
    // lightness allows it).
    ui.data_mut(|d| d.insert_temp(id.with("oklch"), lch));
    let [r, g, b] = lch.to_srgb();
    *rgba = [r, g, b, rgba[3]];
}

/// The most chroma the LCH sliders offer. sRGB's most chromatic colour
/// (blue-magenta) sits just under 0.33.
const MAX_CHROMA: f32 = 0.33;

/// Lightness, chroma and hue in OKLCH, with a note when the colour set is
/// past what screens can show.
fn lch_sliders(ui: &mut egui::Ui, id: egui::Id, rgba: &mut [u8; 4]) {
    use symphony_core::colour::Oklch;
    let lch = lch_of(ui, id, *rgba);
    let mut lightness = lch.l * 100.0;
    let mut chroma = lch.c;
    let mut hue = lch.h;
    let sliders = [
        symphony_ui::widgets::precise_slider(
            ui,
            egui::Slider::new(&mut lightness, 0.0..=100.0)
                .clamping(egui::SliderClamping::Edits)
                .fixed_decimals(0)
                .text("L")
                .suffix("%"),
        ),
        symphony_ui::widgets::precise_slider(
            ui,
            egui::Slider::new(&mut chroma, 0.0..=MAX_CHROMA)
                .clamping(egui::SliderClamping::Edits)
                .fixed_decimals(3)
                .text("C"),
        ),
        symphony_ui::widgets::precise_slider(
            ui,
            egui::Slider::new(&mut hue, 0.0..=360.0)
                .clamping(egui::SliderClamping::Edits)
                .fixed_decimals(0)
                .text("H")
                .suffix("°"),
        ),
    ];
    // Only a real move counts: a slider that merely tidies the value it
    // shows must not shift the colour.
    let moved = (lightness - lch.l * 100.0).abs() > 1e-4
        || (chroma - lch.c).abs() > 1e-6
        || (hue - lch.h).abs() > 1e-4;
    let lch = if moved && sliders.iter().any(egui::Response::changed) {
        let next = Oklch {
            l: lightness / 100.0,
            c: chroma,
            h: hue,
        };
        set_lch(ui, id, rgba, next);
        next
    } else {
        lch
    };
    if !lch.in_gamut() {
        ui.weak("Past what screens can show: using the nearest colour.");
    }
}

/// Perceptual layout: lightness (up) by chroma (across) at one OKLCH hue,
/// then a hue bar. Only colours sRGB can show are drawn. The plane is
/// fitted to its hue, so the hue's most vivid colour reaches the right
/// edge whatever the hue (a fixed chroma axis left most hues using under
/// half the width), and its edge is softened like the Value layout's: each
/// row runs from grey to that lightness's most vivid colour, spread to a
/// smooth outline, so every colour is still there.
fn perceptual(ui: &mut egui::Ui, id: egui::Id, rgba: &mut [u8; 4], width: f32) {
    use symphony_core::colour::Oklch;
    let mut lch = lch_of(ui, id, *rgba);
    let mut changed = false;
    let bar_height = 18.0;
    let gap = 8.0;
    let height = (width * 0.78).round();
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, height + gap + bar_height),
        Sense::click_and_drag(),
    );
    let plane = egui::Rect::from_min_size(rect.min, egui::vec2(width, height));
    let bar =
        egui::Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - bar_height), rect.max);
    let shape = perceptual_shape(lch.h);
    let painter = ui.painter_at(rect);
    // Row `row` (0 is white at the top) and how far out (0 grey, 1 edge).
    let rows = shape.edges.len() - 1;
    let at = |l: f32, t: f32| {
        Pos2::new(
            plane.left() + t * shape.outline_at(l) / shape.widest * (plane.width() - 2.0),
            plane.top() + (1.0 - l) * plane.height(),
        )
    };
    const COLUMNS: u32 = 12;
    let mut mesh = egui::Mesh::default();
    let mut rim = Vec::with_capacity(shape.edges.len());
    for (row, &edge) in shape.edges.iter().enumerate() {
        let l = 1.0 - row as f32 / rows as f32;
        for column in 0..=COLUMNS {
            let t = column as f32 / COLUMNS as f32;
            let [r, g, b] = Oklch {
                l,
                c: edge * t,
                h: lch.h,
            }
            .to_srgb();
            mesh.colored_vertex(at(l, t), Color32::from_rgb(r, g, b));
            if column == COLUMNS {
                rim.push((at(l, t), Color32::from_rgb(r, g, b)));
            }
        }
        if row > 0 {
            let w = COLUMNS + 1;
            let row = row as u32;
            for column in 0..COLUMNS {
                let (top, bottom) = ((row - 1) * w + column, row * w + column);
                mesh.add_triangle(top, top + 1, bottom);
                mesh.add_triangle(bottom, top + 1, bottom + 1);
            }
        }
    }
    // The curved edge, from white down to black, faces right.
    let aa = 1.0 / ui.ctx().pixels_per_point();
    feather(&mut mesh, &rim, |_| egui::vec2(1.0, 0.0), false, aa);
    painter.add(egui::Shape::mesh(mesh));
    // The hue bar, at a lightness and chroma every hue can show.
    paint_grid(&painter, bar, 36, 1, |x, _| {
        let [r, g, b] = Oklch {
            l: 0.72,
            c: 0.12,
            h: x * 360.0,
        }
        .to_srgb();
        Color32::from_rgb(r, g, b)
    });
    let target = id.with("perceptual-target");
    if let Some(pos) = response.interact_pointer_pos() {
        if response.clicked() || response.is_pointer_button_down_on() {
            let on_bar = ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with(target, || pos.y > plane.bottom() + gap / 2.0)
            });
            if on_bar {
                lch.h = ((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0) * 360.0;
            } else {
                let l = 1.0 - ((pos.y - plane.top()) / plane.height()).clamp(0.0, 1.0);
                let reach = shape.outline_at(l) / shape.widest * (plane.width() - 2.0);
                // Past the edge picks the edge.
                let t = ((pos.x - plane.left()) / reach.max(1e-3)).clamp(0.0, 1.0);
                lch.l = l;
                lch.c = t * Oklch::max_chroma(l, lch.h);
            }
            changed = true;
        }
    }
    if !response.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<bool>(target));
    }
    let x = bar.left() + bar.width() * lch.h / 360.0;
    painter.rect_stroke(
        egui::Rect::from_center_size(
            Pos2::new(x, bar.center().y),
            egui::vec2(5.0, bar_height + 4.0),
        ),
        2.0,
        Stroke::new(1.4, Color32::WHITE),
        egui::StrokeKind::Middle,
    );
    let most = Oklch::max_chroma(lch.l, lch.h);
    let t = if most > 1e-4 {
        (lch.c / most).min(1.0)
    } else {
        0.0
    };
    let spot = at(lch.l, t);
    marker(&painter, spot, 5.0);
    report_marker(ui, id, spot);
    if changed {
        set_lch(ui, id, rgba, lch);
    }
}

/// The Perceptual plane at a hue: each lightness's most chroma (`edges`,
/// white first), the softened outline drawn for it, and the outline's
/// widest point, which the plane's width is fitted to.
struct PerceptualShape {
    edges: Vec<f32>,
    outline: Vec<f32>,
    widest: f32,
}

impl PerceptualShape {
    fn outline_at(&self, l: f32) -> f32 {
        let rows = (self.outline.len() - 1) as f32;
        let f = (1.0 - l.clamp(0.0, 1.0)) * rows;
        let i = (f.floor() as usize).min(self.outline.len() - 2);
        let k = f - i as f32;
        self.outline[i] * (1.0 - k) + self.outline[i + 1] * k
    }
}

/// Rows down the Perceptual plane.
const PERCEPTUAL_ROWS: usize = 48;

fn perceptual_shape(h: f32) -> PerceptualShape {
    use symphony_core::colour::Oklch;
    let edges: Vec<f32> = (0..=PERCEPTUAL_ROWS)
        .map(|row| Oklch::max_chroma(1.0 - row as f32 / PERCEPTUAL_ROWS as f32, h))
        .collect();
    // About as soft as the Value layout's corners.
    let outline = soft_line(&edges, 24);
    let widest = outline.iter().copied().fold(0.02, f32::max);
    PerceptualShape {
        edges,
        outline,
        widest,
    }
}

/// What the colour looks like when painted: over a backdrop, with a blend
/// mode, at its opacity. Uses the renderer's own blending
/// (`symphony_core::colour`), so the preview is what renders.
fn composite_preview(ui: &mut egui::Ui, rgba: [u8; 4]) {
    use symphony_core::graph::BlendMode;
    let state = egui::Id::unique("colour-editor-preview");
    let (mut backdrop, mut mode) = ui
        .data(|d| d.get_temp::<([u8; 3], BlendMode)>(state))
        .unwrap_or(([255; 3], BlendMode::Normal));
    ui.horizontal(|ui| {
        // The result: the paint, inset in its backdrop with concentric
        // corners.
        const INSET: u8 = 4;
        let outer = CHIP + 2.0 * f32::from(INSET);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(outer, outer), Sense::hover());
        let [r, g, b, a] = rgba;
        let result =
            symphony_core::colour::over_opaque(mode, backdrop, [r, g, b], f32::from(a) / 255.0);
        let [br, bg, bb] = backdrop;
        paint_chip(
            ui,
            rect,
            [br, bg, bb, 255],
            theme::around(CHIP_RADIUS, INSET),
        );
        let [rr, rg, rb] = result;
        paint_chip(
            ui,
            rect.shrink(f32::from(INSET)),
            [rr, rg, rb, 255],
            CHIP_RADIUS,
        );
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.weak("Over");
                for (colour, name) in [
                    ([255; 3], "White paper"),
                    ([128; 3], "Mid grey"),
                    ([24; 3], "Near black"),
                ] {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::click());
                    let [r, g, b] = colour;
                    paint_chip(ui, rect, [r, g, b, 255], CHIP_RADIUS / 2);
                    if backdrop == colour {
                        paint_ring(ui, rect, CHIP_RADIUS / 2, 2);
                    }
                    if response.on_hover_text(name).clicked() {
                        backdrop = colour;
                    }
                }
            });
            ui.menu_button(format!("Blend: {}", mode.title()), |ui| {
                for m in BlendMode::ALL {
                    ui.selectable_value(&mut mode, m, m.title());
                }
            })
            .response
            .on_hover_text("Preview the colour as a layer with this blend mode would paint it");
        });
    });
    ui.data_mut(|d| d.insert_temp(state, (backdrop, mode)));
}

/// The quick colour picker (Q in the Symphony profile): an editor at the
/// pointer that makes a **new** colour, starting from the current one, so
/// existing art never changes. Nothing is added until the colour changes.
///
/// Like holding Space for the Hand, the key works two ways: tap it and the
/// picker stays until the key, Escape or a click outside closes it; hold
/// it, pick, and let go to close.
#[derive(Default)]
pub struct Quick {
    open: Option<Open>,
    /// Closed by the shortcut: finish up next frame.
    closing: bool,
    /// The colour this opening made, for naming it when the key closes it.
    last_made: Option<symphony_core::id::Id>,
}

struct Open {
    /// The pointer when it opened: the marker goes there.
    at: Pos2,
    /// The window's corner, fixed once the marker sits under the pointer.
    corner: Option<Pos2>,
    /// Frames spent placing it (unseen), at most a few.
    placing: u8,
    /// The key that opened it and when, while it may still be held.
    key: Option<(egui::Key, f64)>,
    /// The colour it started from.
    base: Option<[u8; 4]>,
    /// The swatch it made, once the colour changed.
    made: Option<symphony_core::id::Id>,
}

/// Held longer than this (seconds), the key works as "hold to pick".
const HOLD: f64 = 0.3;

fn quick_id() -> egui::Id {
    egui::Id::unique("quick-colour-picker")
}

impl Quick {
    /// Open at the pointer, or close if open. `key` is the shortcut that
    /// did it (None from Search), for hold-to-pick.
    pub fn toggle(&mut self, ctx: &egui::Context, key: Option<egui::Key>) {
        // Key repeat while the opening press is still held isn't a new press.
        if self.open.as_ref().is_some_and(|o| o.key.is_some()) {
            return;
        }
        if self.open.take().is_some() {
            // Named and remembered on the next frame, which has the session.
            self.closing = true;
            return;
        }
        let now = ctx.input(|i| i.time);
        self.open = Some(Open {
            at: ctx
                .pointer_hover_pos()
                .unwrap_or_else(|| ctx.content_rect().center()),
            corner: None,
            placing: 0,
            key: key.map(|k| (k, now)),
            base: None,
            made: None,
        });
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Close, naming the new colour by its final value.
    fn finish(&mut self, ctx: &egui::Context, s: &mut crate::session::Session) {
        let id = quick_id();
        self.last_made = None;
        if let Some(made) = self.open.take().and_then(|o| o.made) {
            let [r, g, b, a] = s.doc.swatch_rgba(made);
            s.rename_swatch(made, &format!("#{r:02X}{g:02X}{b:02X}"));
            closed(ctx, id, [r, g, b, a]);
        } else {
            ctx.data_mut(|d| d.remove::<[u8; 4]>(id.with("before")));
        }
        dropper::cancel(ctx);
    }

    pub fn ui(&mut self, ctx: &egui::Context, s: &mut crate::session::Session) {
        if std::mem::take(&mut self.closing) {
            if let Some(made) = self.last_made.take() {
                let [r, g, b, a] = s.doc.swatch_rgba(made);
                s.rename_swatch(made, &format!("#{r:02X}{g:02X}{b:02X}"));
                closed(ctx, quick_id(), [r, g, b, a]);
            }
            dropper::cancel(ctx);
        }
        let Some(open) = &mut self.open else { return };
        let id = quick_id();
        let picking = dropper::active(ctx);
        // Hold to pick: letting go of a held key closes; a tap leaves it open.
        if let Some((key, since)) = open.key {
            let (down, now) = ctx.input(|i| (i.key_down(key), i.time));
            if !down {
                open.key = None;
                if now - since > HOLD && !picking {
                    self.finish(ctx, s);
                    return;
                }
            }
        }
        if !picking && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.finish(ctx, s);
            return;
        }
        let screen = ctx.content_rect();
        // A sheet over the workspace takes the click that closes the picker,
        // so it doesn't also draw on the canvas.
        if !picking {
            let dismissed = egui::Area::new(id.with("sheet"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    ui.allocate_response(screen.size(), Sense::click_and_drag())
                        .is_pointer_button_down_on()
                })
                .inner;
            if dismissed {
                self.finish(ctx, s);
                return;
            }
        }
        let Some(open) = &mut self.open else { return };
        let base = *open.base.get_or_insert_with(|| s.doc.swatch_rgba(s.swatch));
        let mut rgba = open.made.map_or(base, |made| s.doc.swatch_rgba(made));
        let from = s
            .doc
            .palette
            .get(s.swatch)
            .map_or_else(String::new, |sw| sw.name.clone());
        let made = open.made;
        // The first frames lay out unseen to find the marker, moving the
        // window until the marker sits under the pointer (egui's first pass
        // over a new area only measures it, so one look isn't enough).
        const PLACING: u8 = 4;
        let placing = open.placing < PLACING;
        let corner = open.corner.unwrap_or(open.at);
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(corner)
            .show(ctx, |ui| {
                if placing {
                    ui.multiply_opacity(0.0);
                }
                egui::Frame::popup(ui.style())
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong("New colour");
                            match made {
                                Some(_) => ui.weak("· added to the palette"),
                                None => ui.weak(format!("· from {from}")),
                            }
                        })
                        .response
                        .on_hover_text(
                            "Picking here adds a new colour and leaves the others, and the \
                             art painted with them, as they are",
                        );
                        body(ui, id, &mut rgba, true, None, PICKER).colour
                    })
                    .inner
            });
        ctx.move_to_top(area.response.layer_id);
        if placing {
            open.placing += 1;
            let marker = ctx.data(|d| d.get_temp::<Pos2>(id.with("marker")));
            let size = area.response.rect.size();
            let want = marker.map_or(open.at - size / 2.0, |m| corner + (open.at - m));
            // Kept on screen even if that moves the marker off the pointer.
            // Clamped by hand: on the first frames the window can be smaller
            // than the picker, where f32::clamp panics.
            let fit = |v: f32, low: f32, high: f32| v.min(high).max(low);
            let next = Pos2::new(
                fit(want.x, screen.left() + 8.0, screen.right() - size.x - 8.0),
                fit(want.y, screen.top() + 8.0, screen.bottom() - size.y - 8.0),
            );
            if open.corner.is_some_and(|c| (c - next).length() < 0.5) {
                open.placing = PLACING;
            }
            open.corner = Some(next);
            ctx.request_repaint();
            return;
        }
        if area.inner {
            match open.made {
                Some(made) => s.set_swatch(made, rgba),
                None => {
                    let [r, g, b, _] = rgba;
                    open.made =
                        Some(s.add_colour("Add colour", format!("#{r:02X}{g:02X}{b:02X}"), rgba));
                }
            }
            self.last_made = open.made;
        }
    }
}

/// Picking a colour from anywhere in the window: a click asks for a
/// screenshot, and the pixel under the click becomes the editor's colour.
pub mod dropper {
    use std::sync::Arc;

    use eframe::egui;

    fn waiting_id() -> egui::Id {
        egui::Id::unique("colour-dropper-waiting")
    }
    fn click_id() -> egui::Id {
        egui::Id::unique("colour-dropper-click")
    }
    fn result_id(editor: egui::Id) -> egui::Id {
        editor.with("dropped")
    }

    pub fn start(ctx: &egui::Context, editor: egui::Id) {
        ctx.data_mut(|d| d.insert_temp(waiting_id(), editor));
    }

    pub fn cancel(ctx: &egui::Context) {
        ctx.data_mut(|d| {
            d.remove::<egui::Id>(waiting_id());
            d.remove::<egui::Pos2>(click_id());
        });
    }

    pub fn waiting_for(ctx: &egui::Context) -> Option<egui::Id> {
        ctx.data(|d| d.get_temp::<egui::Id>(waiting_id()))
    }

    pub fn active(ctx: &egui::Context) -> bool {
        waiting_for(ctx).is_some()
    }

    /// The colour picked for `editor`, once.
    pub fn take(ctx: &egui::Context, editor: egui::Id) -> Option<[u8; 3]> {
        ctx.data_mut(|d| d.remove_temp::<[u8; 3]>(result_id(editor)))
    }

    /// Every frame: while waiting, cover the window to catch the click
    /// (so it doesn't draw), then read the screenshot it asked for.
    pub fn update(ctx: &egui::Context) {
        let Some(editor) = waiting_for(ctx) else {
            return;
        };
        if ctx.data(|d| d.get_temp::<egui::Pos2>(click_id())).is_some() {
            // Clicked; the screenshot's callback finishes the pick.
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel(ctx);
            return;
        }
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("colour-dropper-cover"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let response = ui.allocate_response(screen.size(), egui::Sense::click());
                ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                if let Some(pos) = response.hover_pos() {
                    // Off to the side, so it isn't what gets picked.
                    ui.painter().text(
                        pos + egui::vec2(18.0, 18.0),
                        egui::Align2::LEFT_TOP,
                        "Click to pick a colour · Esc cancels",
                        egui::FontId::proportional(13.0),
                        egui::Color32::WHITE,
                    );
                }
                if response.clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        ctx.data_mut(|d| d.insert_temp(click_id(), pos));
                        let ppp = ctx.pixels_per_point();
                        let later = ctx.clone();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                            egui::ScreenshotCallback::new(move |image: Arc<egui::ColorImage>| {
                                let [w, h] = image.size;
                                let x = ((pos.x * ppp) as usize).min(w.saturating_sub(1));
                                let y = ((pos.y * ppp) as usize).min(h.saturating_sub(1));
                                if let Some(c) = image.pixels.get(y * w + x) {
                                    let rgb = [c.r(), c.g(), c.b()];
                                    later.data_mut(|d| d.insert_temp(result_id(editor), rgb));
                                }
                                cancel(&later);
                                later.request_repaint();
                            }),
                        ));
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::parse_hex;

    #[test]
    fn hex_accepts_the_usual_spellings() {
        assert_eq!(parse_hex("#4C3A31"), Some([0x4c, 0x3a, 0x31]));
        assert_eq!(parse_hex("4c3a31"), Some([0x4c, 0x3a, 0x31]));
        assert_eq!(parse_hex(" #fff "), Some([255, 255, 255]));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
    }
}
