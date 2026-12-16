//! The Reference Board view: a pannable board of pictures and notes to
//! work from, saved with the scene (symphony_core::reference). Pictures
//! come in by dropping files on the board, pasting (⌘V), or Add
//! pictures…; they're copied into the scene's media like any import.
//! Decoding happens on a worker thread, so a big photo never stalls the
//! UI: the board shows "Loading…" until the picture is ready.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use symphony_core::doc::{Media, MediaKind};
use symphony_core::history::Edit;
use symphony_core::id::Id;
use symphony_core::reference::{Board, Item, ItemKind};
use symphony_ui::theme;

use crate::session::Session;

/// A new picture's longest side, in board units.
const NEW_SIZE: f32 = 420.0;
/// Pictures are shown at most this many pixels wide or tall.
const TEXTURE_MAX: u32 = 2048;
/// Note text height, in board units.
const NOTE_TEXT: f32 = 15.0;
const HANDLE: f32 = 10.0;

enum Tex {
    Loading(Receiver<Option<egui::ColorImage>>),
    Ready(egui::TextureHandle),
    Missing,
}

enum Drag {
    Pan,
    /// The selection, from where each item started.
    Move {
        start: BTreeMap<Id, [f32; 2]>,
        delta: Vec2,
    },
    /// One item by its bottom-right corner; the top-left stays.
    Resize {
        id: Id,
        start: [f32; 4],
        delta: Vec2,
    },
}

/// Pictures staged for the board (copied into the media cache).
struct Incoming {
    pictures: Vec<crate::import::Staged>,
    note: Option<String>,
    problems: Vec<String>,
    /// Where they were dropped, on the board.
    at: Option<[f32; 2]>,
}

#[derive(Default)]
pub struct BoardState {
    pan: Vec2,
    zoom: Option<f32>,
    fit_next: bool,
    selection: BTreeSet<Id>,
    drag: Option<Drag>,
    textures: HashMap<u64, Tex>,
    editing: Option<(Id, String)>,
    incoming: Vec<Receiver<Incoming>>,
    scene: String,
    /// The board's last screen rect and transform, for drops.
    last: Option<(Rect, Vec2, f32)>,
}

impl BoardState {
    /// Bring pictures in (dropped on the board, or Add pictures…) at
    /// `at` on screen, or beside what's there.
    pub fn add_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, at: Option<Pos2>) {
        let at = at.and_then(|p| self.to_board(p));
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut incoming = Incoming {
                pictures: Vec::new(),
                note: None,
                problems: Vec::new(),
                at,
            };
            match crate::import::cache_dir() {
                Some(cache) => {
                    let out = crate::import::stage_into(&paths, &cache, Default::default());
                    incoming
                        .pictures
                        .extend(out.groups.into_iter().flat_map(|g| g.frames));
                    incoming.problems = out.problems;
                    if !out.vectors.is_empty() {
                        incoming
                            .problems
                            .push("SVG files go on a layer: use File → Import.".into());
                    }
                }
                None => incoming
                    .problems
                    .push("There's nowhere to keep the pictures.".into()),
            }
            let _ = tx.send(incoming);
            ctx.request_repaint();
        });
        self.incoming.push(rx);
    }

    /// Paste what's on the clipboard: a picture, or text as a note.
    pub fn paste(&mut self, ctx: &egui::Context, at: Option<Pos2>) {
        let at = at.and_then(|p| self.to_board(p));
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut incoming = Incoming {
                pictures: Vec::new(),
                note: None,
                problems: Vec::new(),
                at,
            };
            match arboard::Clipboard::new() {
                Ok(mut clipboard) => {
                    if let Ok(image) = clipboard.get_image() {
                        let picture = image::RgbaImage::from_raw(
                            image.width as u32,
                            image.height as u32,
                            image.bytes.into_owned(),
                        );
                        match (picture, crate::import::cache_dir()) {
                            (Some(picture), Some(cache)) => {
                                let _ = std::fs::create_dir_all(&cache);
                                match crate::import::stage_rgba(&picture, "Pasted picture", &cache)
                                {
                                    Ok(staged) => incoming.pictures.push(staged),
                                    Err(e) => incoming.problems.push(format!("Paste: {e}")),
                                }
                            }
                            _ => incoming
                                .problems
                                .push("The clipboard's picture couldn't be read.".into()),
                        }
                    } else if let Ok(text) = clipboard.get_text() {
                        let text = text.trim().to_owned();
                        if !text.is_empty() {
                            incoming.note = Some(text);
                        }
                    }
                }
                Err(_) => incoming
                    .problems
                    .push("The clipboard can't be read.".into()),
            }
            let _ = tx.send(incoming);
            ctx.request_repaint();
        });
        self.incoming.push(rx);
    }

    fn to_board(&self, p: Pos2) -> Option<[f32; 2]> {
        let (rect, pan, zoom) = self.last?;
        rect.contains(p).then(|| {
            let b = (p - rect.center() - pan) / zoom;
            [b.x, b.y]
        })
    }

    /// Whether `p` (on screen) is over the board.
    pub fn contains(&self, p: Pos2) -> bool {
        self.last.is_some_and(|(rect, ..)| rect.contains(p))
    }
}

