//! Layouts that follow the space a view is given. A view asks how roomy
//! it is (`Fit`) and arranges itself: side by side when wide, stacked when
//! not, and when compact its extra options fold away under headers so the
//! essentials stay in sight. The thresholds are shared, so every view
//! changes at the same widths and feels like one app.

use crate::theme;

/// How much room a view has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// A narrow side panel: one column, extras folded away, hints shortened.
    Compact,
    /// One comfortable column.
    Regular,
    /// Room for two columns side by side.
    Wide,
}

/// Narrower than this is Compact.
pub const COMPACT_BELOW: f32 = 250.0;
/// At least this wide is Wide.
pub const WIDE_FROM: f32 = 500.0;

impl Fit {
    pub fn of_width(width: f32) -> Fit {
        if width < COMPACT_BELOW {
            Fit::Compact
        } else if width < WIDE_FROM {
            Fit::Regular
        } else {
            Fit::Wide
        }
    }

    /// The fit of the space left in `ui`.
    pub fn of(ui: &egui::Ui) -> Fit {
        Fit::of_width(ui.available_width())
    }
}

/// Two columns when `wide`, else one above the other. `left_width` is the
/// first column's width when side by side; the second takes the rest.
/// Both sides get `state`, one after the other, since they usually edit
/// the same thing.
pub fn columns<S, A, B>(
    ui: &mut egui::Ui,
    wide: bool,
    left_width: f32,
    state: &mut S,
    left: impl FnOnce(&mut egui::Ui, &mut S) -> A,
    right: impl FnOnce(&mut egui::Ui, &mut S) -> B,
) -> (A, B) {
    if !wide {
        let a = left(ui, state);
        let b = right(ui, state);
        return (a, b);
    }
    ui.horizontal_top(|ui| {
        let a = ui
            .allocate_ui_with_layout(
                egui::vec2(left_width, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left_width);
                    left(ui, state)
                },
            )
            .inner;
        ui.add_space(f32::from(theme::CARD_PAD));
        let b = ui
            .vertical(|ui| {
                ui.set_width(ui.available_width());
                right(ui, state)
            })
            .inner;
        (a, b)
    })
    .inner
}

/// A folding section whose open state is remembered across every view
/// that shows it (by `key`), so folding "Numbers" in one colour editor
/// folds it in all of them. `default_open` is used until the artist
/// chooses: views pass `fit != Compact` so extras start open only where
/// there's room for them. Roomy and compact places remember apart, so
/// opening a section in a narrow popup doesn't crowd it, and folding it in
/// a wide view doesn't hide it in the other.
pub fn section<R>(
    ui: &mut egui::Ui,
    key: &str,
    title: impl Into<egui::WidgetText>,
    default_open: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let id = egui::Id::unique(("adaptive-section", key, default_open));
    let state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        default_open,
    );
    // Remember the default once, so it doesn't flip as the view resizes.
    state.store(ui.ctx());
    let title: egui::WidgetText = title.into();
    // A section is a column, wherever it's placed (its body indents, which
    // only a column can do).
    ui.vertical(|ui| {
        let header = state.show_header(ui, |ui| {
            ui.label(title);
        });
        header.body(add).2.map(|r| r.inner)
    })
    .inner
}

/// Open or fold a `section` (screenshots, and "show everything" buttons).
pub fn set_open(ctx: &egui::Context, key: &str, default_open: bool, open: bool) {
    let id = egui::Id::unique(("adaptive-section", key, default_open));
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, default_open);
    state.set_open(open);
    state.store(ctx);
}

/// A hint under a control: wrapped in full where there's room; in a
/// compact view, one line cut short with the whole text on hover, so tips
/// stay available without pushing the controls apart.
pub fn hint(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let rich = egui::RichText::new(text)
        .font(theme::dense())
        .color(theme::TEXT_SECONDARY);
    // Short ones are labels, not sentences: never cut those.
    if Fit::of(ui) == Fit::Compact && text.chars().count() > 28 {
        ui.add(egui::Label::new(rich).truncate())
    } else {
        ui.label(rich)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_map_to_fits_at_the_shared_thresholds() {
        assert_eq!(Fit::of_width(200.0), Fit::Compact);
        assert_eq!(Fit::of_width(COMPACT_BELOW), Fit::Regular);
        assert_eq!(Fit::of_width(WIDE_FROM - 1.0), Fit::Regular);
        assert_eq!(Fit::of_width(WIDE_FROM), Fit::Wide);
    }
}
