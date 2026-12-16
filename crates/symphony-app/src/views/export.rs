//! File > Export, laid out like Harmony 27's export dialogs: output path,
//! export range (all frames, or from-to) and resolution. The export runs on
//! a background thread from a snapshot of the scene, with a progress bar
//! and Cancel (ENGINEERING E5.2, E5.3).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use eframe::egui;
use symphony_render::{ExportJob, Format};
use symphony_ui::{theme, widgets};

use crate::session::Session;

enum Msg {
    Progress(u32, u32),
    Done(Result<(PathBuf, u32), String>),
}

struct Running {
    cancel: Arc<AtomicBool>,
    rx: Receiver<Msg>,
    done: u32,
    total: u32,
}

pub struct ExportDialog {
    format: Option<Format>,
    write_source: Option<(String, symphony_core::graph::NodeId)>,
    path: Option<PathBuf>,
    all_frames: bool,
    first: u32,
    last: u32,
    scale: f32,
    movie_fps: Option<f32>,
    /// Draw the Sketch art layer too (off by default).
    include_sketch: bool,
    running: Option<Running>,
    /// The output and how many frames came from an unfinished export.
    result: Option<Result<(PathBuf, u32), String>>,
    /// "Download codec and export": export as soon as the codec arrives.
    export_when_ready: bool,
}

impl Default for ExportDialog {
    fn default() -> Self {
        ExportDialog {
            format: None,
            write_source: None,
            path: None,
            all_frames: true,
            first: 1,
            last: 1,
            scale: 1.0,
            movie_fps: None,
            include_sketch: false,
            running: None,
            export_when_ready: false,
            result: None,
        }
    }
}

fn title(f: Format) -> &'static str {
    match f {
        Format::AnimatedGif => "Export to Animated GIF",
        Format::PngSequence => "Export Image Sequence (PNG)",
        Format::Mp4Movie => "Export Movie (H.264 MP4)",
    }
}

/// What the dialog asks the app to do.
#[derive(Default)]
pub struct Request {
    /// Download Cisco's OpenH264 (the user clicked the button).
    pub download_codec: bool,
}

impl ExportDialog {
    pub fn open(&mut self, format: Format, s: &Session) {
        if self.running.is_some() {
            return;
        }
        self.format = Some(format);
        self.write_source = None;
        self.movie_fps = None;
        self.last = s.length();
        self.first = self.first.clamp(1, self.last);
        self.result = None;
        self.path = None;
    }

    pub fn open_write(&mut self, format: Format, s: &Session, node: symphony_core::graph::NodeId) {
        if !self.busy() {
            self.open(format, s);
            self.write_source = Some((s.key.clone(), node));
        }
    }

