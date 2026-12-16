//! The code node's editor (docs/manual/nodes.md, Code nodes): a window
//! over the app with the tools a code editor needs for Symphony's
//! GLSL-style language: colours by kind of word, line numbers, the
//! mistake underlined, completion, help for the name or call under the
//! cursor, Enter and `}` that indent, Tab and Shift+Tab, Cmd+/ to comment,
//! Tidy, and an Insert menu of every built-in.
//!
//! Code that runs applies itself a moment after typing stops (one undo
//! step each time); code with a mistake shows where, and the node keeps
//! its last working code.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, text::LayoutJob, text_selection::CCursorRange, Key, Modifiers};
use symphony_code::tools::{self, Kind};
use symphony_core::graph::NodeKind;
use symphony_core::history::Edit;
use symphony_core::motion::MotionKind;
use symphony_ui::theme;

use crate::session::{CodeTarget, Session};

/// Code reads best a little larger than the interface's small text.
fn font() -> egui::FontId {
    egui::FontId::monospace(theme::SIZE_BODY)
}

/// Completion suggestions shown at once.
const SHOWN: usize = 8;

/// What the editor holds between frames.
#[derive(Clone, Default)]
struct EditorText {
    text: String,
    /// The node's source this text last matched.
    synced: String,
    edited_at: Option<f64>,
    popup: Option<Popup>,
    /// A line under the toolbar after an Other tools action.
    note: Option<String>,
    /// The folder an agent works on this node in, while it's watched.
    folder: Option<Folder>,
}

/// A folder holding this node's code for a coding agent: node.glsl,
/// AGENTS.md (the guide) and input.png. Symphony watches node.glsl and
/// takes each saved version.
#[derive(Clone)]
struct Folder {
    path: PathBuf,
    /// node.glsl's text after it changed on disk.
    incoming: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
}

impl Folder {
    fn file(&self) -> PathBuf {
        self.path.join("node.glsl")
    }
}

/// The completion list, while it's open.
#[derive(Clone)]
struct Popup {
    selected: usize,
    /// Opened with Ctrl+Space: suggests before anything is typed.
    asked: bool,
    /// The cursor it opened for; moving away closes it.
    at: usize,
}

fn colour(kind: Kind) -> egui::Color32 {
    match kind {
        Kind::Comment => theme::TEXT_DISABLED,
        Kind::Number => theme::ACCENT_TIME,
        Kind::Keyword => theme::FUNCTION_SCALE_X,
        Kind::Type => theme::FUNCTION_ANGLE,
        Kind::Function => theme::ACCENT_SELECT,
        Kind::Value => theme::FUNCTION_Y,
        Kind::Uniform => theme::FUNCTION_SCALE_Y,
        Kind::Name | Kind::Punct => theme::TEXT_PRIMARY,
    }
}

fn byte_of(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(i, _)| i)
}

