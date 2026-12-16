//! The panels a phone can show (docs/plans/remote-workspace.md, Milestone
//! 2). Each one has a state, sent whenever it changes, and actions, checked
//! here on the desktop before anything happens.
//!
//! Panels describe themselves as plain data; the phone draws them. Brush
//! previews travel as the numbers behind the stroke (sizes, stencil, tips),
//! and the phone draws the same sample stroke the desktop list shows, so no
//! images are made or sent.

use serde_json::{json, Value};
use symphony_core::id::Id;
use symphony_core::stroke::Tip;

use crate::keymap::Action;
use crate::presets::{PresetTool, Presets};
use crate::search::Command;
use crate::session::{Session, Tool};

pub const TOOL_SIZE: &str = "tool-size";
pub const BRUSHES: &str = "brushes";
pub const COLOURS: &str = "colours";
pub const PLAYBACK: &str = "playback";
/// Drawing on the device (remote/draw.rs). Its state carries a picture,
/// made in the background, so `Remote::publish` sends it, not `state`.
pub const DRAW: &str = "draw";
pub const ALL: [&str; 5] = [TOOL_SIZE, BRUSHES, COLOURS, PLAYBACK, DRAW];

/// What a panel reads.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub s: &'a Session,
    pub presets: &'a Presets,
}

/// A panel's state and a fingerprint of it (same state, same number).
pub fn state(panel: &str, c: Ctx) -> Option<(u64, Value)> {
    let state = match panel {
        TOOL_SIZE => tool_size(c.s),
        BRUSHES => brushes(c),
        COLOURS => colours(c.s),
        PLAYBACK => playback(c.s),
        _ => return None,
    };
    Some((fingerprint(&state.to_string()), state))
}

pub fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A device acted in a panel. Simple edits happen here; anything the
/// desktop's commands already do comes back as that command, so a phone
/// does exactly what the menu or search would.
pub fn act(panel: &str, action: &Value, s: &mut Session, presets: &Presets) -> Option<Command> {
    match panel {
        BRUSHES => {
            let name = action.get("pick")?.as_str()?;
            let pencil = s.tool == Tool::Pencil;
            let tool = if pencil {
                PresetTool::Pencil
            } else {
                PresetTool::Brush
            };
            presets
                .list(tool)
                .iter()
                .any(|p| p.name == name)
                .then(|| Command::UsePreset {
                    pencil,
                    name: name.to_owned(),
                })
        }
        COLOURS => {
            let id = Id(action.get("swatch")?.as_u64()?);
            s.doc.palette.get(id)?;
            match action.get("rgba").and_then(Value::as_array) {
                Some(rgba) => {
                    let mut c = [0u8; 4];
                    for (out, v) in c.iter_mut().zip(rgba) {
                        *out = v.as_u64()?.min(255) as u8;
                    }
                    (rgba.len() == 4).then_some(())?;
                    s.swatch = id;
                    // Merged into one undo step while it's the same swatch.
                    s.set_swatch(id, c);
                    None
                }
                None => Some(Command::SelectSwatch(id)),
            }
        }
        PLAYBACK => {
            if let Some(f) = action.get("frame").and_then(Value::as_u64) {
                return Some(Command::GoToFrame((f as u32).clamp(1, s.length())));
            }
            let a = match action.get("do")?.as_str()? {
                "play" => Action::PlayPause,
                "first" => Action::FirstFrame,
                "previous" => Action::PrevFrame,
                "next" => Action::NextFrame,
                "last" => Action::LastFrame,
                "start" => Action::SetPlayStart,
                "end" => Action::SetPlayEnd,
                "whole" => Action::ClearPlayRange,
                "loop" => Action::ToggleLoop,
                _ => return None,
            };
            Some(Command::Action(a))
        }
        _ => None,
    }
}

/// Tools whose size the tool-size panel sets.
pub fn sized(tool: Tool) -> bool {
    matches!(tool, Tool::Brush | Tool::Pencil | Tool::Eraser | Tool::Line)
}

/// The tool, its size, and the slider's range.
fn tool_size(s: &Session) -> Value {
    let tool = s.tool;
    let size = match tool {
        Tool::Pencil => s.pencil.max_width,
        Tool::Eraser => s.eraser.max_width,
        _ => s.brush.max_width,
    };
    json!({
        "tool": format!("{tool:?}"),
        "size": size,
        "min": if tool == Tool::Eraser { 1.0 } else { 0.5 },
        "max": crate::views::panels::MAX_TOOL_SIZE,
        "enabled": sized(tool),
    })
}

/// The presets of the Pencil when it's the tool, else the Brush's (the
/// same list Tool Properties shows), with what's needed to draw each
/// sample stroke.
fn brushes(c: Ctx) -> Value {
    let s = c.s;
    let pencil = s.tool == Tool::Pencil;
    let (tool, settings) = if pencil {
        (PresetTool::Pencil, s.pencil)
    } else {
        (PresetTool::Brush, s.brush)
    };
    let list = if pencil {
        c.presets.list(tool).clone()
    } else {
        crate::views::panels::presets_for_kind(
            c.presets.list(tool),
            crate::views::panels::brush_kind(s),
        )
    };
    let current = c.presets.current(tool);
    let changed = current.is_some_and(|name| {
        !c.presets
            .list(tool)
            .iter()
            .any(|p| p.name == name && p.settings == settings)
    });
    let sample = |b: &crate::session::BrushSettings| {
        json!({
            "min": b.min_width,
            "max": b.max_width,
            "stencil": if pencil { b.stencil.map(|st| st.to_vec()) } else { None },
            "round": [!pencil || b.tips.start == Tip::Round, !pencil || b.tips.end == Tip::Round],
            "textured": !pencil && b.texture.is_some(),
        })
    };
    let presets: Vec<Value> = list
        .iter()
        .map(|p| {
            let mut v = sample(&p.settings);
            v["name"] = json!(p.name);
            v
        })
        .collect();
    json!({
        "tool": if pencil { "Pencil" } else { "Brush" },
        "active": matches!(s.tool, Tool::Brush | Tool::Pencil),
        "current": current,
        "changed": changed,
        // The big preview: the settings in use, with the pen pressure
        // response (the list's samples use plain pressure, as the app's).
        "now": sample(&settings),
        "gamma": s.pressure_gamma,
        "ink": s.doc.swatch_rgba(s.swatch),
        "stage": s.colours.stage,
        "presets": presets,
    })
}

