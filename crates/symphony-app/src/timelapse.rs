//! Time-lapse: Symphony records the artwork after each change, so the
//! making of a scene can be replayed and exported (File > Time-lapse).
//!
//! Recordings live in Symphony's own folder (`timelapses/<id>/`), and a
//! scene keeps only a link to its recording (`Scene::timelapse`): sharing a
//! project carries none of the extra weight. An artist who wants the
//! recording with the project can move it into the project folder
//! (`timelapse/`), and back out again.
//!
//! Everything slow happens off the interface thread (E5.3): the picture is
//! drawn, compared and written on the recorder's thread, replay decodes on
//! its own thread, and so does export.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use symphony_core::doc::{Scene, TimelapseLink};
use symphony_render::timelapse::{self as tl, Recording, Writer};
use symphony_ui::{theme, widgets};

use crate::session::Session;

/// The folder a project keeps its recording in, once moved there.
pub const IN_PROJECT: &str = "timelapse";
/// Pictures are recorded at most this big on their long side (1080p).
const MAX_SIDE: u32 = 1920;
/// The shortest time between two pictures, in seconds: quick strokes in a
/// row become one frame.
const GAP: f64 = 0.3;
/// Replay and export speed, in recorded frames per second.
pub const FPS: f32 = 30.0;
/// The short export's length, in seconds.
const SHORT_SECONDS: usize = 30;
/// Export holds the finished picture this long, in seconds.
const HOLD_SECONDS: usize = 2;

/// Symphony's own folder of recordings.
pub fn default_store() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Symphony").join("timelapses"))
}

/// A real folder (or file), not a link to somewhere else: a shared
/// project can't point the recorder at another file.
fn plain(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink())
}

/// The recording was moved into `project`'s folder.
pub fn packed(project: &Path) -> bool {
    let dir = project.join(IN_PROJECT);
    plain(&dir) && plain(&dir.join(tl::FILE))
}

/// The folder holding a scene's recording: in the project folder when it
/// was moved there, else in `store` (Symphony's folder).
pub fn folder(
    store: Option<&Path>,
    project: Option<&Path>,
    link: &TimelapseLink,
) -> Option<PathBuf> {
    if !link.is_valid() {
        return None;
    }
    if let Some(p) = project.filter(|p| packed(p)) {
        return Some(p.join(IN_PROJECT));
    }
    store.map(|s| s.join(&link.id))
}

/// A new recording name: 32 hex digits, from the clock and the process's
/// random hash keys.
fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let half = |salt: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        h.write_u64(salt);
        h.finish()
    };
    format!("{:016x}{:016x}", half(1), half(2))
}

/// The size pictures are recorded at: the camera's shape, at most 1080p,
/// with even sides (movies need them).
fn picture_size(scene: &Scene) -> (u32, u32) {
    let (w, h) = (scene.settings.width.max(2), scene.settings.height.max(2));
    let k = (MAX_SIDE as f32 / w.max(h) as f32).min(1.0);
    let even = |v: u32| ((v as f32 * k).round() as u32 & !1).max(2);
    (even(w), even(h))
}

enum Job {
    Capture {
        scene: Box<Scene>,
        frame: u32,
        sketch: f32,
        folder: PathBuf,
        name: String,
    },
    /// Move a recording (into or out of a project).
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// Copy a recording (Save As makes a project with its own).
    Copy {
        from: PathBuf,
        to: PathBuf,
    },
    Delete {
        folder: PathBuf,
    },
}

/// Records the artwork after each change.
pub struct Recorder {
    tx: Sender<Job>,
    /// Jobs sent and not finished.
    busy: Arc<AtomicUsize>,
    /// Something went wrong, to tell the artist once.
    problem: Arc<Mutex<Option<String>>>,
    /// The session and edit last seen.
    seen: Option<(String, u64)>,
    last_at: f64,
    /// Where recordings are kept (`default_store`, or a test folder).
    store: Option<PathBuf>,
    /// Preferences: record time-lapses.
    pub on: bool,
}

