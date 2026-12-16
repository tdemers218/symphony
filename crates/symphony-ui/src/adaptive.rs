//! Layouts that follow the space a view is given. A view asks how roomy
//! it is (`Fit`) and arranges itself: side by side when wide, stacked when
//! not, and when compact its extra options fold away under headers so the
//! essentials stay in sight. The thresholds are shared, so every view
//! changes at the same widths and feels like one app.

use crate::motion::{self, Motion};
use crate::theme;
use std::cell::Cell;

thread_local! {
    /// The view being drawn (set by `scope`) and its left edge, so a
    /// layout choice inside it can be remembered from frame to frame.
    static SCOPE: Cell<Option<(egui::Id, f32)>> = const { Cell::new(None) };
}

/// How far past a breakpoint a view must go before its layout changes
/// back: a scrollbar coming and going can't make it flicker.
pub const HYSTERESIS: f32 = 12.0;

/// Draw a view's contents as one adaptive scope (`id` stays the same for
/// the view): its layout choices hold steady near a breakpoint and move
/// smoothly when they change (D9.4 Reflow).
pub fn scope<R>(ui: &mut egui::Ui, id: egui::Id, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let outer = SCOPE.with(|s| s.replace(Some((id, ui.max_rect().left()))));
    let out = add(ui);
    SCOPE.with(|s| s.set(outer));
    out
}

/// Where in the current scope `ui` sits, as a key for remembering a
/// layout choice there: the view, how far it's indented, and what.
fn scope_key(ui: &egui::Ui, what: &str) -> Option<egui::Id> {
    SCOPE.with(|s| s.get()).map(|(id, left)| {
        let indent = ((ui.max_rect().left() - left) / 4.0).round() as i32;
        id.with((what, indent))
    })
}

/// Is `width` past `threshold`, remembering the answer at `key` so it only
/// changes once the width is `HYSTERESIS` past the breakpoint either way.
pub fn past(ctx: &egui::Context, key: egui::Id, width: f32, threshold: f32) -> bool {
    let before = ctx.data(|d| d.get_temp::<bool>(key));
    let now = match before {
        Some(true) => width >= threshold - HYSTERESIS / 2.0,
        Some(false) => width >= threshold + HYSTERESIS / 2.0,
        None => width >= threshold,
    };
    if before != Some(now) {
        ctx.data_mut(|d| d.insert_temp(key, now));
    }
    now
}

/// `past`, for a breakpoint in the current scope (`what` names it).
/// Outside a scope, a plain comparison.
pub fn wider(ui: &egui::Ui, what: &str, threshold: f32) -> bool {
    let width = ui.available_width();
    match scope_key(ui, what) {
        Some(key) => past(ui.ctx(), key, width, threshold),
        None => width >= threshold,
    }
}

/// How far a layout has moved to `on` (0 off .. 1 on), with the Reflow
/// motion, remembered at `key`.
pub fn reflow(ctx: &egui::Context, key: egui::Id, on: bool) -> f32 {
    motion::value(ctx, key, if on { 1.0 } else { 0.0 }, Motion::Reflow)
}