fn colours(s: &Session) -> Value {
    let swatches: Vec<Value> = s
        .doc
        .palette
        .swatches
        .iter()
        .map(|sw| {
            json!({
                "id": sw.id.0,
                "name": sw.name,
                "rgba": sw.rgba(),
                "protected": sw.protected,
            })
        })
        .collect();
    json!({
        "palette": s.doc.palette.name,
        "current": s.swatch.0,
        "swatches": swatches,
    })
}

fn playback(s: &Session) -> Value {
    json!({
        "frame": s.frame,
        "length": s.length(),
        "playing": s.playing,
        "range": s.play_range.map(|(a, b)| [a, b]),
        "loop": s.loop_playback,
        "fps": s.doc.settings.fps,
    })
}

/// Search results a phone may run. Some only make sense at the computer
/// (they open a file dialog, a browser or the updater) and are left out.
pub fn phone_can_run(cmd: &Command) -> bool {
    use crate::search::Setting;
    let desk_only = matches!(
        cmd,
        Command::Action(
            Action::Open | Action::Import | Action::SaveAs | Action::Search | Action::NewScene
        ) | Command::OpenManual(..)
            | Command::OpenExport(_)
            | Command::OpenPreferences
            | Command::UpdateApp
            | Command::UndoThrough(_)
            | Command::Setting(Setting::ConnectDevice)
    );
    !desk_only && !picks_screen(cmd)
}

#[cfg(target_os = "macos")]
fn picks_screen(cmd: &Command) -> bool {
    matches!(cmd, Command::PickScreenColour)
}

#[cfg(not(target_os = "macos"))]
fn picks_screen(_: &Command) -> bool {
    false
}

/// Results that change a lot at once, or can't be undone, ask "Are you
/// sure?" on the phone first, and the desktop runs them only when it says
/// so.
pub fn needs_confirm(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Action(Action::Delete | Action::Cut)
            | Command::ResetWorkspace
            | Command::Setting(
                crate::search::Setting::ProfileHarmony | crate::search::Setting::ProfileSymphony
            )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_preset_is_current_and_unchanged() {
        let mut s = Session::new_scene();
        s.tool = Tool::Brush;
        let mut presets = Presets::default();
        let Some(Command::UsePreset { name, .. }) =
            act(BRUSHES, &json!({ "pick": "Inking" }), &mut s, &presets)
        else {
            panic!("a preset command");
        };
        // What the app does with the command (main.rs run_command).
        let p = presets
            .brush
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .clone();
        crate::views::panels::apply_preset(&mut s, p.settings);
        presets.set_current(PresetTool::Brush, Some(name));
        let (_, state) = state(
            BRUSHES,
            Ctx {
                s: &s,
                presets: &presets,
            },
        )
        .unwrap();
        assert_eq!(state["current"], "Inking");
        assert_eq!(state["changed"], false);
    }

    #[test]
    fn a_colour_drag_is_one_undo_step_and_unknown_colours_do_nothing() {
        let mut s = Session::new_scene();
        let presets = Presets::default();
        let id = s.doc.palette.swatches[2].id;
        let before = s.history.undo_len();
        for g in [10, 60, 120] {
            let action = json!({ "swatch": id.0, "rgba": [200, g, 40, 255] });
            assert_eq!(act(COLOURS, &action, &mut s, &presets), None);
        }
        assert_eq!(s.doc.swatch_rgba(id), [200, 120, 40, 255]);
        assert_eq!(s.swatch, id);
        assert_eq!(s.history.undo_len(), before + 1);
        let nowhere = json!({ "swatch": 999_999, "rgba": [0, 0, 0, 255] });
        assert_eq!(act(COLOURS, &nowhere, &mut s, &presets), None);
        assert_eq!(
            act(COLOURS, &json!({ "swatch": 999_999 }), &mut s, &presets),
            None
        );
    }

    #[test]
    fn playback_runs_the_desktops_commands_and_frames_stay_in_the_scene() {
        let mut s = Session::new_scene();
        let presets = Presets::default();
        let go = act(PLAYBACK, &json!({ "frame": 100_000 }), &mut s, &presets);
        assert_eq!(go, Some(Command::GoToFrame(s.length())));
        let play = act(PLAYBACK, &json!({ "do": "play" }), &mut s, &presets);
        assert_eq!(play, Some(Command::Action(Action::PlayPause)));
        assert_eq!(
            act(PLAYBACK, &json!({ "do": "format" }), &mut s, &presets),
            None
        );
        assert_eq!(
            act("files", &json!({ "do": "play" }), &mut s, &presets),
            None
        );
    }

    #[test]
    fn a_phone_cant_open_files_and_must_confirm_deleting() {
        assert!(!phone_can_run(&Command::Action(Action::Open)));
        assert!(!phone_can_run(&Command::UpdateApp));
        assert!(phone_can_run(&Command::Action(Action::Delete)));
        assert!(needs_confirm(&Command::Action(Action::Delete)));
        assert!(!needs_confirm(&Command::Action(Action::NextFrame)));
    }
}
