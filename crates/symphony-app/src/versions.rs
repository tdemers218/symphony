//! Browse a saved project's backup files without touching the current scene.
use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{channel, Receiver, TryRecvError},
};
use symphony_io::PreviousVersion;
use symphony_ui::{theme, widgets};

pub struct Versions {
    project: PathBuf,
    loading: Option<Receiver<Result<Vec<PreviousVersion>, String>>>,
    entries: Vec<PreviousVersion>,
    selected: usize,
    error: Option<String>,
}

pub enum Choice {
    Cancel,
    Open(PathBuf, PreviousVersion),
}

impl Versions {
    pub fn new(ctx: &egui::Context, project: PathBuf) -> Self {
        let (tx, rx) = channel();
        let path = project.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(symphony_io::previous_versions(&path).map_err(|e| e.0));
            ctx.request_repaint();
        });
        Self {
            project,
            loading: Some(rx),
            entries: vec![],
            selected: 0,
            error: None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Choice> {
        if let Some(rx) = &self.loading {
            let result = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Disconnected) => {
                    Some(Err("Couldn’t read previous versions.".into()))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.loading = None;
                match result {
                    Ok(entries) => self.entries = entries,
                    Err(e) => self.error = Some(e),
                }
            }
        }
        let modal = theme::glass_modal(ctx, "previous-versions").show(ctx, |ui| {
            ui.set_width(400.);
            ui.heading("Open previous version");
            ui.label(symphony_io::project_name(&self.project))
                .on_hover_text(self.project.display().to_string());
            ui.add_space(8.);
            if let Some(error) = &self.error {
                ui.label(error);
            } else if self.loading.is_some() {
                ui.label("Looking for previous saves…");
            } else if self.entries.is_empty() {
                ui.label(
                    "No previous saves yet. Each save keeps the version it replaces, up to five.",
                );
            } else {
                for (i, entry) in self.entries.iter().enumerate() {
                    let label = if i == 0 {
                        "One save back".into()
                    } else {
                        format!("{} saves back", i + 1)
                    };
                    let age = super::recovery_age(entry.archived_at());
                    ui.push_id(i, |ui| {
                        let row = ui.add_sized(
                            [ui.available_width(), theme::ROW],
                            egui::Button::selectable(
                                i == self.selected,
                                format!(
                                    "{label}    ·    {age}    ·    {} KB",
                                    entry.bytes.div_ceil(1024)
                                ),
                            ),
                        );
                        if row.clicked() {
                            self.selected = i;
                        }
                    });
                }
                ui.add_space(8.);
                ui.label("Opens as an unsaved copy. The original project stays on disk.");
            }
            ui.add_space(12.);
            let cancel = widgets::dialog_cancel(ctx);
            widgets::dialog_row(ui, |ui| {
                if widgets::primary_button(ui, "Open copy", !self.entries.is_empty()).clicked()
                    || (!cancel && !self.entries.is_empty() && widgets::dialog_return(ctx))
                {
                    Some(Choice::Open(
                        self.project.clone(),
                        self.entries[self.selected].clone(),
                    ))
                } else if ui.button("Cancel").clicked() || cancel {
                    Some(Choice::Cancel)
                } else {
                    None
                }
            })
        });
        if modal.should_close() {
            Some(Choice::Cancel)
        } else {
            modal.inner
        }
    }
}