/// Fade a block in as its layout changes (`mode` names the layout), for
/// switches that can't move piece by piece: the new arrangement arrives
/// instead of popping in. Call before drawing the block.
pub fn fade_on_change(ui: &mut egui::Ui, key: egui::Id, mode: u64) {
    let ctx = ui.ctx().clone();
    let seen = ctx.data(|d| d.get_temp::<u64>(key));
    if seen != Some(mode) {
        ctx.data_mut(|d| d.insert_temp(key, mode));
        if seen.is_some() {
            motion::start(&ctx, key.with("fade"), 0.35);
        }
    }
    let p = motion::value(&ctx, key.with("fade"), 1.0, Motion::Reflow);
    if p < 1.0 {
        ui.multiply_opacity(p);
    }
}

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

    /// The fit of the space left in `ui`. Inside a `scope` it holds
    /// steady near a breakpoint (`HYSTERESIS`).
    pub fn of(ui: &egui::Ui) -> Fit {
        let width = ui.available_width();
        let (Some(compact), Some(wide)) = (scope_key(ui, "fit-compact"), scope_key(ui, "fit-wide"))
        else {
            return Fit::of_width(width);
        };
        if !past(ui.ctx(), compact, width, COMPACT_BELOW) {
            Fit::Compact
        } else if past(ui.ctx(), wide, width, WIDE_FROM) {
            Fit::Wide
        } else {
            Fit::Regular
        }
    }

    /// How compact `ui` is becoming, 0 (not) .. 1 (compact), moving with
    /// Reflow when its fit changes: rows use it to move their controls
    /// under their labels smoothly.
    pub fn compactness(ui: &egui::Ui) -> f32 {
        let compact = Fit::of(ui) == Fit::Compact;
        match scope_key(ui, "fit-compact-t") {
            Some(key) => reflow(ui.ctx(), key, compact),
            None => f32::from(u8::from(compact)),
        }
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
    // Between layouts, the two blocks glide from one place to the other.
    let key = ui.make_persistent_id("adaptive-columns");
    let t = reflow(ui.ctx(), key, wide);
    if t > 0.0 && t < 1.0 {
        return gliding_columns(ui, key, t, left_width, state, left, right);
    }
    if !wide {
        let top = ui.cursor().top();
        let a = left(ui, state);
        let mid = ui.cursor().top();
        let b = right(ui, state);
        let end = ui.cursor().top();
        // Their heights stacked, for the glide when the view widens.
        ui.ctx()
            .data_mut(|d| d.insert_temp(key.with("heights"), [mid - top, end - mid]));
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

/// `columns` part way (`t`: 0 stacked .. 1 side by side). Each block is
/// drawn where it is on the way, at the width it has there, and the
/// space they take moves with them. Their heights come from the frame
/// before, so nothing jumps.
fn gliding_columns<S, A, B>(
    ui: &mut egui::Ui,
    key: egui::Id,
    t: f32,
    left_width: f32,
    state: &mut S,
    left: impl FnOnce(&mut egui::Ui, &mut S) -> A,
    right: impl FnOnce(&mut egui::Ui, &mut S) -> B,
) -> (A, B) {
    let ctx = ui.ctx().clone();
    let heights: [f32; 2] = ctx
        .data(|d| d.get_temp(key.with("heights")))
        .unwrap_or([120.0, 120.0]);
    let origin = ui.cursor().min;
    let full = ui.available_width();
    let gap = f32::from(theme::CARD_PAD);
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    let left_w = lerp(full, left_width.min(full));
    let right_x = lerp(0.0, left_width.min(full) + gap);
    let right_y = lerp(heights[0], 0.0);
    let right_w = (full - right_x).max(40.0);
    let block = |x: f32, y: f32, w: f32, h: f32| {
        egui::Rect::from_min_size(origin + egui::vec2(x, y), egui::vec2(w, h.max(1.0)))
    };
    let layout = egui::Layout::top_down(egui::Align::Min);
    let mut a_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(block(0.0, 0.0, left_w, heights[0]))
            .layout(layout),
    );
    let a = left(&mut a_ui, state);
    let a_h = a_ui.min_rect().height();
    let mut b_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(block(right_x, right_y, right_w, heights[1]))
            .layout(layout),
    );
    let b = right(&mut b_ui, state);
    let b_h = b_ui.min_rect().height();
    ctx.data_mut(|d| d.insert_temp(key.with("heights"), [a_h, b_h]));
    let taken = (right_y + b_h).max(a_h);
    ui.allocate_rect(
        egui::Rect::from_min_size(origin, egui::vec2(full, taken)),
        egui::Sense::hover(),
    );
    (a, b)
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

    /// One frame of a panel `width` wide at `time`, holding a slider row;
    /// where the slider sits.
    fn row_at(ctx: &egui::Context, width: f32, time: f64) -> egui::Rect {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 300.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        let mut at = egui::Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            scope(ui, egui::Id::unique("test-view"), |ui| {
                let mut v = 0.5;
                at = crate::form::slider_row(
                    ui,
                    "Opacity",
                    None,
                    egui::Slider::new(&mut v, 0.0..=1.0),
                )
                .rect;
            });
        });
        out.textures_delta.clear();
        at
    }

    #[test]
    fn a_row_glides_under_its_label_as_the_panel_narrows() {
        let ctx = egui::Context::default();
        let wide = row_at(&ctx, 400.0, 0.0);
        row_at(&ctx, 400.0, 0.5);
        // Narrow: the slider moves down and left over several frames.
        let mut path = Vec::new();
        for i in 0..=20 {
            path.push(row_at(&ctx, 200.0, 1.0 + i as f64 / 60.0));
        }
        let end = row_at(&ctx, 200.0, 2.0);
        assert!(end.left() < wide.left() - 50.0, "it ends under the label");
        assert!(end.top() > wide.top() + 10.0);
        let between = path
            .iter()
            .filter(|r| r.left() > end.left() + 5.0 && r.left() < wide.left() - 5.0)
            .count();
        assert!(between >= 4, "glides over frames, not one jump: {between}");
        for w in path.windows(2) {
            assert!(w[1].left() <= w[0].left() + 0.5, "never moves back");
        }
    }

    #[test]
    fn a_layout_holds_near_its_breakpoint() {
        let ctx = egui::Context::default();
        let key = egui::Id::unique("test-breakpoint");
        assert!(past(&ctx, key, 300.0, 250.0));
        // Just under: holds (a scrollbar appearing can't flip it).
        assert!(past(&ctx, key, 246.0, 250.0));
        assert!(!past(&ctx, key, 240.0, 250.0));
        // Just over: holds the other way.
        assert!(!past(&ctx, key, 254.0, 250.0));
        assert!(past(&ctx, key, 260.0, 250.0));
    }
}