fn char_of(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// Where a compile error points, as a byte offset.
fn error_at(text: &str, e: &symphony_code::Error) -> usize {
    let start = text
        .split_inclusive('\n')
        .take(e.line.saturating_sub(1))
        .map(str::len)
        .sum::<usize>();
    let line = &text[start.min(text.len())..];
    start + byte_of(line, e.column.saturating_sub(1)).min(line.find('\n').unwrap_or(line.len()))
}

/// The code in colour, with the mistake's word underlined.
fn layout(text: &str, mistake: Option<usize>) -> LayoutJob {
    let mut job = LayoutJob::default();
    let format = |kind: Kind, wrong: bool| egui::TextFormat {
        font_id: font(),
        color: colour(kind),
        underline: if wrong {
            egui::Stroke::new(1.5, theme::STATE_DANGER)
        } else {
            egui::Stroke::NONE
        },
        ..Default::default()
    };
    let mut at = 0;
    for span in tools::spans(text) {
        if span.range.start > at {
            job.append(&text[at..span.range.start], 0.0, format(Kind::Name, false));
        }
        let wrong = mistake.is_some_and(|m| span.range.contains(&m));
        job.append(&text[span.range.clone()], 0.0, format(span.kind, wrong));
        at = span.range.end;
    }
    job.append(&text[at..], 0.0, format(Kind::Name, false));
    // Code doesn't wrap: lines and their numbers stay one to one.
    job.wrap.max_width = f32::INFINITY;
    job
}

/// The selection as sorted byte offsets.
fn selection(text: &str, state: &egui::text_edit::TextEditState) -> Option<Range<usize>> {
    let r = state.cursor.char_range()?;
    let (a, b) = (r.primary.index.0, r.secondary.index.0);
    Some(byte_of(text, a.min(b))..byte_of(text, a.max(b)))
}

/// Puts an edit in the text and its selection in the text field.
fn apply(ctx: &egui::Context, id: egui::Id, ed: &mut EditorText, e: tools::Edit, now: f64) {
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let (a, b) = (
        char_of(&e.text, e.selection.start),
        char_of(&e.text, e.selection.end),
    );
    state.cursor.set_char_range(Some(CCursorRange::two(
        egui::text::CCursor::new(a),
        egui::text::CCursor::new(b),
    )));
    state.store(ctx, id);
    ed.text = e.text;
    ed.edited_at = Some(now);
    ctx.memory_mut(|m| m.request_focus(id));
}

/// The keys the editor handles itself, before the text field sees them.
fn keys(ctx: &egui::Context, id: egui::Id, ed: &mut EditorText, now: f64) {
    if !ctx.memory(|m| m.has_focus(id)) {
        ed.popup = None;
        return;
    }
    let Some(sel) =
        egui::text_edit::TextEditState::load(ctx, id).and_then(|st| selection(&ed.text, &st))
    else {
        return;
    };
    // Pasted text with ``` marks around code: keep only the code.
    let pasted = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Paste(t) if t.contains("```") => Some(t.clone()),
            _ => None,
        })
    });
    if let Some(answer) = pasted {
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
        let e = tools::Edit {
            text: symphony_code::guide::extract(&answer),
            selection: 0..0,
        };
        ed.note = Some("Took the code from the pasted text.".into());
        apply(ctx, id, ed, e, now);
        return;
    }
    let consume = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
    if consume(Modifiers::CTRL, Key::Space) {
        ed.popup = Some(Popup {
            selected: 0,
            asked: true,
            at: sel.end,
        });
        return;
    }
    if let Some(popup) = &mut ed.popup {
        if let Some((range, items)) = tools::completions(&ed.text, sel.end, popup.asked) {
            let n = items.len().min(SHOWN);
            if consume(Modifiers::NONE, Key::ArrowDown) {
                popup.selected = (popup.selected + 1) % n;
                return;
            }
            if consume(Modifiers::NONE, Key::ArrowUp) {
                popup.selected = (popup.selected + n - 1) % n;
                return;
            }
            if consume(Modifiers::NONE, Key::Escape) {
                ed.popup = None;
                return;
            }
            if consume(Modifiers::NONE, Key::Tab) || consume(Modifiers::NONE, Key::Enter) {
                let pick = &items[popup.selected.min(n - 1)];
                let e = tools::insert(&ed.text, range, &pick.insert);
                ed.popup = None;
                apply(ctx, id, ed, e, now);
                return;
            }
        }
    }
    // Most specific first: a plain Tab would also match Shift+Tab.
    let edit = if consume(Modifiers::SHIFT, Key::Tab) {
        Some(tools::dedent(&ed.text, sel))
    } else if consume(Modifiers::NONE, Key::Tab) {
        Some(tools::indent(&ed.text, sel))
    } else if consume(Modifiers::COMMAND, Key::Slash) {
        Some(tools::toggle_comment(&ed.text, sel))
    } else if consume(Modifiers::NONE, Key::Enter) {
        Some(tools::newline(&ed.text, sel))
    } else if sel.is_empty() && typed(ctx, "}") {
        tools::close_brace(&ed.text, sel.start).inspect(|_| {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, egui::Event::Text(t) if t == "}"))
            })
        })
    } else {
        None
    };
    if let Some(e) = edit {
        ed.popup = None;
        apply(ctx, id, ed, e, now);
    }
}

/// Whether this frame typed exactly `text`.
fn typed(ctx: &egui::Context, text: &str) -> bool {
    ctx.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e, egui::Event::Text(t) if t == text))
    })
}

/// Whether this frame typed part of a name: completion opens for it.
fn typed_name(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(e, egui::Event::Text(t)
                if t.chars().all(|c| c.is_alphanumeric() || c == '_'))
        })
    })
}

/// A built-in's signature, with the value being typed picked out.
fn signature(ui: &egui::Ui, sig: &str, arg: Option<usize>) -> LayoutJob {
    let plain = egui::TextFormat::simple(font(), theme::TEXT_SECONDARY);
    let strong = egui::TextFormat::simple(font(), theme::TEXT_PRIMARY);
    let mut job = LayoutJob::default();
    let (Some(arg), Some(open), Some(close)) = (arg, sig.find('('), sig.rfind(')')) else {
        job.append(sig, 0.0, plain);
        return job;
    };
    job.append(&sig[..=open], 0.0, plain.clone());
    for (k, p) in sig[open + 1..close].split(", ").enumerate() {
        if k > 0 {
            job.append(", ", 0.0, plain.clone());
        }
        let f = if k == arg {
            strong.clone()
        } else {
            plain.clone()
        };
        job.append(p, 0.0, f);
    }
    job.append(&sig[close..], 0.0, plain);
    job.wrap.max_width = ui.available_width();
    job
}