impl Recorder {
    pub fn new(on: bool, store: Option<PathBuf>) -> Recorder {
        let (tx, rx) = channel();
        let busy = Arc::new(AtomicUsize::new(0));
        let problem = Arc::new(Mutex::new(None));
        let (b, p) = (busy.clone(), problem.clone());
        std::thread::Builder::new()
            .name("timelapse".into())
            .spawn(move || work(&rx, &b, &p))
            .ok();
        Recorder {
            tx,
            busy,
            problem,
            seen: None,
            last_at: f64::NEG_INFINITY,
            store,
            on,
        }
    }

    /// The folder holding the scene's recording (it may not exist yet).
    pub fn folder_of(&self, s: &Session) -> Option<PathBuf> {
        s.doc
            .timelapse
            .as_ref()
            .and_then(|l| folder(self.store.as_deref(), s.path.as_deref(), l))
    }

    fn send(&self, job: Job) {
        self.busy.fetch_add(1, Ordering::SeqCst);
        if self.tx.send(job).is_err() {
            self.busy.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Moving, copying or recording is still going on.
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst) > 0
    }

    /// A problem to show, once.
    pub fn take_problem(&self) -> Option<String> {
        self.problem.lock().ok().and_then(|mut p| p.take())
    }

    /// Call every frame: records a picture when the scene changed and the
    /// pen is up, at most every `GAP` seconds.
    pub fn tick(&mut self, s: &mut Session, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let seen = (s.key.clone(), s.doc.version);
        // A scene just opened or made: nothing has changed yet.
        if self.seen.as_ref().is_none_or(|(key, _)| *key != s.key) {
            self.seen = Some(seen);
            return;
        }
        if self.seen.as_ref() == Some(&seen) {
            return;
        }
        if !self.on || s.doc.timelapse.as_ref().is_some_and(|l| l.paused) {
            self.seen = Some(seen);
            return;
        }
        // Mid-stroke: record the stroke once it's finished.
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let wait = GAP - (now - self.last_at);
        if wait > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
            return;
        }
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let link = s.doc.timelapse.get_or_insert_with(|| TimelapseLink {
            id: new_id(),
            paused: false,
        });
        let Some(folder) = folder(self.store.as_deref(), s.path.as_deref(), link) else {
            self.seen = Some(seen);
            return;
        };
        self.send(Job::Capture {
            scene: Box::new(s.doc.clone()),
            frame: s.frame,
            sketch: s.sketch_opacity(),
            folder,
            name: s.name(),
        });
        self.seen = Some(seen);
        self.last_at = now;
    }

    /// Before saving as another project: the copy gets its own recording,
    /// starting as a copy of this one, so the two don't record into one.
    pub fn fork(&mut self, s: &mut Session, to: &Path) {
        let (Some(old), Some(link)) = (s.path.clone(), s.doc.timelapse.clone()) else {
            return;
        };
        if old == to {
            return;
        }
        let store = self.store.clone();
        let (Some(from), Some(store)) = (folder(store.as_deref(), Some(&old), &link), store) else {
            return;
        };
        let new = TimelapseLink {
            id: new_id(),
            paused: link.paused,
        };
        self.send(Job::Copy {
            from,
            to: store.join(&new.id),
        });
        s.doc.timelapse = Some(new);
    }

    /// Move the recording into the project folder (`true`) or back to
    /// Symphony's folder.
    pub fn pack(&mut self, s: &Session, into_project: bool) {
        let (Some(project), Some(link)) = (&s.path, &s.doc.timelapse) else {
            return;
        };
        let (Some(store), true) = (self.store.clone(), link.is_valid()) else {
            return;
        };
        let (outside, inside) = (store.join(&link.id), project.join(IN_PROJECT));
        let (from, to) = if into_project {
            (outside, inside)
        } else {
            (inside, outside)
        };
        self.send(Job::Move { from, to });
    }

    /// Delete the scene's recording; the next change starts a new one.
    pub fn delete(&mut self, s: &Session) {
        if let Some(folder) = self.folder_of(s) {
            self.send(Job::Delete { folder });
        }
    }
}