fn set_board(s: &mut Session, name: &str, after: Board) {
    if s.doc.reference == after {
        return;
    }
    let before = Box::new(s.doc.reference.clone());
    s.history.apply(
        &mut s.doc,
        name,
        vec![Edit::SetReference {
            before,
            after: Box::new(after),
        }],
    );
}

/// Take in what finished staging: one undo step per batch.
fn receive(s: &mut Session, state: &mut BoardState) {
    let mut arrived = Vec::new();
    state.incoming.retain(|rx| match rx.try_recv() {
        Ok(incoming) => {
            arrived.push(incoming);
            false
        }
        Err(TryRecvError::Empty) => true,
        Err(TryRecvError::Disconnected) => false,
    });
    for incoming in arrived {
        // The first pictures on an empty board: show them all.
        state.fit_next |= s.doc.reference.is_empty();
        let mut board = s.doc.reference.clone();
        let mut added = Vec::new();
        let mut at = incoming.at;
        for p in incoming.pictures {
            s.doc.media.entry(p.key).or_insert(Media {
                kind: MediaKind::Image,
                file: p.file.clone(),
                name: p.name.clone(),
                size: p.size,
                seconds: 0.0,
            });
            let (w, h) = (p.size[0].max(1) as f32, p.size[1].max(1) as f32);
            let k = NEW_SIZE / w.max(h);
            let size = [w * k, h * k];
            let rect = match at {
                // Dropped: centred where it landed, the next one beside it.
                Some([x, y]) => {
                    at = Some([x + size[0] + 24.0, y]);
                    [x, y, size[0], size[1]]
                }
                None => board.next_place(size),
            };
            let id = s.doc.ids.fresh();
            board.items.push(Item {
                id,
                kind: ItemKind::Image { media: p.key },
                rect,
                flip: false,
            });
            added.push(id);
        }
        if let Some(text) = incoming.note {
            let id = s.doc.ids.fresh();
            let size = [240.0, 120.0];
            let rect = match at {
                Some([x, y]) => [x, y, size[0], size[1]],
                None => board.next_place(size),
            };
            board.items.push(Item {
                id,
                kind: ItemKind::Note { text },
                rect,
                flip: false,
            });
            added.push(id);
        }
        if !added.is_empty() {
            set_board(s, "Add to reference board", board);
            state.selection = added.into_iter().collect();
        }
        if !incoming.problems.is_empty() {
            s.notice = Some(incoming.problems.join(" "));
        }
    }
}

/// The picture for `media`, loading it on a worker the first time.
fn texture<'a>(
    ctx: &egui::Context,
    s: &Session,
    textures: &'a mut HashMap<u64, Tex>,
    media: u64,
) -> Option<&'a egui::TextureHandle> {
    let tex = textures.entry(media).or_insert_with(|| {
        let Some(path) = s.doc.media_path(media) else {
            return Tex::Missing;
        };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let picture = image::open(&path).ok().map(|img| {
                let img = if img.width().max(img.height()) > TEXTURE_MAX {
                    img.thumbnail(TEXTURE_MAX, TEXTURE_MAX)
                } else {
                    img
                };
                let rgba = img.to_rgba8();
                egui::ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    rgba.as_raw(),
                )
            });
            let _ = tx.send(picture);
            ctx.request_repaint();
        });
        Tex::Loading(rx)
    });
    if let Tex::Loading(rx) = tex {
        match rx.try_recv() {
            Ok(Some(picture)) => {
                *tex = Tex::Ready(ctx.load_texture(
                    format!("reference-{media:016x}"),
                    picture,
                    egui::TextureOptions::LINEAR,
                ));
            }
            Ok(None) | Err(TryRecvError::Disconnected) => *tex = Tex::Missing,
            Err(TryRecvError::Empty) => {}
        }
    }
    match tex {
        Tex::Ready(handle) => Some(handle),
        _ => None,
    }
}