/// The node's name and the code `target` has now; None when it's gone.
fn source_of(s: &Session, target: CodeTarget) -> Option<(String, String)> {
    match target {
        CodeTarget::Node(id) => s.doc.graph.node(id).and_then(|n| match &n.kind {
            NodeKind::Code(code) => Some((n.name.clone(), code.source.clone())),
            _ => None,
        }),
        CodeTarget::Motion(id, i) => s.doc.graph.node(id).and_then(|n| match &n.kind {
            NodeKind::Peg(p) | NodeKind::Skeleton(p) => match &p.motions.get(i)?.kind {
                MotionKind::Code(code) => Some((n.name.clone(), code.source.clone())),
                _ => None,
            },
            _ => None,
        }),
    }
}

/// `text` compiled as what `target` runs: a code node or a motion.
fn check(target: CodeTarget, text: &str) -> symphony_core::motion::Compiled {
    match target {
        CodeTarget::Node(_) => symphony_render::code::compiled(text),
        CodeTarget::Motion(..) => symphony_core::motion::compiled(text),
    }
}

pub fn show(ctx: &egui::Context, s: &mut Session) {
    let Some(target) = s.code_editor else { return };
    let Some((name, source)) = source_of(s, target) else {
        s.code_editor = None;
        return;
    };
    let key = egui::Id::unique("code-editor").with(target);
    let edit_id = egui::Id::unique("code-editor-text").with(target);
    let mut ed: EditorText = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    if ed.synced != source {
        // Opened, undone or changed elsewhere: show what the node has.
        ed = EditorText {
            text: source.clone(),
            synced: source.clone(),
            folder: ed.folder.take(),
            ..Default::default()
        };
    }
    let now = ctx.input(|i| i.time);
    // An agent saved node.glsl: take it, and apply it straight away.
    let saved = ed
        .folder
        .as_ref()
        .and_then(|f| f.incoming.lock().ok()?.take());
    if let Some(text) = saved.filter(|t| *t != ed.text) {
        ed.text = text;
        ed.edited_at = Some(now - 1.0);
        ed.note = Some("Took the new node.glsl from the folder.".into());
    }
    keys(ctx, edit_id, &mut ed, now);
    let compiled = check(target, &ed.text);
    let mistake = compiled
        .as_ref()
        .err()
        .map(|e| (e.clone(), error_at(&ed.text, e)));
    let mut open = true;
    let mut manual = false;
    let title = match target {
        CodeTarget::Node(_) => format!("{name} · code"),
        CodeTarget::Motion(..) => format!("{name} · motion code"),
    };
    egui::Window::new(title)
        .constrain_to(crate::floating_window_bounds(ctx))
        .id(egui::Id::unique("code-editor-window"))
        .open(&mut open)
        .collapsible(false)
        // Over the middle of the window, clear of the menu bar.
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .default_size([600.0, 520.0])
        .show(ctx, |ui| {
            toolbar(ui, s, target, edit_id, &mut ed, now, &mut manual);
            if let Some(note) = &ed.note {
                ui.label(
                    egui::RichText::new(note)
                        .font(theme::dense())
                        .color(theme::TEXT_SECONDARY),
                );
            }
            ui.horizontal(|ui| match &mistake {
                None if ed.text == ed.synced => {
                    ui.colored_label(theme::STATE_OK, "Runs");
                }
                None => {
                    ui.colored_label(theme::TEXT_SECONDARY, "Runs · applying…");
                }
                Some((e, at)) => {
                    let go = ui
                        .add(
                            egui::Label::new(
                                egui::RichText::new(e.to_string()).color(theme::STATE_DANGER),
                            )
                            .sense(egui::Sense::click()),
                        )
                        .on_hover_text("Go to the mistake");
                    if go.clicked() {
                        let e = tools::Edit {
                            text: ed.text.clone(),
                            selection: *at..*at,
                        };
                        apply(ui.ctx(), edit_id, &mut ed, e, now);
                        ed.edited_at = None;
                    }
                }
            });
            // The help line under the editor keeps its room, so the code
            // doesn't jump as it comes and goes.
            let help_height = 2.0 * ui.text_style_height(&egui::TextStyle::Body) + 8.0;
            let editor_height = (ui.available_height() - help_height).max(120.0);
            let out = editor(
                ui,
                edit_id,
                &mut ed,
                mistake.as_ref().map(|m| m.1),
                editor_height,
            );
            help_line(ui, &ed, out.as_ref());
            if let Some(out) = &out {
                completion(ui.ctx(), edit_id, &mut ed, out, now);
            }
        });
    // Apply working code once typing pauses.
    if let Some(at) = ed.edited_at {
        if now - at >= 0.4 {
            ed.edited_at = None;
            if ed.text != ed.synced && check(target, &ed.text).is_ok() {
                apply_code(s, target, &ed.synced, &ed.text);
                ed.synced = ed.text.clone();
                if let Some(f) = &ed.folder {
                    write_in_background(f.file(), ed.text.clone());
                }
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(0.4 - (now - at)));
        }
    }
    if manual {
        s.manual_request = Some(match target {
            CodeTarget::Node(_) => ("nodes", Some(symphony_manual::anchor("Code nodes"))),
            CodeTarget::Motion(..) => ("animating", Some(symphony_manual::anchor("Code motions"))),
        });
    }
    if open {
        ctx.data_mut(|d| d.insert_temp(key, ed));
    } else {
        if let Some(f) = &ed.folder {
            f.stop.store(true, Ordering::Relaxed);
        }
        s.code_editor = None;
        ctx.data_mut(|d| d.remove::<EditorText>(key));
    }
}