fn work(rx: &Receiver<Job>, busy: &AtomicUsize, problem: &Mutex<Option<String>>) {
    let mut writer: Option<(PathBuf, Writer)> = None;
    let report = |e: String| {
        if let Ok(mut p) = problem.lock() {
            *p = Some(e);
        }
    };
    while let Ok(job) = rx.recv() {
        match job {
            Job::Capture {
                scene,
                frame,
                sketch,
                folder,
                name,
            } => {
                if writer.as_ref().is_none_or(|(f, _)| *f != folder) {
                    writer = None;
                    match Writer::open(&folder.join(tl::FILE)) {
                        Ok(w) => {
                            let about = serde_json::json!({ "scene": name });
                            let _ = std::fs::write(folder.join("about.json"), about.to_string());
                            writer = Some((folder.clone(), w));
                        }
                        Err(e) => report(format!("Couldn't record the time-lapse ({e}).")),
                    }
                }
                let (w, h) = picture_size(&scene);
                let picture = symphony_render::render_frame_with(&scene, frame, w, h, Some(sketch));
                if let (Some((_, wr)), Some(picture)) = (writer.as_mut(), picture) {
                    if let Err(e) = wr.add(&picture) {
                        report(format!("Couldn't record the time-lapse ({e})."));
                        writer = None;
                    }
                }
            }
            Job::Move { from, to } => {
                writer = None;
                if let Err(e) = move_folder(&from, &to) {
                    report(e);
                }
            }
            Job::Copy { from, to } => {
                writer = None;
                if from.join(tl::FILE).is_file() {
                    if let Err(e) = copy_folder(&from, &to) {
                        report(e);
                    }
                }
            }
            Job::Delete { folder } => {
                writer = None;
                if plain(&folder) {
                    if let Err(e) = std::fs::remove_dir_all(&folder) {
                        report(format!("Couldn't delete the time-lapse ({e})."));
                    }
                }
            }
        }
        busy.fetch_sub(1, Ordering::SeqCst);
    }
}

fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Couldn't copy the time-lapse ({e}).");
    std::fs::create_dir_all(to).map_err(fail)?;
    for entry in std::fs::read_dir(from).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        if entry.file_type().map_err(fail)?.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name())).map_err(fail)?;
        }
    }
    Ok(())
}

fn move_folder(from: &Path, to: &Path) -> Result<(), String> {
    if !plain(&from.join(tl::FILE)) {
        return Err("There's no time-lapse recorded yet.".into());
    }
    if to.join(tl::FILE).exists() {
        return Err(format!(
            "There's already a time-lapse at {}, so nothing was moved.",
            to.display()
        ));
    }
    if let Some(parent) = to.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // An empty leftover folder would stop the rename.
    let _ = std::fs::remove_dir(to);
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Another disk: copy, then remove the original.
    copy_folder(from, to)?;
    std::fs::remove_dir_all(from)
        .map_err(|e| format!("Copied the time-lapse, but couldn't remove the original ({e})."))
}

/// How many bytes a folder's files take.
fn size_of(folder: &Path) -> u64 {
    std::fs::read_dir(folder)
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.metadata().ok())
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb < 1.0 {
        format!("{:.0} KB", (bytes as f64 / 1024.0).ceil())
    } else if mb < 10.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{mb:.0} MB")
    }
}

enum Shown {
    /// How many frames, and the folder's size.
    Opened(usize, u64),
    Frame(usize, egui::ColorImage),
    Failed(String),
}

/// Replay: decodes the asked-for frame on its own thread.
struct Player {
    tx: Sender<usize>,
    rx: Receiver<Shown>,
    total: Option<usize>,
    bytes: u64,
    texture: Option<egui::TextureHandle>,
    /// The frame shown, and where playback is (in frames).
    shown: Option<usize>,
    at: f64,
    playing: bool,
    asked: Option<usize>,
    problem: Option<String>,
}