    fn snapshot(&self, s: &Session) -> Result<symphony_core::doc::Scene, String> {
        let mut scene = s.doc.clone();
        if let Some((key, id)) = &self.write_source {
            if *key != s.key
                || !scene
                    .graph
                    .node(*id)
                    .is_some_and(|node| matches!(node.kind, symphony_core::graph::NodeKind::Write))
            {
                return Err("The Write node is no longer in the open scene.".into());
            }
            if scene.graph.input(*id, 0).is_none() {
                return Err("Connect an image to the Write node before exporting.".into());
            }
            scene.display = *id;
        }
        Ok(scene)
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// Frames rendered so far, for the status bar (DESIGN D17.5).
    pub fn progress(&self) -> Option<(u32, u32)> {
        self.running.as_ref().map(|r| (r.done, r.total))
    }

    fn browse(&mut self, s: &Session) {
        let Some(f) = self.format else { return };
        let (ext, name) = match f {
            Format::AnimatedGif => ("gif", format!("{}.gif", s.name())),
            Format::PngSequence => ("png", format!("{}.png", s.name())),
            Format::Mp4Movie => ("mp4", format!("{}.mp4", s.name())),
        };
        if let Some(mut p) = rfd::FileDialog::new()
            .set_title(title(f))
            .set_file_name(name)
            .add_filter(ext, &[ext])
            .save_file()
        {
            if p.extension().is_none() {
                p.set_extension(ext);
            }
            self.path = Some(p);
        }
    }

    fn start(&mut self, s: &Session, ctx: &egui::Context, codec: Option<std::path::PathBuf>) {
        let (Some(format), Some(path)) = (self.format, self.path.clone()) else {
            return;
        };
        let (first, last) = if self.all_frames {
            (1, s.length())
        } else {
            (self.first, self.last.max(self.first))
        };
        let job = ExportJob {
            format,
            path: path.clone(),
            first,
            last,
            scale: self.scale,
            codec,
            movie_fps: self.movie_fps,
            include_sketch: self.include_sketch,
        };
        let scene = match self.snapshot(s) {
            Ok(scene) => scene,
            Err(error) => {
                self.result = Some(Err(error));
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let (flag, ctx) = (cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let report = |d, t| {
                let _ = tx.send(Msg::Progress(d, t));
                ctx.request_repaint();
            };
            let r = symphony_render::export(&scene, &job, &flag, &report).map(|d| (path, d.reused));
            let _ = tx.send(Msg::Done(r));
            ctx.request_repaint();
        });
        self.running = Some(Running {
            cancel,
            rx,
            done: 0,
            total: if format == Format::Mp4Movie {
                symphony_render::movie::output_frame_count(
                    last - first + 1,
                    s.doc.settings.fps,
                    self.movie_fps.unwrap_or(s.doc.settings.fps),
                )
            } else {
                last - first + 1
            },
        });
        self.result = None;
    }

    /// `codec` is Cisco's OpenH264 when it's downloaded and turned on.
    /// `downloading` is true while it's being fetched.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        s: &Session,
        codec: Option<std::path::PathBuf>,
        downloading: bool,
    ) -> Request {
        let mut request = Request::default();
        if let Some(r) = self.running.as_mut() {
            while let Ok(m) = r.rx.try_recv() {
                match m {
                    Msg::Progress(d, t) => (r.done, r.total) = (d, t),
                    Msg::Done(res) => {
                        self.result = Some(res);
                        self.running = None;
                        break;
                    }
                }
            }
        }
        let Some(format) = self.format else {
            return request;
        };
        let mut open = true;
        let bounds = crate::floating_window_bounds(ctx);
        egui::Window::new(title(format))
            .constrain_to(bounds)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(bounds.center())
            .default_height(if format == Format::Mp4Movie { 395. } else { 365. })
            .max_height((bounds.height() - 64.).max(90.))
            .vscroll(true)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.set_width(380.0_f32.min((bounds.width() - 52.).max(200.)));
                let busy = self.running.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    if let Some((_, id)) = &self.write_source {
                        let name = s.doc.graph.node(*id).map_or("Write", |node| node.name.as_str());
                        ui.label(format!("Source: {name}"));
                    }
                    ui.label("Output");
                    ui.horizontal(|ui| {
                        let shown = self.path.as_ref().map_or_else(
                            || "Not chosen".to_owned(), |p| p.display().to_string());
                        let width = (ui.available_width() - 90.).max(40.);
                        ui.allocate_ui(egui::vec2(width, theme::ROW), |ui| {
                            ui.set_width(width);
                            ui.add(egui::Label::new(egui::RichText::new(&shown)
                                .font(theme::dense()).color(theme::TEXT_SECONDARY))
                                .truncate()).on_hover_text(&shown);
                        });
                        if ui.button("Browse…").clicked() {
                            self.browse(s);
                        }
                    });
                    if format == Format::PngSequence {
                        ui.label(
                            egui::RichText::new(
                                "Frame numbers are added: name_0001.png, name_0002.png...",
                            )
                            .font(theme::dense())
                            .color(theme::TEXT_SECONDARY),
                        );
                    }
                    ui.add_space(6.0);
                    ui.label("Export range");
                    widgets::radio_value(
                        ui,
                        &mut self.all_frames,
                        true,
                        &format!("All (1 to {})", s.length()),
                    );
                    ui.horizontal(|ui| {
                        widgets::radio_value(ui, &mut self.all_frames, false, "Frames");
                        let len = s.length();
                        ui.add(egui::DragValue::new(&mut self.first).range(1..=len)).accessible_name("First frame");
                        ui.label("to");
                        ui.add(egui::DragValue::new(&mut self.last).range(1..=len)).accessible_name("Last frame");
                    });
                    ui.add_space(6.0);
                    if format == Format::Mp4Movie {
                        ui.horizontal(|ui| {
                            let rate_label = ui.label("Movie frame rate");
                            egui::ComboBox::from_id_salt("movie-rate").selected_text(
                                self.movie_fps.map_or_else(|| format!("Scene rate ({} fps)", s.doc.settings.fps),
                                    |rate| format!("{rate} fps"))
                            ).show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.movie_fps, None, "Scene rate");
                                for rate in widgets::FRAME_RATES {
                                    ui.selectable_value(&mut self.movie_fps, Some(rate), format!("{rate:.0} fps"));
                                }
                            }).response.labelled_by(rate_label.id);
                        });
                    }
                    let resolution = ui.label("Resolution");
                    let (w, h) = (s.doc.settings.width, s.doc.settings.height);
                    egui::ComboBox::from_id_salt("export-scale")
                        .selected_text(scale_label(self.scale, w, h))
                        .show_ui(ui, |ui| {
                            for k in [1.0, 0.5, 0.25] {
                                ui.selectable_value(&mut self.scale, k, scale_label(k, w, h));
                            }
                        }).response.labelled_by(resolution.id);
                    widgets::checkbox(ui, &mut self.include_sketch, "Include Sketch")
                        .on_hover_text("Also draw the Sketch art layer (it's left out by default).");
                });
                ui.add_space(10.0);
                if let Some(r) = &self.running {
                    let frac = if r.total > 0 {
                        r.done as f32 / r.total as f32
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!("Rendering frame {} of {}", r.done, r.total)),
                    );
                    if widgets::dialog_row(ui, |ui| ui.button("Cancel").clicked()) {
                        r.cancel.store(true, Ordering::SeqCst);
                    }
                } else {
                    match &self.result {
                        Some(Ok((p, 0))) => {
                            ui.label(format!("Exported to {}", p.display()));
                        }
                        Some(Ok((p, reused))) => {
                            ui.label(format!(
                                "Exported to {}. {reused} frames were already done by an \
                                 earlier export that didn't finish, so they weren't rendered again.",
                                p.display()
                            ));
                        }
                        Some(Err(e)) => {
                            ui.label(e.as_str());
                        }
                        None => {}
                    }
                    let needs_codec = format == Format::Mp4Movie && codec.is_none();
                    // The codec arrived: carry on with the export that asked for it.
                    if self.export_when_ready && !needs_codec && !downloading {
                        self.export_when_ready = false;
                        if self.path.is_some() {
                            self.start(s, ctx, codec.clone());
                        }
                    }
                    if !downloading && needs_codec && self.export_when_ready {
                        // The download stopped without the codec (an error
                        // shows elsewhere): let them try again.
                        self.export_when_ready = false;
                    }
                    if needs_codec {
                        ui.label(
                            egui::RichText::new(
                                "Movies need Cisco's free OpenH264 codec. Symphony downloads it from Cisco \
                                 the first time you export a movie. This only happens once. You can turn it \
                                 off or remove it in Preferences > Video.",
                            )
                            .font(theme::dense())
                            .color(theme::TEXT_SECONDARY),
                        );
                        ui.label(egui::RichText::new(crate::codec::NOTICE).font(theme::dense()).color(theme::TEXT_SECONDARY));
                        if downloading {
                            ui.horizontal(|ui| {
                                symphony_ui::feedback::spinner(ui, 14.0);
                                ui.label(if self.export_when_ready {
                                    "Downloading OpenH264 from Cisco. The export starts when it's done."
                                } else {
                                    "Downloading OpenH264 from Cisco"
                                });
                            });
                        }
                    }
                    ui.label(
                        egui::RichText::new(
                            "Each frame is saved as soon as it's done. If the export stops (a crash, \
                             a full disk, Cancel), export again to the same place to continue.",
                        )
                        .font(theme::dense())
                        .color(theme::TEXT_SECONDARY),
                    );
                    let label = if needs_codec { "Download codec and export" } else { "Export" };
                    let ready = self.path.is_some() && !downloading && !self.export_when_ready;
                    if widgets::dialog_row(ui, |ui| widgets::primary_button(ui, label, ready))
                        .on_disabled_hover_text(if downloading { "Downloading the codec" } else { "Choose where to save first" })
                        .clicked()
                    {
                        if needs_codec {
                            request.download_codec = true;
                            self.export_when_ready = true;
                        } else {
                            self.start(s, ctx, codec.clone());
                        }
                    }
                }
            });
        if !open && self.running.is_none() {
            self.format = None;
        }
        request
    }
}