/// Put working code on the node as one undo step. A code node still
/// named "Code", or after the old code's `@name`, takes the new code's
/// name.
fn apply_code(s: &mut Session, target: CodeTarget, old: &str, new: &str) {
    let id = match target {
        CodeTarget::Node(id) | CodeTarget::Motion(id, _) => id,
    };
    let Some(before) = s.doc.graph.node(id).cloned() else {
        return;
    };
    if let CodeTarget::Motion(_, i) = target {
        let mut after = before.clone();
        if let NodeKind::Peg(p) | NodeKind::Skeleton(p) = &mut after.kind {
            if let Some(MotionKind::Code(code)) = p.motions.get_mut(i).map(|m| &mut m.kind) {
                code.source = new.to_owned();
            }
        }
        if after != before {
            s.history.apply(
                &mut s.doc,
                "Edit motion code",
                vec![Edit::SetNodeProperties { id, before, after }],
            );
        }
        return;
    }
    let name_of = |src: &str| {
        symphony_render::code::compiled(src)
            .ok()
            .and_then(|p| p.meta.name.clone())
    };
    let mut after = before.clone();
    if let NodeKind::Code(code) = &mut after.kind {
        code.source = new.to_owned();
    }
    if let Some(name) = name_of(new) {
        if before.name == "Code" || name_of(old).as_deref() == Some(before.name.as_str()) {
            after.name = name;
        }
    }
    if after != before {
        s.history.apply(
            &mut s.doc,
            "Edit code",
            vec![Edit::SetNodeProperties { id, before, after }],
        );
    }
}

/// Saving node.glsl stays off the UI thread.
fn write_in_background(path: PathBuf, text: String) {
    std::thread::spawn(move || {
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            let _ = std::fs::write(&path, text);
        }
    });
}

/// What an agent finds in the folder: what it is, how to check and try
/// the code, then the whole language.
fn agents_md(motion: bool) -> String {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "symphony".into());
    format!(
        "# A Symphony {what}

This folder holds one {what} for an artist using Symphony. Edit
`node.glsl`: Symphony reloads it each time it's saved, and the artist sees
the result straight away. Keep the whole node in that one file, and talk
to the artist in plain words: they may not code.

- Check it: `\"{exe}\" code check node.glsl`
- Try it on the picture the node gets now: `\"{exe}\" code render node.glsl
  input.png out.png` (add `--frame 12` or `--set name=value`), then look at
  out.png.

The language is below. Use only what it lists.

{}",
        symphony_code::guide::guide(),
        what = if motion {
            "motion on a peg"
        } else {
            "code node"
        },
    )
}

/// Make (or reuse) this node's folder, fill it, and start watching it.
fn open_folder(
    ctx: &egui::Context,
    s: &Session,
    target: CodeTarget,
    name: &str,
    code: &str,
) -> Result<Folder, String> {
    let (id, motion) = match target {
        CodeTarget::Node(id) => (id, None),
        CodeTarget::Motion(id, i) => (id, Some(i)),
    };
    let base = dirs::data_dir()
        .ok_or("There's no folder for Symphony's data on this computer.")?
        .join("Symphony")
        .join("Code nodes");
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = base.join(match motion {
        None => format!("{} {}", clean.trim(), id.0),
        Some(i) => format!("{} {} motion {}", clean.trim(), id.0, i + 1),
    });
    std::fs::create_dir_all(&path).map_err(|e| format!("Couldn't make {}: {e}", path.display()))?;
    let write = |file: &str, text: &str| {
        std::fs::write(path.join(file), text).map_err(|e| format!("Couldn't write {file}: {e}"))
    };
    write("node.glsl", code)?;
    write("AGENTS.md", &agents_md(motion.is_some()))?;
    // Claude Code reads CLAUDE.md; it points at the same guide.
    write("CLAUDE.md", "@AGENTS.md\n")?;
    // The picture the node gets now, rendered off the UI thread: the scene
    // with this node switched off, so the agent sees its input. A motion
    // has no picture.
    if motion.is_some() {
        let folder = Folder {
            path,
            incoming: Arc::new(Mutex::new(None)),
            stop: Arc::new(AtomicBool::new(false)),
        };
        watch(ctx.clone(), &folder);
        return Ok(folder);
    }
    let mut doc = s.doc.clone();
    if let Some(n) = doc.graph.node_mut(id) {
        n.enabled = false;
    }
    let (frame, input) = (s.frame, path.join("input.png"));
    std::thread::spawn(move || {
        let (w, h) = (doc.settings.width.max(1), doc.settings.height.max(1));
        let k = (1280.0 / w.max(h) as f32).min(1.0);
        let size = |v: u32| ((v as f32 * k).round() as u32).max(1);
        if let Some(img) = symphony_render::render_frame(&doc, frame, size(w), size(h)) {
            let _ = img.save(input);
        }
    });
    let folder = Folder {
        path,
        incoming: Arc::new(Mutex::new(None)),
        stop: Arc::new(AtomicBool::new(false)),
    };
    watch(ctx.clone(), &folder);
    Ok(folder)
}

