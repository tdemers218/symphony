//! The pieces every settings panel is made of (docs/DESIGN.md §3.5):
//! a header naming what's edited, rows with the label on the left and the
//! control on the right, and sections that fold. Tool Properties, Node
//! Properties, Preferences and the Colour Lab all use these, so a setting
//! looks and sits the same wherever it appears.

use crate::adaptive::Fit;
use crate::{theme, widgets};

/// The label column's width in a row (D3.26).
pub const LABEL_WIDTH: f32 = 104.0;

/// The panel's header: what this panel edits, in the heading size (D3.25),
/// with a "?" that opens its manual section. Returns true when "?" was
/// clicked.
pub fn header(ui: &mut egui::Ui, title: &str, help: bool) -> bool {
    let mut asked = false;
    ui.horizontal(|ui| {
        let reserved = if help {
            theme::TOOLBAR_BUTTON + ui.spacing().item_spacing.x
        } else {
            0.
        };
        let width = (ui.available_width() - reserved).max(1.);
        ui.allocate_ui(egui::vec2(width, theme::TOOLBAR_BUTTON), |ui| {
            ui.set_width(width);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(title)
                        .font(egui::FontId::proportional(theme::SIZE_HEADING))
                        .color(theme::TEXT_PRIMARY),
                )
                .truncate(),
            )
            .on_hover_text(title);
        });
        if help {
            let tip = format!("Open the manual at {title}");
            asked = ui
                .add_sized(
                    egui::Vec2::splat(theme::TOOLBAR_BUTTON),
                    egui::Button::new("?"),
                )
                .accessible_name(&tip)
                .on_hover_text(tip)
                .clicked();
        }
    });
    ui.add_space(2.0);
    asked
}

/// One short line under the header saying what the tool or mode does, or
/// how to use it on the canvas (D3.28). Wraps; never cut off.
pub fn how(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::dense())
            .color(theme::TEXT_SECONDARY),
    );
    ui.add_space(4.0);
}

/// A section heading that doesn't fold, for a panel's essentials (D3.29).
/// It looks the same as a folding section's.
pub fn heading(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(title)
            .font(theme::body())
            .strong()
            .color(theme::TEXT_PRIMARY),
    );
}

/// A section with a heading that folds (D3.29). Egui remembers whether it's
/// open by `id`, so a folded section stays folded.
pub fn section<R>(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    default_open: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    ui.add_space(6.0);
    egui::CollapsingHeader::new(
        egui::RichText::new(title)
            .font(theme::body())
            .color(theme::TEXT_PRIMARY),
    )
    .id_salt(("form-section", id))
    .default_open(default_open)
    .show(ui, add)
    .body_returned
}

/// A row: the label in the left column and the control on the right; in a
/// compact panel the label sits above (D3.26). `help` shows when the
/// pointer rests on the label; it repeats the manual, never replaces it.
pub fn row<R>(
    ui: &mut egui::Ui,
    label: &str,
    help: Option<&str>,
    control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    labelled_row(ui, label, help, |ui, _| control(ui))
}

/// A row between its two layouts (`t`: 0 label beside .. 1 label above).
/// The label stays where it is; the control moves from the label's right
/// to below it, at the width it has on the way. Its height comes from the
/// frame before.
fn gliding_row<R>(
    ui: &mut egui::Ui,
    text: egui::RichText,
    tip: &str,
    t: f32,
    control: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    let origin = ui.cursor().min;
    let full = ui.available_width();
    let row_h = 22.0;
    let key = ui.make_persistent_id(("row-height", tip));
    let height: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(row_h);
    let beside = LABEL_WIDTH + ui.spacing().item_spacing.x;
    let x = beside * (1.0 - t);
    let y = (row_h + 2.0) * t;
    let label_rect = egui::Rect::from_min_size(origin, egui::vec2(LABEL_WIDTH.min(full), row_h));
    let id = ui
        .put(
            label_rect,
            egui::Label::new(text)
                .truncate()
                .sense(egui::Sense::hover()),
        )
        .on_hover_text(tip)
        .id;
    let rect = egui::Rect::from_min_size(
        origin + egui::vec2(x, y),
        egui::vec2((full - x).max(40.0), height.max(row_h)),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true)),
    );
    let out = control(&mut child, id);
    let used = child.min_rect().height().max(1.0);
    ui.data_mut(|d| d.insert_temp(key, used));
    let taken = (y + used).max(row_h) + 2.0 * t;
    ui.allocate_rect(
        egui::Rect::from_min_size(origin, egui::vec2(full, taken)),
        egui::Sense::hover(),
    );
    out
}

