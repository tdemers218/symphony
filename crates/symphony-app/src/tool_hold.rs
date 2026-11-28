//! Hold a tool's key to use it for a moment (Symphony profile, DESIGN
//! §11.1): pressing E picks the Eraser straight away; tap it and the Eraser
//! stays, hold it (past [`HOLD`], or draw while it's down) and letting go
//! goes back to the tool you had.
//!
//! - A stroke still going when the key comes up finishes first.
//! - Holds nest: hold E, then hold X, let go of X and you're on the Eraser;
//!   let go of E and you're back where you started, in either order.
//! - Picking another tool during the hold (a toolbar click) wins: letting go
//!   changes nothing.
//! - Leaving the window ends every hold, as egui forgets held keys then.
//! - While the key is down over the Drawing or Camera view, the scroll
//!   wheel sizes the tool (the drag still draws): hold B and scroll for the
//!   brush size, hold E and scroll for the eraser's. Resizing counts as
//!   using the tool, so letting go goes back.

use eframe::egui::{self, Key};

/// Held at least this long (seconds), the tool is temporary.
pub const HOLD: f64 = 0.4;

fn down_id() -> egui::Id {
    egui::Id::unique("tool-hold-key-down")
}

fn resized_id() -> egui::Id {
    egui::Id::unique("tool-hold-resized")
}

/// Whether a tool's key is held right now (the canvas reads it to size
/// the tool with the wheel).
pub fn key_down(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(down_id())).unwrap_or(false)
}

fn set_key_down(ctx: &egui::Context, down: bool) {
    if key_down(ctx) != down {
        ctx.data_mut(|d| d.insert_temp(down_id(), down));
    }
}

/// The held tool was resized: the hold is temporary.
pub fn mark_resized(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(resized_id(), true));
}

#[derive(Clone, Copy, Debug)]
struct Hold<T> {
    key: Key,
    /// The tool to go back to.
    previous: T,
    /// The tool the key picked.
    set: T,
    since: f64,
    /// Something was drawn (the pointer went down) during the hold.
    used: bool,
}

#[derive(Clone, Debug)]
pub struct Holds<T>(Vec<Hold<T>>);

impl<T> Default for Holds<T> {
    fn default() -> Self {
        Holds(Vec::new())
    }
}

impl<T: Copy + PartialEq> Holds<T> {
    /// Whether `key` is being held for a tool (its key repeats change
    /// nothing).
    pub fn holding(&self, key: Key) -> bool {
        self.0.iter().any(|h| h.key == key)
    }

    /// `key` was pressed and picked `set`, replacing `previous`.
    pub fn begin(&mut self, ctx: &egui::Context, key: Key, previous: T, set: T) {
        if self.holding(key) {
            return;
        }
        let (since, used) = ctx.input(|i| (i.time, i.pointer.any_down()));
        self.0.push(Hold {
            key,
            previous,
            set,
            since,
            used,
        });
        set_key_down(ctx, true);
    }