/// Poll node.glsl for changes off the UI thread, until stopped.
fn watch(ctx: egui::Context, folder: &Folder) {
    let (file, incoming, stop) = (folder.file(), folder.incoming.clone(), folder.stop.clone());
    let modified = |f: &Path| std::fs::metadata(f).and_then(|m| m.modified()).ok();
    std::thread::spawn(move || {
        let mut last = modified(&file);
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(400));
            let now = modified(&file);
            if now != last {
                last = now;
                if let Ok(text) = std::fs::read_to_string(&file) {
                    if let Ok(mut slot) = incoming.lock() {
                        *slot = Some(text);
                    }
                    ctx.request_repaint();
                }
            }
        }
    });
}

/// Show a folder in the Finder, Explorer or file manager.
fn reveal(path: &Path) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// Working on the code with other tools: copy it with the language
/// guide, paste code back from any text, or keep it in a watched folder.
fn other_tools_menu(
    ui: &mut egui::Ui,
    s: &Session,
    target: CodeTarget,
    edit_id: egui::Id,
    ed: &mut EditorText,
    now: f64,
) {
    let ctx = ui.ctx().clone();
    ui.menu_button("Other tools", |ui| {
        if ui
            .button("Copy with the guide")
            .on_hover_text(
                "Copies this code, any mistake in it, and the guide to the language, to work on elsewhere.",
            )
            .clicked()
        {
            let mistake = check(target, &ed.text).err();
            ctx.copy_text(symphony_code::guide::request(&ed.text, mistake.as_ref()));
            ed.note = Some("Copied the code, with the guide to the language.".into());
            ui.close();
        }
        if ui
            .button("Paste code")
            .on_hover_text("Takes the code out of copied text, even when it's wrapped in ``` marks.")
            .clicked()
        {
            match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                Ok(answer) if !answer.trim().is_empty() => {
                    let code = symphony_code::guide::extract(&answer);
                    ed.note = Some(match check(target, &code) {
                        Ok(_) => "Took the pasted code. Undo brings the old code back.".into(),
                        Err(e) => format!(
                            "Took the pasted code, but it has a mistake ({e})."
                        ),
                    });
                    let e = tools::Edit {
                        text: code,
                        selection: 0..0,
                    };
                    apply(&ctx, edit_id, ed, e, now);
                }
                _ => {
                    ed.note = Some(
                        "The clipboard has no text to take code from.".into(),
                    )
                }
            }
            ui.close();
        }
        ui.separator();
        match ed.folder.clone() {
            None => {
                if ui
                    .button("Work on it in a folder")
                    .on_hover_text(
                        "Puts this node's code, the guide to the language and its input picture in a folder. Symphony takes every version saved there.",
                    )
                    .clicked()
                {
                    let name = source_of(s, target).map_or("Code".into(), |(n, _)| n);
                    match open_folder(&ctx, s, target, &name, &ed.text) {
                        Ok(folder) => {
                            reveal(&folder.path);
                            ed.note = Some(format!(
                                "Watching {}: each version of node.glsl saved there comes in.",
                                folder.path.display()
                            ));
                            ed.folder = Some(folder);
                        }
                        Err(e) => ed.note = Some(e),
                    }
                    ui.close();
                }
            }
            Some(folder) => {
                if ui.button("Show the folder").clicked() {
                    reveal(&folder.path);
                    ui.close();
                }
                if ui.button("Copy the folder's path").clicked() {
                    ctx.copy_text(folder.path.display().to_string());
                    ui.close();
                }
                if ui.button("Stop watching the folder").clicked() {
                    folder.stop.store(true, Ordering::Relaxed);
                    ed.folder = None;
                    ed.note = None;
                    ui.close();
                }
            }
        }
        ui.separator();
        if ui
            .button("Open the guide online")
            .on_hover_text("The whole language on one page")
            .clicked()
        {
            ctx.open_url(egui::OpenUrl::new_tab(symphony_code::guide::GUIDE_URL));
            ui.close();
        }
    });
}