/// [`row`], also handing the control the label's id, so a control without
/// its own words can be named by it for screen readers (`labelled_by`).
pub fn labelled_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    help: Option<&str>,
    control: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    let text = egui::RichText::new(label).color(theme::TEXT_SECONDARY);
    let tip = help.unwrap_or(label);
    // Part way between beside and above: the control glides under its
    // label (or back beside it) as the panel narrows or widens.
    let t = Fit::compactness(ui);
    if t > 0.0 && t < 1.0 {
        return gliding_row(ui, text, tip, t, control);
    }
    if t >= 1.0 {
        let id = ui
            .add(egui::Label::new(text).sense(egui::Sense::hover()))
            .on_hover_text(tip)
            .id;
        // Side by side, wrapping only when they don't fit (Bold, Italic).
        let out = ui.horizontal_wrapped(|ui| control(ui, id)).inner;
        ui.add_space(2.0);
        out
    } else {
        ui.horizontal(|ui| {
            // Left-aligned in a fixed column, so every row's controls line up.
            let id = ui
                .allocate_ui_with_layout(
                    egui::vec2(LABEL_WIDTH, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(LABEL_WIDTH);
                        ui.add(
                            egui::Label::new(text)
                                .truncate()
                                .sense(egui::Sense::hover()),
                        )
                        .on_hover_text(tip)
                        .id
                    },
                )
                .inner;
            control(ui, id)
        })
        .inner
    }
}

/// A slider row: the slider and its value box, named by the row's label.
pub fn slider_row(
    ui: &mut egui::Ui,
    label: &str,
    help: Option<&str>,
    slider: egui::Slider<'_>,
) -> egui::Response {
    labelled_row(ui, label, help, |ui, id| {
        // The value box is as wide as its number. Leave it what it took last
        // time: a row wider than its panel pushes the panel wider, which
        // makes room for a longer slider, and the panel grows each frame.
        let key = id.with("value-box");
        let room = ui
            .data(|d| d.get_temp::<f32>(key))
            .unwrap_or(64.0)
            .max(64.0);
        let start = ui.cursor().left();
        // Past a point a longer track only adds travel: wide panels stop it.
        let track = (ui.available_width() - room).clamp(60.0, 360.0);
        ui.spacing_mut().slider_width = track;
        let response = widgets::precise_slider(ui, slider).labelled_by(id);
        let taken = ui.cursor().left() - start - track;
        ui.data_mut(|d| d.insert_temp(key, taken));
        response
    })
}

/// A number with a slider and its value at the end (D3.27). `clamp`
/// decides whether typing may go past the track.
pub fn slider(
    ui: &mut egui::Ui,
    label: &str,
    help: Option<&str>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    clamp: bool,
) -> egui::Response {
    let step = f64::from((range.end() - range.start()) / 200.0);
    slider_row(
        ui,
        label,
        help,
        egui::Slider::new(value, range)
            .step_by(step)
            .clamping(if clamp {
                egui::SliderClamping::Edits
            } else {
                egui::SliderClamping::Never
            }),
    )
}

/// A short set of exclusive choices (D3.27): a segmented switch in the
/// control column; it stacks in a compact panel.
pub fn choice<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    label: &str,
    help: Option<&str>,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    row(ui, label, help, |ui| {
        // Stack the choices only when they don't fit on one line.
        let needed: f32 = options
            .iter()
            .map(|(_, text)| {
                ui.painter()
                    .layout_no_wrap((*text).to_owned(), theme::body(), theme::TEXT_PRIMARY)
                    .size()
                    .x
                    + 18.0
            })
            .sum();
        // Stacking holds near the point where it changes, and the choices
        // cross-fade into their new arrangement.
        let key = ui.make_persistent_id(("form-choice-stacked", label));
        let stacked = !crate::adaptive::past(ui.ctx(), key, ui.available_width(), needed);
        crate::adaptive::crossfade(ui, key.with("fade"), u64::from(stacked), |ui| {
            widgets::segmented(ui, ("form-choice", label), current, options, stacked)
        })
    })
}

/// An on/off setting: a checkbox lined up with the controls column, so its
/// words read like the other rows' controls (D3.27).
pub fn toggle(
    ui: &mut egui::Ui,
    value: &mut bool,
    label: &str,
    help: Option<&str>,
) -> egui::Response {
    // Under the controls' column, gliding to the edge as the panel
    // becomes compact.
    let indent = (LABEL_WIDTH + ui.spacing().item_spacing.x) * (1.0 - Fit::compactness(ui));
    ui.horizontal(|ui| {
        ui.add_space(indent);
        let r = widgets::checkbox(ui, value, label);
        match help {
            Some(h) => r.on_hover_text(h),
            None => r,
        }
    })
    .inner
}

/// Buttons that act on what the panel edits, on one row lined up with the
/// controls (D3.25).
pub fn actions<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    // Under the controls' column, gliding to the edge as the panel
    // becomes compact.
    let indent = (LABEL_WIDTH + ui.spacing().item_spacing.x) * (1.0 - Fit::compactness(ui));
    ui.horizontal_wrapped(|ui| {
        ui.add_space(indent);
        add(ui)
    })
    .inner
}

/// A read-only value: always one line, the label on the left and the
/// value at the right end, so it never reads as a heading.
pub fn value(ui: &mut egui::Ui, label: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).color(theme::TEXT_SECONDARY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(text).color(theme::TEXT_PRIMARY)).truncate(),
            );
        });
    });
}
