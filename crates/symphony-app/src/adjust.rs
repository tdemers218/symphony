//! Hold a letter over the Drawing or Camera view and turn the scroll wheel
//! (or drag, which suits a pen) to change a value: brush size, smoothing,
//! the colour's hue, saturation, lightness and opacity, the view's zoom
//! and rotation, or the frame. Symphony profile only (DESIGN §11.1).
//!
//! A held key doesn't fire its usual shortcut: tapping S still picks
//! Select, but the tool changes when the key comes back up, and only if the
//! key wasn't used to adjust something.
//!
//! Colour changes make a **new** colour, like the quick picker (Q): each
//! hold starts one from the current colour, so art already painted never
//! changes.

use eframe::egui::{self, Key};
use symphony_core::colour::Oklch;
use symphony_core::id::Id;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjust {
    Size,
    Smoothing,
    Hue,
    Saturation,
    Lightness,
    Opacity,
    Zoom,
    Rotate,
    Frame,
}

/// The keys, chosen to read as the value's name (W for width). Each is a
/// plain letter with no modifier. Not B: a held tool key keeps its drag
/// for drawing and sizes the tool with the wheel instead (tool_hold.rs).
pub const KEYS: [(Key, Adjust); 9] = [
    (Key::W, Adjust::Size),
    (Key::M, Adjust::Smoothing),
    (Key::H, Adjust::Hue),
    (Key::S, Adjust::Saturation),
    (Key::L, Adjust::Lightness),
    (Key::O, Adjust::Opacity),
    (Key::Z, Adjust::Zoom),
    (Key::R, Adjust::Rotate),
    (Key::F, Adjust::Frame),
];

impl Adjust {
    pub fn name(self) -> &'static str {
        match self {
            Adjust::Size => "Size",
            Adjust::Smoothing => "Smoothing",
            Adjust::Hue => "Hue",
            Adjust::Saturation => "Saturation",
            Adjust::Lightness => "Lightness",
            Adjust::Opacity => "Opacity",
            Adjust::Zoom => "Zoom",
            Adjust::Rotate => "Rotation",
            Adjust::Frame => "Frame",
        }
    }

    /// What it changes, as the manual says it (the page is generated in a
    /// test, manual_shortcuts.rs).
    #[cfg(test)]
    pub fn description(self) -> &'static str {
        match self {
            Adjust::Size => "The current tool's size",
            Adjust::Smoothing => "The current tool's smoothing",
            Adjust::Hue => "Hue: makes a new colour from the current one",
            Adjust::Saturation => "Saturation: makes a new colour from the current one",
            Adjust::Lightness => "Lightness: makes a new colour from the current one",
            Adjust::Opacity => "Opacity: makes a new colour from the current one",
            Adjust::Zoom => "Zoom, around the pointer",
            Adjust::Rotate => "Rotate the view",
            Adjust::Frame => "Go forward or back through the frames",
        }
    }

    pub fn is_colour(self) -> bool {
        matches!(
            self,
            Adjust::Hue | Adjust::Saturation | Adjust::Lightness | Adjust::Opacity
        )
    }
}

/// The adjust key held now, if any: one of [`KEYS`], with no modifier,
/// and not while typing.
pub fn held(ctx: &egui::Context) -> Option<Adjust> {
    if let Some(shot) = shot_held() {
        return Some(shot);
    }
    if ctx.text_edit_focused() {
        return None;
    }
    ctx.input(|i| {
        if i.modifiers.any() {
            return None;
        }
        KEYS.iter()
            .find(|(key, _)| i.key_down(*key))
            .map(|(_, a)| *a)
    })
}

/// Whether `key` is an adjust key (its tap waits for the key to come up).
pub fn is_key(key: Key) -> bool {
    KEYS.iter().any(|(k, _)| *k == key)
}

fn used_id() -> egui::Id {
    egui::Id::unique("adjust-used")
}

/// Something was adjusted during this hold, so the key's tap is off.
pub fn mark_used(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(used_id(), true));
}

/// Forget (and return) whether the last hold adjusted anything.
pub fn take_used(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(used_id()))
        .unwrap_or(false)
}

/// Whether this hold has adjusted anything yet.
pub fn used(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(used_id())).unwrap_or(false)
}

/// A colour being adjusted: the swatch this hold made, and the colour as
/// set (kept in OKLCH so going out of the screen's range and back keeps
/// the hue).
#[derive(Clone, Copy, Debug)]
pub struct ColourRun {
    pub made: Id,
    pub lch: Oklch,
    pub alpha: f32,
}

fn run_id() -> egui::Id {
    egui::Id::unique("adjust-colour-run")
}

pub fn colour_run(ctx: &egui::Context) -> Option<ColourRun> {
    ctx.data(|d| d.get_temp::<ColourRun>(run_id()))
}

pub fn set_colour_run(ctx: &egui::Context, run: ColourRun) {
    ctx.data_mut(|d| d.insert_temp(run_id(), run));
}

/// The colour hold ended: the run's swatch, to name.
pub fn end_colour_run(ctx: &egui::Context) -> Option<ColourRun> {
    let run = colour_run(ctx);
    ctx.data_mut(|d| d.remove::<ColourRun>(run_id()));
    run
}