/// Start from, Insert, Tidy, and the manual.
fn toolbar(
    ui: &mut egui::Ui,
    s: &Session,
    target: CodeTarget,
    edit_id: egui::Id,
    ed: &mut EditorText,
    now: f64,
    manual: &mut bool,
) {
    let ctx = ui.ctx().clone();
    ui.horizontal_wrapped(|ui| {
        let motion = matches!(target, CodeTarget::Motion(..));
        ui.menu_button("Start from", |ui| {
            let (empty, template, examples): (_, _, &[(&str, &str)]) = if motion {
                (
                    "Empty motion",
                    symphony_code::MOTION_TEMPLATE,
                    &symphony_code::MOTION_EXAMPLES,
                )
            } else {
                (
                    "Empty node",
                    symphony_code::TEMPLATE,
                    &symphony_code::EXAMPLES,
                )
            };
            if ui.button(empty).clicked() {
                ed.text = template.to_owned();
                ed.edited_at = Some(now);
                ui.close();
            }
            ui.separator();
            for &(example, src) in examples {
                if ui.button(example).clicked() {
                    ed.text = src.to_owned();
                    ed.edited_at = Some(now);
                    ui.close();
                }
            }
        });
        ui.menu_button("Insert", |ui| {
            for group in tools::Group::ALL {
                ui.menu_button(group.title(), |ui| {
                    for h in tools::HELP.iter().filter(|h| h.group == group) {
                        let item = ui
                            .button(
                                egui::RichText::new(h.name)
                                    .font(font())
                                    .color(colour(h.kind)),
                            )
                            .on_hover_ui(|ui| {
                                ui.label(egui::RichText::new(h.signature).font(font()));
                                ui.label(h.about);
                            });
                        if item.clicked() {
                            let at = egui::text_edit::TextEditState::load(&ctx, edit_id)
                                .and_then(|st| selection(&ed.text, &st))
                                .unwrap_or(ed.text.len()..ed.text.len());
                            let e = tools::insert(&ed.text, at, h.insert);
                            apply(&ctx, edit_id, ed, e, now);
                            ui.close();
                        }
                    }
                });
            }
        });
        if ui
            .button("Tidy")
            .on_hover_text("Indent every line by how deep it is in { }")
            .clicked()
        {
            let tidy = tools::tidy(&ed.text);
            if tidy != ed.text {
                let at = ed.text.len().min(tidy.len());
                // Keep the cursor near where it was, by line.
                let cursor = egui::text_edit::TextEditState::load(&ctx, edit_id)
                    .and_then(|st| selection(&ed.text, &st))
                    .map_or(at, |r| {
                        let line = ed.text[..r.start].matches('\n').count();
                        tidy.split_inclusive('\n').take(line).map(str::len).sum()
                    });
                apply(
                    &ctx,
                    edit_id,
                    ed,
                    tools::Edit {
                        text: tidy,
                        selection: cursor..cursor,
                    },
                    now,
                );
            }
        }
        other_tools_menu(ui, s, target, edit_id, ed, now);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            *manual = ui
                .small_button("?")
                .on_hover_text(if motion {
                    "Open the manual at Code motions"
                } else {
                    "Open the manual at Code nodes"
                })
                .clicked();
        });
    });
}

/// The text field with line numbers, in a scrolling box.
fn editor(
    ui: &mut egui::Ui,
    edit_id: egui::Id,
    ed: &mut EditorText,
    mistake: Option<usize>,
    height: f32,
) -> Option<egui::text_edit::TextEditOutput> {
    let lines = ed.text.matches('\n').count() + 1;
    let digit = ui.fonts_mut(|f| f.glyph_width(&font(), '0'));
    let gutter = digit * lines.to_string().len().max(2) as f32 + 12.0;
    let mistake_line = mistake.map(|m| ed.text[..m.min(ed.text.len())].matches('\n').count());
    let mut out = None;
    egui::Frame::new()
        .fill(theme::BG_INPUT)
        .stroke(egui::Stroke::new(1.0, theme::LINE_SUBTLE))
        .corner_radius(theme::RADIUS_CONTROL)
        .inner_margin(egui::Margin::same(4))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt(("code-editor-scroll", edit_id))
                .auto_shrink(false)
                .max_height(height)
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.add_space(gutter);
                        let mut layouter =
                            |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                                ui.fonts_mut(|f| f.layout_job(layout(buf.as_str(), mistake)))
                            };
                        let o = egui::TextEdit::multiline(&mut ed.text)
                            .id(edit_id)
                            .code_editor()
                            .frame(egui::Frame::NONE)
                            .layouter(&mut layouter)
                            .desired_rows(24)
                            .desired_width(ui.available_width())
                            .lock_focus(true)
                            .show(ui);
                        if o.response.changed() {
                            ed.edited_at = Some(ui.input(|i| i.time));
                        }
                        // Numbers beside each line, the cursor's brighter.
                        let current = o.cursor_range.map(|r| {
                            let at = byte_of(&ed.text, r.primary.index.0);
                            ed.text[..at].matches('\n').count()
                        });
                        let right = o.response.rect.left() - 6.0;
                        let painter = ui.painter();
                        for (n, row) in o.galley.rows.iter().enumerate() {
                            let colour = if Some(n) == mistake_line {
                                theme::STATE_DANGER
                            } else if Some(n) == current {
                                theme::TEXT_SECONDARY
                            } else {
                                theme::TEXT_DISABLED
                            };
                            painter.text(
                                egui::pos2(right, o.galley_pos.y + row.rect().top()),
                                egui::Align2::RIGHT_TOP,
                                (n + 1).to_string(),
                                font(),
                                colour,
                            );
                        }
                        hover_help(ui, &ed.text, &o);
                        out = Some(o);
                    });
                });
        });
    out
}

