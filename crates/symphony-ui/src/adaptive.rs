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

/// How far `ui` is indented in the current scope, if it's in one.
fn indent(ui: &egui::Ui) -> Option<(egui::Id, f32)> {
    SCOPE
        .with(|s| s.get())
        .map(|(id, left)| (id, (ui.max_rect().left() - left).max(0.0)))
}

/// Where in the current scope `ui` sits, as a key for remembering a
/// layout choice there: the view, how far it's indented, and what.
fn scope_key(ui: &egui::Ui, what: &str) -> Option<egui::Id> {
    indent(ui).map(|(id, indent)| id.with((what, (indent / 4.0).round() as i32)))
}

/// The width a layout choice is made from. A section's small indent
/// counts as the view's own width, so a whole view changes layout at
/// once, as an iPhone changes size class, instead of section by section;
/// a column further in decides for itself.
fn deciding_width(ui: &egui::Ui) -> f32 {
    let width = ui.available_width();
    match indent(ui) {
        Some((_, indent)) if indent <= 48.0 => width + indent,
        _ => width,
    }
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
    let width = deciding_width(ui);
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

/// Where to draw something whose place is `target` in a layout named by
/// `mode`: when the layout changes, it glides and resizes there on the
/// Reflow spring (following the target if that keeps moving); otherwise
/// it sits exactly at `target`, so a live resize never lags behind the
/// pointer. Input should use `target` (D9.2).
pub fn morph_rect(ctx: &egui::Context, key: egui::Id, target: egui::Rect, mode: u64) -> egui::Rect {
    let now = ctx.input(|i| i.time);
    let seen = ctx.data(|d| d.get_temp::<(u64, f64)>(key));
    let since = match seen {
        Some((m, at)) if m == mode => at,
        Some(_) => {
            ctx.data_mut(|d| d.insert_temp(key, (mode, now)));
            now
        }
        None => {
            ctx.data_mut(|d| d.insert_temp(key, (mode, f64::NEG_INFINITY)));
            f64::NEG_INFINITY
        }
    };
    let parts = [target.min.x, target.min.y, target.width(), target.height()];
    let ids = ["x", "y", "w", "h"].map(|k| key.with(k));
    let moving = now - since < Motion::Reflow.seconds();
    let got: Vec<f32> = ids
        .iter()
        .zip(parts)
        .map(|(&id, v)| {
            if moving {
                motion::value(ctx, id, v, Motion::Reflow)
            } else {
                motion::jump(ctx, id, v);
                v
            }
        })
        .collect();
    egui::Rect::from_min_size(egui::pos2(got[0], got[1]), egui::vec2(got[2], got[3]))
}

/// `value`, but only moving while a layout (`mode`) has just changed; at
/// other times it's `target` at once, so it follows a live resize.
pub fn morph_value(ctx: &egui::Context, key: egui::Id, target: f32, mode: u64) -> f32 {
    morph_rect(
        ctx,
        key,
        egui::Rect::from_min_size(egui::pos2(target, 0.0), egui::vec2(1.0, 1.0)),
        mode,
    )
    .min
    .x
}

/// Draw `add` so that when its `mode` changes it cross-fades into the new
/// layout instead of popping (a hint shortening, choices stacking). Only
/// `add` fades; what comes after is untouched.
pub fn crossfade<R>(
    ui: &mut egui::Ui,
    key: egui::Id,
    mode: u64,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.scope(|ui| {
        fade_on_change(ui, key, mode);
        add(ui)
    })
    .inner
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
            motion::start(&ctx, key.with("fade"), 0.15);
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
        let width = deciding_width(ui);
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
    ui.ctx()
        .data_mut(|d| d.insert_temp(key, if wide { 1.0f32 } else { 0.0 }));
    let t = reflow(ui.ctx(), key.with("t"), wide);
    if t > 0.0 && t < 1.0 {
        return gliding_columns(ui, key, t, left_width, state, left, right);
    }
    // Settled: draw where the motion is, which on the frame the target
    // changes is still the old layout.
    let wide = t >= 1.0;
    if !wide {
        let top = ui.cursor().top();
        let a = left(ui, state);
        let mid = ui.cursor().top();
        let b = right(ui, state);
        let end = ui.cursor().top();
        // Their heights stacked, for the glide when the view widens, and
        // the space they take, for the glide to start from.
        ui.ctx()
            .data_mut(|d| d.insert_temp(key.with("heights"), [mid - top, end - mid]));
        motion::jump(ui.ctx(), key.with("taken"), end - top);
        return (a, b);
    }
    let ((a, b), heights) = ui
        .horizontal_top(|ui| {
            let a = ui.allocate_ui_with_layout(
                egui::vec2(left_width, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left_width);
                    left(ui, state)
                },
            );
            ui.add_space(f32::from(theme::CARD_PAD));
            let b = ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                right(ui, state)
            });
            let heights = [a.response.rect.height(), b.response.rect.height()];
            ((a.inner, b.inner), heights)
        })
        .inner;
    // Remembered for the glide when the view narrows.
    ui.ctx()
        .data_mut(|d| d.insert_temp(key.with("heights"), heights));
    motion::jump(ui.ctx(), key.with("taken"), heights[0].max(heights[1]));
    (a, b)
}