fn pick_files(ctx: &egui::Context, state: &mut BoardState) {
    let mut dialog = rfd::FileDialog::new().set_title("Add pictures to the board");
    let pictures: Vec<&str> = crate::import::extensions()
        .into_iter()
        .filter(|e| {
            matches!(
                crate::import::classify(std::path::Path::new(&format!("x.{e}"))),
                crate::import::Kind::Image
            )
        })
        .collect();
    dialog = dialog.add_filter("Pictures", &pictures);
    if let Some(paths) = dialog.pick_files() {
        state.add_files(ctx, paths, None);
    }
}

pub fn ui(ui: &mut egui::Ui, s: &mut Session, state: &mut BoardState) {
    if state.scene != s.key {
        state.scene.clone_from(&s.key);
        state.selection.clear();
        state.editing = None;
        state.fit_next = true;
    }
    receive(s, state);
    state
        .selection
        .retain(|id| s.doc.reference.get(*id).is_some());

    let mut add_note = false;
    let mut fit = false;
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("Add pictures…")
            .on_hover_text("Or drop picture files on the board, or paste one (⌘V).")
            .clicked()
        {
            pick_files(ui.ctx(), state);
        }
        if ui.button("Add note").clicked() {
            add_note = true;
        }
        if ui
            .add_enabled(!s.doc.reference.is_empty(), egui::Button::new("Fit all"))
            .clicked()
        {
            fit = true;
        }
        if !state.incoming.is_empty() {
            ui.spinner();
        }
    });

    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let view = resp.rect;
    painter.rect_filled(view, theme::BODY_RADIUS, theme::BG_INPUT);
    if (state.fit_next || fit) && view.width() > 1.0 {
        state.fit_next = false;
        match s.doc.reference.bounds() {
            Some([l, t, r, b]) => {
                let size = Vec2::new(r - l, b - t).max(Vec2::splat(1.0));
                let room = (view.size() - Vec2::splat(48.0)).max(Vec2::splat(1.0));
                let zoom = (room.x / size.x).min(room.y / size.y).clamp(0.05, 2.0);
                state.zoom = Some(zoom);
                state.pan = -Vec2::new((l + r) / 2.0, (t + b) / 2.0) * zoom;
            }
            None => {
                state.zoom = Some(1.0);
                state.pan = Vec2::ZERO;
            }
        }
    }
    let mut zoom = state.zoom.unwrap_or(1.0);
    // Wheel or pinch zooms around the pointer.
    if let Some(pointer) = resp.hover_pos() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = (scroll * 0.004).exp() * pinch;
        let next = (zoom * factor).clamp(0.05, 8.0);
        if next != zoom {
            let local = (pointer - view.center() - state.pan) / zoom;
            state.pan = pointer - view.center() - local * next;
            zoom = next;
            state.zoom = Some(zoom);
        }
    }
    state.last = Some((view, state.pan, zoom));
    // This frame's view; a pan in progress shows from the next frame.
    let pan = state.pan;
    let to_screen = |p: [f32; 2]| view.center() + pan + Vec2::new(p[0], p[1]) * zoom;
    let to_board = |p: Pos2| {
        let b = (p - view.center() - pan) / zoom;
        [b.x, b.y]
    };
    // Items as they look now: a drag in progress moves or sizes them.
    let mut items: Vec<Item> = s.doc.reference.items.clone();
    match &state.drag {
        Some(Drag::Move { start, delta }) => {
            for item in &mut items {
                if let Some(from) = start.get(&item.id) {
                    item.rect[0] = from[0] + delta.x;
                    item.rect[1] = from[1] + delta.y;
                }
            }
        }
        Some(Drag::Resize { id, start, delta }) => {
            if let Some(item) = items.iter_mut().find(|i| i.id == *id) {
                item.rect = resized(item, *start, *delta);
            }
        }
        _ => {}
    }
    let screen_rect = |item: &Item| {
        let [x, y, w, h] = item.rect;
        Rect::from_center_size(to_screen([x, y]), Vec2::new(w, h) * zoom)
    };
    let handle_of = |item: &Item| {
        Rect::from_center_size(screen_rect(item).right_bottom(), Vec2::splat(HANDLE + 4.0))
    };

    if add_note {
        let mut board = s.doc.reference.clone();
        let id = s.doc.ids.fresh();
        let [x, y] = to_board(view.center());
        board.items.push(Item {
            id,
            kind: ItemKind::Note {
                text: String::new(),
            },
            rect: [x, y, 240.0, 120.0],
            flip: false,
        });
        set_board(s, "Add note", board);
        state.selection = BTreeSet::from([id]);
        state.editing = Some((id, String::new()));
    }

    // Pointer: drag an item to move it (and the rest of the selection),
    // its corner to size it, empty board to pan.
    let space = ui.input(|i| i.key_down(egui::Key::Space));
    if resp.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin());
        let middle = resp.dragged_by(egui::PointerButton::Middle);
        state.drag = match origin {
            _ if space || middle => Some(Drag::Pan),
            Some(p) => {
                let corner = items
                    .iter()
                    .rev()
                    .find(|i| state.selection.contains(&i.id) && handle_of(i).contains(p));
                if let Some(item) = corner {
                    Some(Drag::Resize {
                        id: item.id,
                        start: item.rect,
                        delta: Vec2::ZERO,
                    })
                } else if let Some(id) = s.doc.reference.top_at(to_board(p)) {
                    if !state.selection.contains(&id) {
                        if !ui.input(|i| i.modifiers.shift) {
                            state.selection.clear();
                        }
                        state.selection.insert(id);
                    }
                    let start = items
                        .iter()
                        .filter(|i| state.selection.contains(&i.id))
                        .map(|i| (i.id, [i.rect[0], i.rect[1]]))
                        .collect();
                    Some(Drag::Move {
                        start,
                        delta: Vec2::ZERO,
                    })
                } else {
                    Some(Drag::Pan)
                }
            }
            None => None,
        };
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        match &mut state.drag {
            Some(Drag::Pan) => state.pan += d,
            Some(Drag::Move { delta, .. }) | Some(Drag::Resize { delta, .. }) => *delta += d / zoom,
            None => {}
        }
    }
    if resp.drag_stopped() {
        match state.drag.take() {
            Some(Drag::Move { delta, .. }) if delta != Vec2::ZERO => {
                let board = Board {
                    items: items.clone(),
                };
                set_board(s, "Move reference", board);
            }
            Some(Drag::Resize { .. }) => {
                let board = Board {
                    items: items.clone(),
                };
                set_board(s, "Resize reference", board);
            }
            _ => {}
        }
    }
    let hit = resp
        .interact_pointer_pos()
        .and_then(|p| s.doc.reference.top_at(to_board(p)));
    if resp.clicked() {
        match hit {
            Some(id) if ui.input(|i| i.modifiers.shift) => {
                if !state.selection.remove(&id) {
                    state.selection.insert(id);
                }
            }
            Some(id) => state.selection = BTreeSet::from([id]),
            None => state.selection.clear(),
        }
    }
    if resp.double_clicked() {
        if let Some(item) = hit.and_then(|id| s.doc.reference.get(id)) {
            if let ItemKind::Note { text } = &item.kind {
                state.editing = Some((item.id, text.clone()));
            }
        }
    }

    // Keys over the board: Delete removes, ⌘V pastes.
    let hovered = resp.hovered() || resp.contains_pointer();
    let typing = ui.ctx().egui_wants_keyboard_input();
    if hovered && !typing && state.editing.is_none() {
        let (delete, paste) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Paste(_))
                        || matches!(e, egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. } if modifiers.command)
                }),
            )
        });
        if delete && !state.selection.is_empty() {
            let mut board = s.doc.reference.clone();
            board.remove(&state.selection.iter().copied().collect::<Vec<_>>());
            set_board(s, "Delete from reference board", board);
            state.selection.clear();
        }
        if paste {
            let at = resp.hover_pos();
            state.paste(ui.ctx(), at);
        }
    }

    // Draw, back to front.
    let clip = painter.with_clip_rect(view);
    for item in &items {
        let rect = screen_rect(item);
        if !rect.intersects(view) {
            continue;
        }
        match &item.kind {
            ItemKind::Image { media } => match texture(ui.ctx(), s, &mut state.textures, *media) {
                Some(tex) => {
                    let uv = if item.flip {
                        Rect::from_min_max(Pos2::new(1.0, 0.0), Pos2::new(0.0, 1.0))
                    } else {
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
                    };
                    clip.image(tex.id(), rect, uv, egui::Color32::WHITE);
                }
                None => {
                    let missing = matches!(state.textures.get(media), Some(Tex::Missing));
                    clip.rect_filled(rect, 4.0, theme::BG_RAISED);
                    clip.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        if missing {
                            "Missing picture"
                        } else {
                            "Loading…"
                        },
                        theme::dense(),
                        theme::TEXT_SECONDARY,
                    );
                }
            },
            ItemKind::Note { text } => {
                let radius = 8.0 * zoom.min(1.0);
                clip.rect(
                    rect,
                    radius,
                    theme::BG_RAISED,
                    Stroke::new(1.0, theme::LINE_SUBTLE),
                    StrokeKind::Inside,
                );
                let editing = state.editing.as_ref().is_some_and(|(id, _)| *id == item.id);
                if !editing {
                    let pad = 10.0 * zoom;
                    let shown = if text.is_empty() {
                        "Double-click to write"
                    } else {
                        text
                    };
                    let galley = ui.painter().layout(
                        shown.to_owned(),
                        egui::FontId::proportional(NOTE_TEXT * zoom),
                        if text.is_empty() {
                            theme::TEXT_SECONDARY
                        } else {
                            theme::TEXT_PRIMARY
                        },
                        (rect.width() - 2.0 * pad).max(1.0),
                    );
                    clip.with_clip_rect(rect.intersect(view)).galley(
                        rect.min + Vec2::splat(pad),
                        galley,
                        theme::TEXT_PRIMARY,
                    );
                }
            }
        }
        if state.selection.contains(&item.id) {
            clip.rect_stroke(
                rect.expand(1.5),
                2.0,
                Stroke::new(2.0, theme::ACCENT_SELECT),
                StrokeKind::Outside,
            );
            let handle = Rect::from_center_size(rect.right_bottom(), Vec2::splat(HANDLE));
            clip.rect(
                handle,
                2.0,
                theme::ACCENT_SELECT,
                Stroke::new(1.0, theme::BG_BASE),
                StrokeKind::Inside,
            );
        }
    }
    if let Some(p) = resp.hover_pos() {
        if items
            .iter()
            .any(|i| state.selection.contains(&i.id) && handle_of(i).contains(p))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
        }
    }

    // Writing a note: a text field over it.
    if let Some((id, mut text)) = state.editing.take() {
        if let Some(item) = items.iter().find(|i| i.id == id) {
            let rect = screen_rect(item).shrink(6.0 * zoom.min(1.0));
            let field = ui.put(
                rect,
                egui::TextEdit::multiline(&mut text)
                    .font(egui::FontId::proportional((NOTE_TEXT * zoom).max(8.0)))
                    .frame(egui::Frame::NONE),
            );
            if !field.has_focus() && !field.lost_focus() {
                field.request_focus();
            }
            if field.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                let mut board = s.doc.reference.clone();
                if let Some(ItemKind::Note { text: old }) =
                    board.get_mut(id).map(|item| &mut item.kind)
                {
                    *old = text;
                }
                set_board(s, "Edit note", board);
            } else {
                state.editing = Some((id, text));
            }
        }
    }

    // Right-click: what you can do to an item, or to the board.
    let menu_target = egui::Id::unique("reference-menu-target");
    if resp.secondary_clicked() {
        let target = resp
            .interact_pointer_pos()
            .and_then(|p| s.doc.reference.top_at(to_board(p)));
        if let Some(id) = target {
            if !state.selection.contains(&id) {
                state.selection = BTreeSet::from([id]);
            }
        }
        let at = resp.interact_pointer_pos();
        ui.data_mut(|d| d.insert_temp(menu_target, (target, at)));
    }
    let (target, at) = ui
        .data(|d| d.get_temp::<(Option<Id>, Option<Pos2>)>(menu_target))
        .unwrap_or_default();
    let mut action: Option<&'static str> = None;
    resp.context_menu(|ui| {
        if target.is_some() {
            for (label, name) in [
                ("Bring to front", "front"),
                ("Flip horizontally", "flip"),
                ("Delete", "delete"),
            ] {
                if ui.button(label).clicked() {
                    action = Some(name);
                    ui.close();
                }
            }
        } else {
            for (label, name) in [
                ("Paste", "paste"),
                ("Add note here", "note"),
                ("Add pictures…", "pictures"),
                ("Fit all", "fit"),
            ] {
                if ui.button(label).clicked() {
                    action = Some(name);
                    ui.close();
                }
            }
        }
    });
    let chosen: Vec<Id> = state.selection.iter().copied().collect();
    match action {
        Some("front") => {
            let mut board = s.doc.reference.clone();
            for &id in &chosen {
                board.bring_to_front(id);
            }
            set_board(s, "Bring to front", board);
        }
        Some("flip") => {
            let mut board = s.doc.reference.clone();
            for &id in &chosen {
                if let Some(item) = board.get_mut(id) {
                    item.flip = !item.flip;
                }
            }
            set_board(s, "Flip reference", board);
        }
        Some("delete") => {
            let mut board = s.doc.reference.clone();
            board.remove(&chosen);
            set_board(s, "Delete from reference board", board);
            state.selection.clear();
        }
        Some("paste") => state.paste(ui.ctx(), at),
        Some("note") => {
            let mut board = s.doc.reference.clone();
            let id = s.doc.ids.fresh();
            let [x, y] = at.map_or([0.0, 0.0], to_board);
            board.items.push(Item {
                id,
                kind: ItemKind::Note {
                    text: String::new(),
                },
                rect: [x, y, 240.0, 120.0],
                flip: false,
            });
            set_board(s, "Add note", board);
            state.selection = BTreeSet::from([id]);
            state.editing = Some((id, String::new()));
        }
        Some("pictures") => pick_files(ui.ctx(), state),
        Some("fit") => state.fit_next = true,
        _ => {}
    }

    if s.doc.reference.is_empty() && state.incoming.is_empty() {
        painter.text(
            view.center(),
            Align2::CENTER_CENTER,
            "Drop pictures here, paste one (⌘V), or click Add pictures…",
            theme::body(),
            theme::TEXT_SECONDARY,
        );
    }
    if state.drag.is_some() || !state.incoming.is_empty() {
        ui.ctx().request_repaint();
    }
}