/// Screenshot mode: SYMPHONY_SHOT_ADJUST=<letter> acts as if it's held
/// (over the view's centre, as screenshots have no pointer).
pub fn shot_held() -> Option<Adjust> {
    static HELD: std::sync::OnceLock<Option<Adjust>> = std::sync::OnceLock::new();
    *HELD.get_or_init(|| {
        let letter = std::env::var("SYMPHONY_SHOT_ADJUST").ok()?;
        std::env::var_os("SYMPHONY_SCREENSHOT")?;
        KEYS.iter()
            .find(|(k, _)| k.symbol_or_name().eq_ignore_ascii_case(&letter))
            .map(|(_, a)| *a)
    })
}

/// A shortcut tapped on an adjust key, waiting for the key to come up
/// (held, the key adjusts instead).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tap<A> {
    pub action: A,
    pub key: Key,
}

/// Start waiting on `key`'s tap, unless one is already waiting (key repeats
/// while it's held land here too).
pub fn defer<A>(ctx: &egui::Context, waiting: &mut Option<Tap<A>>, action: A, key: Key) {
    if waiting.is_none() {
        take_used(ctx);
        *waiting = Some(Tap { action, key });
    }
}

/// The waiting tap's action once its key is up, if the hold didn't adjust
/// anything. Leaving the window while holding drops it: the key never came
/// up here, so it wasn't a tap.
pub fn settle<A>(ctx: &egui::Context, waiting: &mut Option<Tap<A>>) -> Option<A> {
    let tap = waiting.as_ref()?;
    let (down, focused) = ctx.input(|i| {
        let left = i
            .events
            .iter()
            .any(|e| matches!(e, egui::Event::WindowFocused(false)));
        (i.key_down(tap.key), i.focused && !left)
    });
    if focused && down {
        return None;
    }
    let tap = waiting.take()?;
    let used = take_used(ctx);
    (focused && !used).then_some(tap.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame with these events; what `settle` gave.
    fn frame(
        ctx: &egui::Context,
        waiting: &mut Option<Tap<u8>>,
        events: Vec<egui::Event>,
        during: impl FnOnce(&egui::Context, &mut Option<Tap<u8>>),
    ) -> Option<u8> {
        let mut out = None;
        let mut during = Some(during);
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                // run_ui can pass twice; keep what the first pass gave.
                out = out.or(settle(ui.ctx(), waiting));
                if let Some(f) = during.take() {
                    f(ui.ctx(), waiting);
                }
            },
        );
        output.textures_delta.clear();
        out
    }

    fn key(pressed: bool, repeat: bool) -> egui::Event {
        egui::Event::Key {
            key: Key::B,
            physical_key: None,
            pressed,
            repeat,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn press(ctx: &egui::Context, w: &mut Option<Tap<u8>>) {
        frame(ctx, w, vec![key(true, false)], |ctx, w| {
            defer(ctx, w, 7, Key::B)
        });
    }

    #[test]
    fn a_tap_runs_when_the_key_comes_up() {
        let (ctx, mut w) = (egui::Context::default(), None);
        press(&ctx, &mut w);
        assert_eq!(frame(&ctx, &mut w, vec![], |_, _| {}), None, "still held");
        assert_eq!(
            frame(&ctx, &mut w, vec![key(false, false)], |_, _| {}),
            Some(7)
        );
        assert_eq!(w, None);
    }

    #[test]
    fn key_repeats_while_held_run_it_once() {
        let (ctx, mut w) = (egui::Context::default(), None);
        press(&ctx, &mut w);
        for _ in 0..5 {
            let out = frame(&ctx, &mut w, vec![key(true, true)], |ctx, w| {
                defer(ctx, w, 7, Key::B)
            });
            assert_eq!(out, None);
        }
        assert_eq!(
            frame(&ctx, &mut w, vec![key(false, false)], |_, _| {}),
            Some(7)
        );
        assert_eq!(frame(&ctx, &mut w, vec![], |_, _| {}), None);
    }

    #[test]
    fn a_hold_that_adjusted_runs_nothing() {
        let (ctx, mut w) = (egui::Context::default(), None);
        press(&ctx, &mut w);
        frame(&ctx, &mut w, vec![], |ctx, _| mark_used(ctx));
        assert_eq!(
            frame(&ctx, &mut w, vec![key(false, false)], |_, _| {}),
            None
        );
        // The next tap isn't spoiled by the last hold.
        press(&ctx, &mut w);
        assert_eq!(
            frame(&ctx, &mut w, vec![key(false, false)], |_, _| {}),
            Some(7)
        );
    }

    #[test]
    fn leaving_the_window_mid_hold_drops_the_tap() {
        let (ctx, mut w) = (egui::Context::default(), None);
        press(&ctx, &mut w);
        let out = frame(
            &ctx,
            &mut w,
            vec![egui::Event::WindowFocused(false)],
            |_, _| {},
        );
        assert_eq!(out, None);
        assert_eq!(w, None);
    }
}