/// What a name is, when the pointer rests on it.
fn hover_help(ui: &egui::Ui, text: &str, o: &egui::text_edit::TextEditOutput) {
    let Some(pointer) = o.response.hover_pos() else {
        return;
    };
    let cursor = o.galley.cursor_from_pos(pointer - o.galley_pos);
    let near = o
        .galley
        .pos_from_cursor(cursor)
        .translate(o.galley_pos.to_vec2());
    // Past a line's end is blank space, not the last word.
    if (near.center().x - pointer.x).abs() > ui.fonts_mut(|f| f.glyph_width(&font(), 'm')) {
        return;
    }
    let Some(info) = tools::info_at(text, byte_of(text, cursor.index.0)) else {
        return;
    };
    o.response.response.clone().on_hover_ui_at_pointer(|ui| {
        ui.label(egui::RichText::new(&info.signature).font(font()));
        ui.label(&info.about);
    });
}

/// Under the editor: the call being typed and what it takes, else the
/// name at the cursor, else the shortcuts.
fn help_line(ui: &mut egui::Ui, ed: &EditorText, out: Option<&egui::text_edit::TextEditOutput>) {
    let at = out
        .and_then(|o| o.cursor_range)
        .map(|r| byte_of(&ed.text, r.primary.index.0));
    let found = at.and_then(|at| {
        tools::call_at(&ed.text, at)
            .map(|(info, arg)| (info, Some(arg)))
            .or_else(|| tools::info_at(&ed.text, at).map(|i| (i, None)))
    });
    ui.add_space(4.0);
    match found {
        Some((info, arg)) => {
            ui.label(signature(ui, &info.signature, arg));
            ui.label(
                egui::RichText::new(info.about)
                    .font(theme::dense())
                    .color(theme::TEXT_SECONDARY),
            );
        }
        None => {
            ui.label(
                egui::RichText::new(format!(
                    "Ctrl+Space suggests names · Tab completes · {} comments lines · rest the pointer on a name for help",
                    if ui.ctx().os() == egui::os::OperatingSystem::Mac {
                        "⌘/"
                    } else {
                        "Ctrl+/"
                    }
                ))
                .font(theme::dense())
                .color(theme::TEXT_DISABLED),
            );
        }
    }
}