impl Player {
    fn start(folder: PathBuf, ctx: &egui::Context) -> Player {
        let (tx, jobs) = channel::<usize>();
        let (out, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut rec = match Recording::open(&folder.join(tl::FILE)) {
                Ok(r) => r,
                Err(e) => {
                    let _ = out.send(Shown::Failed(e.to_string()));
                    ctx.request_repaint();
                    return;
                }
            };
            let _ = out.send(Shown::Opened(rec.len(), size_of(&folder)));
            ctx.request_repaint();
            while let Ok(mut i) = jobs.recv() {
                // Only the newest ask matters.
                while let Ok(newer) = jobs.try_recv() {
                    i = newer;
                }
                let msg = match rec.frame(i) {
                    Ok(p) => Shown::Frame(
                        i,
                        egui::ColorImage::from_rgba_unmultiplied(
                            [p.width() as usize, p.height() as usize],
                            p.as_raw(),
                        ),
                    ),
                    Err(e) => Shown::Failed(e.to_string()),
                };
                if out.send(msg).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Player {
            tx,
            rx,
            total: None,
            bytes: 0,
            texture: None,
            shown: None,
            at: 0.0,
            playing: false,
            asked: None,
            problem: None,
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Shown::Opened(n, bytes) => {
                    self.total = Some(n);
                    self.bytes = bytes;
                    // Open on the finished picture.
                    self.at = n.saturating_sub(1) as f64;
                }
                Shown::Frame(i, image) => {
                    self.shown = Some(i);
                    if self.asked == Some(i) {
                        self.asked = None;
                    }
                    match &mut self.texture {
                        Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                        None => {
                            self.texture = Some(ctx.load_texture(
                                "timelapse-replay",
                                image,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                }
                Shown::Failed(e) => {
                    self.problem = Some(e);
                    self.playing = false;
                }
            }
        }
    }

    /// Ask for the frame playback is on, unless it's shown or on its way.
    fn want(&mut self) {
        let Some(total) = self.total.filter(|&n| n > 0) else {
            return;
        };
        let i = (self.at.max(0.0) as usize).min(total - 1);
        if self.shown != Some(i) && self.asked.is_none() {
            self.asked = Some(i);
            let _ = self.tx.send(i);
        }
    }
}

enum Progress {
    Step(usize, usize),
    Done(Result<PathBuf, String>),
}

struct Exporting {
    rx: Receiver<Progress>,
    cancel: Arc<AtomicBool>,
    done: usize,
    total: usize,
}

/// Write the recording to `out`: an MP4 when `codec` is given, else
/// numbered PNGs (`out` is then the first file's name).
fn export(
    folder: &Path,
    out: &Path,
    codec: Option<&Path>,
    short: bool,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> Result<PathBuf, String> {
    let mut rec = Recording::open(&folder.join(tl::FILE))
        .map_err(|e| format!("Couldn't read the time-lapse ({e})."))?;
    if rec.is_empty() {
        return Err("Nothing's been recorded yet.".into());
    }
    let mut frames = if short {
        tl::condensed(rec.len(), SHORT_SECONDS * FPS as usize)
    } else {
        (0..rec.len()).collect()
    };
    let last = rec.len() - 1;
    let size = rec
        .frame(last)
        .map_err(|e| format!("Couldn't read the time-lapse ({e})."))?
        .dimensions();
    let total = frames.len();
    let fit = |p: &image::RgbaImage| {
        if p.dimensions() == size {
            p.clone()
        } else {
            // The scene's size changed while recording.
            image::imageops::resize(p, size.0, size.1, image::imageops::FilterType::Triangle)
        }
    };
    match codec {
        Some(codec) => {
            // The finished picture stays on screen a moment.
            frames.extend(std::iter::repeat_n(last, HOLD_SECONDS * FPS as usize));
            let mut movie =
                symphony_render::movie::Mp4Encoder::new(codec, out, size.0, size.1, FPS)?;
            for (n, &i) in frames.iter().enumerate() {
                if cancel.load(Ordering::SeqCst) {
                    return Err("Export cancelled.".into());
                }
                let p = fit(rec.frame(i).map_err(|e| e.to_string())?);
                movie.push(&symphony_render::movie::to_yuv(p.as_raw(), size.0, size.1))?;
                progress(n + 1, frames.len());
            }
            movie.finish()?;
        }
        None => {
            for (n, &i) in frames.iter().enumerate() {
                if cancel.load(Ordering::SeqCst) {
                    return Err("Export cancelled.".into());
                }
                let p = fit(rec.frame(i).map_err(|e| e.to_string())?);
                let file = symphony_render::numbered(out, n as u32 + 1);
                p.save(&file)
                    .map_err(|e| format!("Couldn't write {} ({e}).", file.display()))?;
                progress(n + 1, total);
            }
        }
    }
    Ok(out.to_owned())
}

/// What the window asks the app to do.
#[derive(Default)]
pub struct Request {
    pub download_codec: bool,
}

/// File > Time-lapse: replay, export, pause, move into the project.
#[derive(Default)]
pub struct Window {
    pub open: bool,
    player: Option<Player>,
    exporting: Option<Exporting>,
    result: Option<Result<PathBuf, String>>,
    short: bool,
    confirm_delete: bool,
    /// The folder the player was started for.
    playing_from: Option<PathBuf>,
}

impl Window {
    pub fn opened(open: bool) -> Window {
        Window {
            open,
            ..Window::default()
        }
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        s: &mut Session,
        rec: &mut Recorder,
        codec: Option<PathBuf>,
        downloading: bool,
    ) -> Request {
        let mut request = Request::default();
        if let Some(x) = self.exporting.as_mut() {
            while let Ok(m) = x.rx.try_recv() {
                match m {
                    Progress::Step(d, t) => (x.done, x.total) = (d, t),
                    Progress::Done(r) => {
                        self.result = Some(r);
                        self.exporting = None;
                        break;
                    }
                }
            }
        }
        if !self.open {
            self.player = None;
            self.playing_from = None;
            return request;
        }
        let folder = rec.folder_of(s);
        let recorded = folder.as_ref().is_some_and(|f| f.join(tl::FILE).is_file());
        // Start (or restart) replay once the recorder has written what it
        // has, so the newest strokes are in it.
        if recorded && !rec.busy() && self.playing_from != folder {
            self.player = folder.clone().map(|f| Player::start(f, ctx));
            self.playing_from = folder.clone();
        }
        if !recorded {
            self.player = None;
            self.playing_from = None;
        }
        let mut open = true;
        egui::Window::new("Time-lapse")
            .constrain_to(crate::floating_window_bounds(ctx))
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(crate::floating_window_bounds(ctx).center())
            .default_height(if recorded { 510. } else { 180. })
            .max_height((crate::floating_window_bounds(ctx).height() - 64.).max(90.))
            .vscroll(true)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.set_width(
                    420.0_f32.min((crate::floating_window_bounds(ctx).width() - 52.).max(200.)),
                );
                self.replay(ui, ctx);
                if !recorded {
                    ui.label(if rec.on {
                        "Nothing's recorded yet. Symphony records the artwork after each change."
                    } else {
                        "Recording is off in Preferences > Video."
                    });
                }
                ui.add_space(6.0);
                if let Some(link) = s.doc.timelapse.as_mut() {
                    let mut record = !link.paused;
                    if widgets::checkbox(ui, &mut record, "Record this scene").changed() {
                        link.paused = !record;
                        // Saved with the scene.
                        s.doc.version += 1;
                    }
                }
                self.keep(ui, s, rec, recorded);
                ui.add_space(6.0);
                self.export_ui(
                    ui,
                    ctx,
                    s,
                    folder.as_deref(),
                    recorded,
                    codec,
                    downloading,
                    &mut request,
                );
                ui.add_space(6.0);
                if recorded && self.exporting.is_none() {
                    if self.confirm_delete {
                        ui.horizontal(|ui| {
                            if ui.button("Delete the recording").clicked() {
                                rec.delete(s);
                                self.player = None;
                                self.playing_from = None;
                                self.confirm_delete = false;
                            }
                            if ui.button("Keep it").clicked() {
                                self.confirm_delete = false;
                            }
                        });
                        hint(ui, "This can't be undone.");
                    } else if ui.button("Delete recording…").clicked() {
                        self.confirm_delete = true;
                    }
                }
            });
        if !open && self.exporting.is_none() {
            self.open = false;
            self.confirm_delete = false;
        }
        request
    }

    fn replay(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(p) = self.player.as_mut() else {
            return;
        };
        p.poll(ctx);
        if let Some(e) = &p.problem {
            ui.label(format!("Couldn't replay the time-lapse ({e})."));
            return;
        }
        let Some(total) = p.total else {
            symphony_ui::feedback::spinner(ui, 16.0);
            return;
        };
        if p.playing {
            let dt = f64::from(ctx.input(|i| i.stable_dt).min(0.1));
            p.at += dt * f64::from(FPS);
            if p.at >= total.saturating_sub(1) as f64 {
                p.at = total.saturating_sub(1) as f64;
                p.playing = false;
            }
            ctx.request_repaint();
        }
        p.want();
        let width = ui.available_width();
        let size = p
            .texture
            .as_ref()
            .map_or(egui::vec2(16.0, 9.0), |t| t.size_vec2());
        let limit = (crate::floating_window_bounds(ctx).height() - 330.).clamp(96., 240.);
        let height = (width * size.y / size.x.max(1.0)).min(limit);
        let shown = egui::vec2(height * size.x / size.y.max(1.0), height);
        ui.vertical_centered(|ui| match &p.texture {
            Some(t) => {
                ui.add(egui::Image::new((t.id(), shown)).corner_radius(theme::RADIUS_CONTROL));
            }
            None => {
                ui.allocate_space(shown);
            }
        });
        ui.horizontal(|ui| {
            let label = if p.playing { "Pause" } else { "Play" };
            if ui.button(label).clicked() {
                if !p.playing && p.at >= total.saturating_sub(1) as f64 {
                    p.at = 0.0;
                }
                p.playing = !p.playing;
            }
            let mut frame = p.at.floor() as usize + 1;
            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(60.0);
            if ui
                .add(egui::Slider::new(&mut frame, 1..=total.max(1)).show_value(false))
                .changed()
            {
                p.at = (frame - 1) as f64;
                p.playing = false;
            }
        });
        let seconds = total as f32 / FPS;
        hint(
            ui,
            &format!(
                "{total} changes recorded · {seconds:.0} s at full length · {}",
                megabytes(p.bytes)
            ),
        );
    }

    /// Where the recording is kept, and the switch to move it.
    fn keep(&mut self, ui: &mut egui::Ui, s: &Session, rec: &mut Recorder, recorded: bool) {
        let Some(project) = &s.path else {
            hint(
                ui,
                "Kept in Symphony's own folder, so sharing the project doesn't carry it. \
                 Once the project is saved, you can keep it in the project folder instead.",
            );
            return;
        };
        let mut inside = packed(project);
        let was = inside;
        ui.add_enabled_ui(recorded && !rec.busy(), |ui| {
            widgets::checkbox(ui, &mut inside, "Keep in the project folder")
                .on_hover_text("Moves the recording into the project's timelapse folder, so it travels with the project");
        });
        if inside != was {
            rec.pack(s, inside);
            self.player = None;
            self.playing_from = None;
        }
        hint(
            ui,
            if was {
                "In the project folder: it goes wherever the project goes."
            } else {
                "In Symphony's own folder: sharing the project doesn't carry it."
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn export_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        s: &Session,
        folder: Option<&Path>,
        recorded: bool,
        codec: Option<PathBuf>,
        downloading: bool,
        request: &mut Request,
    ) {
        if let Some(x) = &self.exporting {
            let frac = x.done as f32 / x.total.max(1) as f32;
            ui.add(egui::ProgressBar::new(frac).text(format!("Frame {} of {}", x.done, x.total)));
            if widgets::dialog_row(ui, |ui| ui.button("Cancel").clicked()) {
                x.cancel.store(true, Ordering::SeqCst);
            }
            return;
        }
        match &self.result {
            Some(Ok(p)) => {
                hint(ui, &format!("Exported to {}", p.display()));
            }
            Some(Err(e)) => {
                ui.label(e.as_str());
            }
            None => {}
        }
        let (Some(folder), true) = (folder, recorded) else {
            return;
        };
        widgets::segmented(
            ui,
            "timelapse-length",
            &mut self.short,
            &[(false, "Full length"), (true, "30 seconds")],
            false,
        );
        widgets::dialog_row(ui, |ui| {
            if codec.is_some() {
                if widgets::primary_button(ui, "Export movie…", true).clicked() {
                    self.start(ctx, s, folder, codec.clone(), "mp4");
                }
            } else if widgets::primary_button(ui, "Download codec for movies", !downloading)
                .on_hover_text(crate::codec::NOTICE)
                .clicked()
            {
                request.download_codec = true;
            }
            if ui.button("Export images…").clicked() {
                self.start(ctx, s, folder, None, "png");
            }
        });
        if downloading {
            ui.horizontal(|ui| {
                symphony_ui::feedback::spinner(ui, 14.0);
                ui.label("Downloading OpenH264 from Cisco");
            });
        }
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        s: &Session,
        folder: &Path,
        codec: Option<PathBuf>,
        ext: &str,
    ) {
        let name = format!("{} time-lapse.{ext}", s.name());
        let Some(mut out) = rfd::FileDialog::new()
            .set_title("Export the time-lapse")
            .set_file_name(name)
            .add_filter(ext, &[ext])
            .save_file()
        else {
            return;
        };
        if out.extension().is_none() {
            out.set_extension(ext);
        }
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (folder, short, stop, ctx) =
            (folder.to_owned(), self.short, cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let step = |d, t| {
                let _ = tx.send(Progress::Step(d, t));
                ctx.request_repaint();
            };
            let r = export(&folder, &out, codec.as_deref(), short, &stop, &step);
            let _ = tx.send(Progress::Done(r));
            ctx.request_repaint();
        });
        self.result = None;
        self.exporting = Some(Exporting {
            rx,
            cancel,
            done: 0,
            total: 0,
        });
    }
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::dense())
            .color(theme::TEXT_SECONDARY),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_ids_are_valid_links_and_differ() {
        let (a, b) = (new_id(), new_id());
        assert_ne!(a, b);
        for id in [a, b] {
            assert!(TimelapseLink { id, paused: false }.is_valid());
        }
    }

    #[test]
    fn a_link_cant_name_a_folder_outside_symphonys() {
        for id in ["../../Documents", "abc/def0123", "ABCDEF0123", ""] {
            let link = TimelapseLink {
                id: id.into(),
                paused: false,
            };
            assert!(
                folder(Some(Path::new("/store")), None, &link).is_none(),
                "{id}"
            );
        }
    }

    #[test]
    fn pictures_are_at_most_1080p_with_even_sides() {
        let mut scene = Scene::new(symphony_core::doc::Settings::default());
        scene.settings.width = 4097;
        scene.settings.height = 2161;
        let (w, h) = picture_size(&scene);
        assert!(w <= MAX_SIDE && w % 2 == 0 && h % 2 == 0, "{w}x{h}");
    }

    #[test]
    fn a_recording_exports_as_images_and_as_a_movie() {
        let root = std::env::temp_dir().join(format!("symphony-tl-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("rec");
        let mut w = Writer::open(&folder.join(tl::FILE)).unwrap();
        for i in 0..5u32 {
            let mut p = image::RgbaImage::from_pixel(64, 36, image::Rgba([255, 255, 255, 255]));
            p.put_pixel(i * 10, 10, image::Rgba([0, 0, 0, 255]));
            w.add(&p).unwrap();
        }
        let stop = AtomicBool::new(false);
        let out = root.join("shot.png");
        export(&folder, &out, None, false, &stop, &|_, _| {}).unwrap();
        let last = image::open(symphony_render::numbered(&out, 5))
            .unwrap()
            .to_rgba8();
        assert_eq!(last.get_pixel(40, 10).0, [0, 0, 0, 255]);
        // A movie needs Cisco's codec: only where it's been downloaded.
        if let Some(codec) = crate::codec::installed() {
            let movie = root.join("shot.mp4");
            export(&folder, &movie, Some(&codec), true, &stop, &|_, _| {}).unwrap();
            assert!(std::fs::metadata(&movie).unwrap().len() > 100);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn moving_a_recording_into_a_project_and_back_keeps_it_whole() {
        let root = std::env::temp_dir().join(format!("symphony-tl-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (outside, inside) = (
            root.join("store").join("abc"),
            root.join("p.symphony").join(IN_PROJECT),
        );
        let mut w = Writer::open(&outside.join(tl::FILE)).unwrap();
        w.add(&image::RgbaImage::new(8, 8)).unwrap();
        drop(w);
        move_folder(&outside, &inside).unwrap();
        assert!(packed(&root.join("p.symphony")));
        assert!(!outside.exists());
        // Never over another recording.
        let mut other = Writer::open(&outside.join(tl::FILE)).unwrap();
        other.add(&image::RgbaImage::new(8, 8)).unwrap();
        assert!(move_folder(&inside, &outside).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