fn scale_label(k: f32, w: u32, h: u32) -> String {
    let (ow, oh) = ((w as f32 * k).round() as u32, (h as f32 * k).round() as u32);
    if k == 1.0 {
        format!("Same as scene ({ow} x {oh})")
    } else {
        format!("{:.0}% ({ow} x {oh})", k * 100.0)
    }
}

#[cfg(test)]
mod write_tests {
    use super::*;
    use symphony_core::graph::NodeKind;

    #[test]
    fn long_export_path_keeps_browse_and_range_in_view() {
        use egui_kittest::kittest::Queryable;
        let session = Session::new_scene();
        let mut dialog = ExportDialog::default();
        dialog.open(Format::PngSequence, &session);
        dialog.path = Some(PathBuf::from(
            "long project folder/".repeat(16) + "shot.png",
        ));
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(650., 500.))
            .build_ui_state(
                |ui, (s, dialog)| {
                    dialog.ui(ui.ctx(), s, None, false);
                },
                (session, dialog),
            );
        h.run_steps(5);
        let browse = h.get_by_label("Browse…").rect();
        let range = h.get_by_label("Export range").rect();
        assert!(
            browse.max.x < 650. && range.min.y > browse.max.y && range.min.y - browse.max.y < 75.
        );
    }

    #[test]
    fn write_export_uses_its_branch_and_leaves_camera_untouched() {
        let mut session = Session::new_scene();
        let camera = session.doc.display;
        let write = session.doc.graph.add("Write", NodeKind::Write);
        let mut dialog = ExportDialog::default();
        dialog.open_write(Format::PngSequence, &session, write);
        assert!(dialog.snapshot(&session).is_err());
        let gradient = session
            .doc
            .graph
            .add("Gradient", NodeKind::Gradient(Default::default()));
        session.doc.graph.connect(gradient, write, 0);
        let snapshot = dialog.snapshot(&session).unwrap();
        assert_eq!(snapshot.display, write);
        assert_eq!(session.doc.display, camera);
        assert_ne!(
            symphony_render::render_frame(&snapshot, 1, 64, 36).unwrap(),
            symphony_render::render_frame(&session.doc, 1, 64, 36).unwrap(),
        );
        dialog.open(Format::PngSequence, &session);
        assert_eq!(dialog.snapshot(&session).unwrap().display, camera);
    }
}