/// The suggestion list under the cursor, while a name is being typed.
fn completion(
    ctx: &egui::Context,
    edit_id: egui::Id,
    ed: &mut EditorText,
    out: &egui::text_edit::TextEditOutput,
    now: f64,
) {
    let Some(cursor) = out.cursor_range.map(|r| r.primary) else {
        ed.popup = None;
        return;
    };
    let at = byte_of(&ed.text, cursor.index.0);
    if out.response.changed() && typed_name(ctx) {
        let asked = ed.popup.as_ref().is_some_and(|p| p.asked);
        ed.popup = Some(Popup {
            selected: 0,
            asked,
            at,
        });
    }
    let Some(popup) = &mut ed.popup else { return };
    if out.response.changed() {
        popup.at = at;
    } else if popup.at != at {
        // The cursor moved away by itself.
        ed.popup = None;
        return;
    }
    let Some((range, items)) = tools::completions(&ed.text, at, popup.asked) else {
        ed.popup = None;
        return;
    };
    popup.selected = popup.selected.min(items.len().min(SHOWN) - 1);
    let selected = popup.selected;
    let below = out
        .galley
        .pos_from_cursor(cursor)
        .translate(out.galley_pos.to_vec2())
        .left_bottom();
    let mut pick = None;
    egui::Area::new(edit_id.with("completion"))
        .order(egui::Order::Foreground)
        .fixed_pos(below + egui::vec2(0.0, 2.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(340.0);
                for (k, c) in items.iter().take(SHOWN).enumerate() {
                    let mut job = LayoutJob::default();
                    job.append(
                        &c.label,
                        0.0,
                        egui::TextFormat::simple(font(), colour(c.kind)),
                    );
                    if c.signature != c.label {
                        job.append(
                            &c.signature,
                            12.0,
                            egui::TextFormat::simple(theme::dense(), theme::TEXT_DISABLED),
                        );
                    }
                    if ui.selectable_label(k == selected, job).clicked() {
                        pick = Some(k);
                    }
                }
                if items.len() > SHOWN {
                    ui.label(
                        egui::RichText::new(format!("{} more: keep typing", items.len() - SHOWN))
                            .font(theme::dense())
                            .color(theme::TEXT_DISABLED),
                    );
                }
                ui.separator();
                ui.label(
                    egui::RichText::new(&items[selected].about)
                        .font(theme::dense())
                        .color(theme::TEXT_SECONDARY),
                );
            });
        });
    if let Some(k) = pick {
        let e = tools::insert(&ed.text, range, &items[k].insert);
        ed.popup = None;
        apply(ctx, edit_id, ed, e, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_points_at_its_word() {
        let text = "vec4 pixel(vec2 uv) {\n    return smaple(uv);\n}";
        let e = symphony_code::compile(text).err().expect("a mistake");
        let at = error_at(text, &e);
        assert!(
            text[at..].starts_with("smaple") || text[..at].ends_with("smaple"),
            "{e}"
        );
    }

    /// Code with an @name names a node still called "Code", in the same
    /// undo step; a name the artist chose stays.
    #[test]
    fn applied_code_names_an_unnamed_node() {
        let mut s = Session::new_scene();
        let id = s.doc.graph.add(
            "Code",
            crate::views::node::code_node(symphony_code::TEMPLATE),
        );
        let spot = symphony_code::EXAMPLES[7].1;
        apply_code(&mut s, CodeTarget::Node(id), symphony_code::TEMPLATE, spot);
        assert_eq!(s.doc.graph.node(id).unwrap().name, "Spotlight");
        s.history.undo(&mut s.doc);
        assert_eq!(s.doc.graph.node(id).unwrap().name, "Code");
        if let Some(n) = s.doc.graph.node_mut(id) {
            n.name = "Moonlight".into();
        }
        apply_code(&mut s, CodeTarget::Node(id), symphony_code::TEMPLATE, spot);
        assert_eq!(s.doc.graph.node(id).unwrap().name, "Moonlight");
    }

    /// What an agent saves in the folder comes back to the editor.
    /// A peg's Code motion is edited in place, one undo step, and the
    /// editor checks it as a motion, not a code node.
    #[test]
    fn a_code_motion_takes_new_code() {
        let mut s = Session::new_scene();
        let mut peg = symphony_core::graph::PegParams::default();
        peg.motions.push(symphony_core::motion::Motion::code());
        let id = s.doc.graph.add("Peg", NodeKind::Peg(peg));
        let target = CodeTarget::Motion(id, 0);
        let float = symphony_code::MOTION_EXAMPLES[1].1;
        assert!(check(target, float).is_ok());
        assert!(check(CodeTarget::Node(id), float).is_err());
        apply_code(&mut s, target, symphony_code::MOTION_TEMPLATE, float);
        assert_eq!(source_of(&s, target).unwrap().1, float);
        assert_eq!(
            s.doc.graph.node(id).unwrap().name,
            "Peg",
            "a peg keeps its name"
        );
        s.history.undo(&mut s.doc);
        assert_eq!(
            source_of(&s, target).unwrap().1,
            symphony_code::MOTION_TEMPLATE
        );
    }

    #[test]
    fn a_watched_folder_brings_saved_code_back() {
        let dir = std::env::temp_dir().join(format!("symphony-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("node.glsl"), "old").unwrap();
        let folder = Folder {
            path: dir.clone(),
            incoming: Arc::new(Mutex::new(None)),
            stop: Arc::new(AtomicBool::new(false)),
        };
        watch(egui::Context::default(), &folder);
        // File times can be coarse: wait past a tick before saving.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(folder.file(), "new").unwrap();
        let mut got = None;
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            got = folder.incoming.lock().unwrap().take();
            if got.is_some() {
                break;
            }
        }
        folder.stop.store(true, Ordering::Relaxed);
        assert_eq!(got.as_deref(), Some("new"));
        assert!(agents_md(false).contains("code check node.glsl"));
        assert!(agents_md(true).contains("motion on a peg"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn colours_cover_the_whole_text() {
        let text =
            "uniform float a = 1.0; // 0..2\n/* note */ vec4 pixel(vec2 uv) { return sample(uv); }";
        let job = layout(text, None);
        assert_eq!(job.text, text);
    }
}