    /// Call every frame with the tool now; returns the tool to go back to
    /// when a temporary hold ends.
    pub fn update(&mut self, ctx: &egui::Context, current: T) -> Option<T> {
        let resized = ctx
            .data_mut(|d| d.remove_temp::<bool>(resized_id()))
            .unwrap_or(false);
        if self.0.is_empty() {
            set_key_down(ctx, false);
            return None;
        }
        let (now, focused, drawing) = ctx.input(|i| {
            let left = i
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::WindowFocused(false)));
            (i.time, i.focused && !left, i.pointer.any_down())
        });
        let down = |key| ctx.input(|i| i.key_down(key));
        for h in &mut self.0 {
            h.used |= drawing || resized;
        }
        let mut current = current;
        let mut restore = None;
        let mut i = 0;
        while i < self.0.len() {
            let h = self.0[i];
            if focused && down(h.key) {
                i += 1;
                continue;
            }
            let temporary = h.used || now - h.since >= HOLD;
            if i + 1 == self.0.len() {
                if temporary && focused && drawing {
                    // Let the stroke finish with the tool it started with.
                    break;
                }
                self.0.pop();
                if temporary && current == h.set {
                    current = h.previous;
                    restore = Some(h.previous);
                }
                // The hold under it may have ended while this one was on top.
                i = 0;
                continue;
            }
            // A later hold sits on top: it now goes back to where this one
            // would have (a tap leaves its tool as the one to go back to).
            self.0.remove(i);
            if temporary {
                self.0[i].previous = h.previous;
            }
        }
        set_key_down(ctx, focused && self.0.iter().any(|h| down(h.key)));
        restore
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig {
        ctx: egui::Context,
        holds: Holds<char>,
        tool: char,
        time: f64,
    }

    impl Rig {
        fn new() -> Self {
            Rig {
                ctx: egui::Context::default(),
                holds: Holds::default(),
                tool: 'b',
                time: 0.0,
            }
        }

        /// One frame `dt` seconds on, with these events. `press` picks a
        /// tool the way the shortcut loop does.
        fn frame(&mut self, dt: f64, events: Vec<egui::Event>, press: Option<(Key, char)>) {
            self.time += dt;
            let mut output = self.ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    time: Some(self.time),
                    ..Default::default()
                },
                |_| {},
            );
            output.textures_delta.clear();
            // The app's order: settle holds, then run this frame's shortcuts.
            if let Some(back) = self.holds.update(&self.ctx, self.tool) {
                self.tool = back;
            }
            if let Some((key, tool)) = press {
                if !self.holds.holding(key) {
                    self.holds.begin(&self.ctx, key, self.tool, tool);
                    self.tool = tool;
                }
            }
        }

        fn down(&mut self, dt: f64, key: Key, tool: char) {
            self.frame(dt, vec![key_event(key, true)], Some((key, tool)));
        }

        fn up(&mut self, dt: f64, key: Key) {
            self.frame(dt, vec![key_event(key, false)], None);
        }
    }

    fn key_event(key: Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn pointer(pressed: bool) -> Vec<egui::Event> {
        let pos = egui::pos2(50.0, 50.0);
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn a_tap_keeps_the_new_tool() {
        let mut r = Rig::new();
        r.down(0.1, Key::E, 'e');
        assert_eq!(r.tool, 'e', "picked on the press");
        r.up(0.1, Key::E);
        r.frame(0.1, vec![], None);
        assert_eq!(r.tool, 'e');
    }

    #[test]
    fn a_long_hold_goes_back_on_release() {
        let mut r = Rig::new();
        r.down(0.1, Key::E, 'e');
        r.frame(0.5, vec![], None);
        assert_eq!(r.tool, 'e', "held");
        r.up(0.1, Key::E);
        assert_eq!(r.tool, 'b');
    }

    #[test]
    fn drawing_during_a_short_hold_makes_it_temporary() {
        let mut r = Rig::new();
        r.down(0.05, Key::E, 'e');
        r.frame(0.05, pointer(true), None);
        r.frame(0.05, pointer(false), None);
        r.up(0.05, Key::E);
        assert_eq!(r.tool, 'b');
    }

    #[test]
    fn a_stroke_still_going_finishes_first() {
        let mut r = Rig::new();
        r.down(0.1, Key::E, 'e');
        r.frame(0.1, pointer(true), None);
        r.up(0.1, Key::E);
        assert_eq!(r.tool, 'e', "still erasing");
        r.frame(0.1, pointer(false), None);
        r.frame(0.02, vec![], None);
        assert_eq!(r.tool, 'b');
    }

    #[test]
    fn picking_another_tool_during_the_hold_wins() {
        let mut r = Rig::new();
        r.down(0.1, Key::E, 'e');
        r.frame(0.5, vec![], None);
        r.tool = 'p'; // A toolbar click.
        r.up(0.1, Key::E);
        assert_eq!(r.tool, 'p');
    }

    #[test]
    fn holds_nest_in_either_order() {
        // Inner first.
        let mut r = Rig::new();
        r.down(0.1, Key::E, 'e');
        r.down(0.5, Key::X, 'x');
        r.frame(0.5, vec![], None);
        r.up(0.1, Key::X);
        assert_eq!(r.tool, 'e');
        r.up(0.1, Key::E);
        assert_eq!(r.tool, 'b');
        // Outer first: letting go of X then goes all the way back.
        let mut r = Rig::new();
        r.down(0.1, Key::E, 'e');
        r.down(0.5, Key::X, 'x');
        r.frame(0.5, vec![], None);
        r.up(0.1, Key::E);
        assert_eq!(r.tool, 'x', "X is still held");
        r.up(0.1, Key::X);
        assert_eq!(r.tool, 'b');
    }

    #[test]
    fn key_repeats_dont_restart_the_hold() {
        let mut r = Rig::new();
        r.down(0.1, Key::E, 'e');
        for _ in 0..10 {
            let repeat = egui::Event::Key {
                key: Key::E,
                physical_key: None,
                pressed: true,
                repeat: true,
                modifiers: egui::Modifiers::NONE,
            };
            r.frame(0.05, vec![repeat], Some((Key::E, 'e')));
        }
        r.up(0.05, Key::E);
        assert_eq!(r.tool, 'b', "held for half a second in all");
    }

    #[test]
    fn resizing_during_a_short_hold_makes_it_temporary() {
        let mut r = Rig::new();
        r.down(0.05, Key::E, 'e');
        assert!(key_down(&r.ctx));
        mark_resized(&r.ctx);
        r.frame(0.05, vec![], None);
        r.up(0.05, Key::E);
        assert_eq!(r.tool, 'b');
        assert!(!key_down(&r.ctx));
    }

    #[test]
    fn leaving_the_window_ends_a_hold() {
        let mut r = Rig::new();
        r.down(0.1, Key::E, 'e');
        r.frame(0.5, vec![egui::Event::WindowFocused(false)], None);
        assert_eq!(r.tool, 'b');
    }
}