/// `columns` part way (`t`: 0 stacked .. 1 side by side). Each block
/// moves from one place to the other while the space they take resizes
/// on the same spring. The second block keeps the width it ends at, so
/// its text doesn't rewrap at every step; the first widens or narrows
/// (a list or a colour wheel, which resize smoothly). Where they pass
/// over each other mid-way, both dim a little, as a cross-fade.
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
    let wide = ctx.data(|d| d.get_temp::<f32>(key)).unwrap_or(t) > 0.5;
    let origin = ui.cursor().min;
    let full = ui.available_width();
    let gap = f32::from(theme::CARD_PAD);
    let column = left_width.min(full);
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    let left_w = lerp(full, column);
    let right_x = lerp(0.0, column + gap);
    let right_y = lerp(heights[0], 0.0);
    // The width the second block ends at.
    let right_w = if wide {
        (full - column - gap).max(40.0)
    } else {
        full
    };
    let block = |x: f32, y: f32, w: f32, h: f32| {
        egui::Rect::from_min_size(origin + egui::vec2(x, y), egui::vec2(w, h.max(1.0)))
    };
    let layout = egui::Layout::top_down(egui::Align::Min);
    // Mid-way they overlap: dim both a touch, most at the middle.
    let dip = 1.0 - 0.45 * (std::f32::consts::PI * t.clamp(0.0, 1.0)).sin();
    let mut a_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(block(0.0, 0.0, left_w, heights[0]))
            .layout(layout),
    );
    a_ui.multiply_opacity(dip);
    let a = left(&mut a_ui, state);
    let a_h = a_ui.min_rect().height();
    let mut b_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(block(right_x, right_y, right_w, heights[1]))
            .layout(layout),
    );
    b_ui.multiply_opacity(dip);
    let b = right(&mut b_ui, state);
    let b_h = b_ui.min_rect().height();
    ctx.data_mut(|d| d.insert_temp(key.with("heights"), [a_h, b_h]));
    // The space below follows on the same spring, from what it was.
    let target = if wide { a_h.max(b_h) } else { a_h + b_h };
    let taken = motion::value(&ctx, key.with("taken"), target, Motion::Reflow);
    ui.allocate_rect(
        egui::Rect::from_min_size(origin, egui::vec2(full, taken.max(1.0))),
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
    let short = Fit::of(ui) == Fit::Compact && text.chars().count() > 28;
    let key = ui.make_persistent_id(("adaptive-hint", text));
    crossfade(ui, key, u64::from(short), |ui| {
        if short {
            ui.add(egui::Label::new(rich).truncate())
        } else {
            ui.label(rich)
        }
    })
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

    /// One frame of two columns in a view `width` wide: where the second
    /// block is, and where whatever follows them starts.
    fn columns_at(ctx: &egui::Context, width: f32, time: f64) -> (egui::Rect, f32) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 800.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        let (mut b_rect, mut below) = (egui::Rect::NOTHING, 0.0);
        let mut out = ctx.run_ui(input, |ui| {
            scope(ui, egui::Id::unique("test-columns"), |ui| {
                let wide = Fit::of(ui) == Fit::Wide;
                columns(
                    ui,
                    wide,
                    220.0,
                    &mut (),
                    |ui, _| {
                        ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 160.0),
                            egui::Sense::hover(),
                        );
                    },
                    |ui, _| {
                        b_rect = ui
                            .allocate_exact_size(
                                egui::vec2(ui.available_width(), 90.0),
                                egui::Sense::hover(),
                            )
                            .0;
                    },
                );
                below = ui.cursor().top();
            });
        });
        out.textures_delta.clear();
        (b_rect, below)
    }

    #[test]
    fn columns_glide_into_a_stack_and_the_space_below_follows() {
        let ctx = egui::Context::default();
        columns_at(&ctx, 700.0, 0.0);
        let (side, _) = columns_at(&ctx, 700.0, 0.5);
        let mut frames = Vec::new();
        for i in 0..=40 {
            frames.push(columns_at(&ctx, 400.0, 1.0 + i as f64 / 60.0));
        }
        let (stacked, below) = columns_at(&ctx, 400.0, 3.0);
        assert!(side.left() > 200.0 && stacked.left() < 20.0);
        assert!(stacked.top() > side.top() + 100.0, "under the first block");
        assert!(below > 240.0, "the space below grew to hold both");
        // Smooth: no frame jumps far, and the space below never jumps.
        for w in frames.windows(2) {
            let (a, b) = (w[0], w[1]);
            assert!(
                (b.0.left() - a.0.left()).abs() < 60.0,
                "{:?} -> {:?}",
                a.0,
                b.0
            );
            assert!(
                (b.1 - a.1).abs() < 30.0,
                "space below jumped {} -> {}",
                a.1,
                b.1
            );
        }
        let moving = frames
            .iter()
            .filter(|(r, _)| r.left() > stacked.left() + 5.0 && r.left() < side.left() - 5.0)
            .count();
        assert!(moving >= 6, "glides over frames: {moving}");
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

#[cfg(test)]
mod morph_tests {
    use super::*;

    fn frame(ctx: &egui::Context, time: f64, target: egui::Rect, mode: u64) -> egui::Rect {
        let input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let mut got = egui::Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            got = morph_rect(ui.ctx(), egui::Id::unique("morph-test"), target, mode);
        });
        out.textures_delta.clear();
        got
    }

    #[test]
    fn a_resize_tracks_at_once_and_a_layout_change_glides() {
        let ctx = egui::Context::default();
        let r = |x: f32, w: f32| egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(w, w));
        frame(&ctx, 0.0, r(0.0, 200.0), 1);
        // Same layout, a bigger window: exactly the target, no lag.
        assert_eq!(frame(&ctx, 0.1, r(0.0, 260.0), 1), r(0.0, 260.0));
        // The layout changes: it glides over frames to the new place.
        let first = frame(&ctx, 0.2, r(300.0, 120.0), 2);
        assert!(first.min.x < 10.0, "starts where it was: {first:?}");
        let mid = frame(&ctx, 0.3, r(300.0, 120.0), 2);
        assert!(mid.min.x > 50.0 && mid.min.x < 299.0, "{mid:?}");
        let end = frame(&ctx, 1.5, r(300.0, 120.0), 2);
        assert_eq!(end, r(300.0, 120.0));
        // And settled, it tracks a resize at once again.
        assert_eq!(frame(&ctx, 1.6, r(310.0, 140.0), 2), r(310.0, 140.0));
    }
}
