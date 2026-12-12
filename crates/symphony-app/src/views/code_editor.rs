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

use eframe::egui::{self, text::LayoutJob, text_selection::CCursorRange, Key, Modifiers};
use symphony_code::tools::{self, Kind};
use symphony_core::graph::NodeKind;
use symphony_ui::theme;

use crate::session::Session;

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

pub fn show(ctx: &egui::Context, s: &mut Session) {
    let Some(id) = s.code_editor else { return };
    let Some((name, source)) = s.doc.graph.node(id).and_then(|n| match &n.kind {
        NodeKind::Code(code) => Some((n.name.clone(), code.source.clone())),
        _ => None,
    }) else {
        s.code_editor = None;
        return;
    };
    let key = egui::Id::unique("code-editor").with(id);
    let edit_id = egui::Id::unique("code-editor-text").with(id);
    let mut ed: EditorText = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    if ed.synced != source {
        // Opened, undone or changed elsewhere: show what the node has.
        ed = EditorText {
            text: source.clone(),
            synced: source.clone(),
            ..Default::default()
        };
    }
    let now = ctx.input(|i| i.time);
    keys(ctx, edit_id, &mut ed, now);
    let compiled = symphony_render::code::compiled(&ed.text);
    let mistake = compiled
        .as_ref()
        .err()
        .map(|e| (e.clone(), error_at(&ed.text, e)));
    let mut open = true;
    let mut manual = false;
    egui::Window::new(format!("{name} · code"))
        .id(egui::Id::unique("code-editor-window"))
        .open(&mut open)
        .collapsible(false)
        // Over the middle of the window, clear of the menu bar.
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .default_size([600.0, 520.0])
        .show(ctx, |ui| {
            toolbar(ui, edit_id, &mut ed, now, &mut manual);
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
            if ed.text != ed.synced && symphony_render::code::compiled(&ed.text).is_ok() {
                let text = ed.text.clone();
                super::node::set_code(s, id, "Edit code", |kind| {
                    if let NodeKind::Code(code) = kind {
                        code.source = text;
                    }
                });
                ed.synced = ed.text.clone();
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(0.4 - (now - at)));
        }
    }
    if manual {
        s.manual_request = Some(("nodes", Some(symphony_manual::anchor("Code nodes"))));
    }
    if open {
        ctx.data_mut(|d| d.insert_temp(key, ed));
    } else {
        s.code_editor = None;
        ctx.data_mut(|d| d.remove::<EditorText>(key));
    }
}

/// Start from, Insert, Tidy, and the manual.
fn toolbar(ui: &mut egui::Ui, edit_id: egui::Id, ed: &mut EditorText, now: f64, manual: &mut bool) {
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        ui.menu_button("Start from", |ui| {
            if ui.button("Empty node").clicked() {
                ed.text = symphony_code::TEMPLATE.to_owned();
                ed.edited_at = Some(now);
                ui.close();
            }
            ui.separator();
            for (example, src) in symphony_code::EXAMPLES {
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
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            *manual = ui
                .small_button("?")
                .on_hover_text("Open the manual at Code nodes")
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

    #[test]
    fn colours_cover_the_whole_text() {
        let text =
            "uniform float a = 1.0; // 0..2\n/* note */ vec4 pixel(vec2 uv) { return sample(uv); }";
        let job = layout(text, None);
        assert_eq!(job.text, text);
    }
}