/// An item sized by dragging its bottom-right corner by `delta`, its
/// top-left held. Pictures keep their shape.
fn resized(item: &Item, start: [f32; 4], delta: Vec2) -> [f32; 4] {
    let [x, y, w, h] = start;
    let (left, top) = (x - w / 2.0, y - h / 2.0);
    let (mut nw, mut nh) = ((w + delta.x).max(24.0), (h + delta.y).max(24.0));
    if matches!(item.kind, ItemKind::Image { .. }) {
        let k = (nw / w).max(nh / h).max(24.0 / w.min(h));
        nw = w * k;
        nh = h * k;
    }
    [left + nw / 2.0, top + nh / 2.0, nw, nh]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_keep_their_shape_when_sized() {
        let item = Item {
            id: Id(1),
            kind: ItemKind::Image { media: 1 },
            rect: [0.0, 0.0, 200.0, 100.0],
            flip: false,
        };
        let [x, y, w, h] = resized(&item, item.rect, Vec2::new(200.0, 0.0));
        assert_eq!([w, h], [400.0, 200.0]);
        // The top-left corner stays where it was.
        assert_eq!([x - w / 2.0, y - h / 2.0], [-100.0, -50.0]);
    }

    #[test]
    fn notes_size_freely() {
        let item = Item {
            id: Id(1),
            kind: ItemKind::Note {
                text: String::new(),
            },
            rect: [0.0, 0.0, 200.0, 100.0],
            flip: false,
        };
        let [_, _, w, h] = resized(&item, item.rect, Vec2::new(-50.0, 40.0));
        assert_eq!([w, h], [150.0, 140.0]);
    }

    #[test]
    fn staged_pictures_land_on_the_board_in_one_step() {
        let mut s = Session::new_scene();
        let mut state = BoardState::default();
        let (tx, rx) = channel();
        tx.send(Incoming {
            pictures: vec![crate::import::Staged {
                key: 77,
                file: "x.png".into(),
                name: "x".into(),
                size: [800, 400],
            }],
            note: Some("Ears longer".into()),
            problems: Vec::new(),
            at: None,
        })
        .unwrap();
        state.incoming.push(rx);
        receive(&mut s, &mut state);
        let board = &s.doc.reference;
        assert_eq!(board.items.len(), 2);
        let [_, _, w, h] = board.items[0].rect;
        assert!((w - NEW_SIZE).abs() < 0.01 && (h - NEW_SIZE / 2.0).abs() < 0.01);
        assert!(s.doc.media.contains_key(&77));
        assert_eq!(state.selection.len(), 2);
        s.undo();
        assert!(s.doc.reference.is_empty(), "one undo step");
    }
}
