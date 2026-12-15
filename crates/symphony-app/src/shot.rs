//! Screenshot mode for design reviews (ENGINEERING E11.5). With
//! `SYMPHONY_SCREENSHOT=out.png`, the app renders a few frames, saves a PNG
//! of its own window and quits. It captures only Symphony and needs no OS
//! screen-recording permission. `SYMPHONY_WORKSPACE` picks the workspace.
//! See scripts/screenshot.sh.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{self, ColorImage};

pub struct Shot {
    path: String,
    frames: u32,
    requested: bool,
    done: Arc<AtomicBool>,
}

impl Shot {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var("SYMPHONY_SCREENSHOT").ok()?;
        Some(Shot {
            path,
            frames: 0,
            requested: false,
            done: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Call once per frame.
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        if self.done.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint();
        // SYMPHONY_SHOT_SCALE=2: render at twice the size, for sharp images
        // on high-density screens (pair it with a doubled SHOT_SIZE).
        // Always set, so one run's scale never carries into the next
        // through the throwaway state folder.
        if self.frames == 1 {
            let z = std::env::var("SYMPHONY_SHOT_SCALE")
                .ok()
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(1.0);
            ctx.set_zoom_factor(z.clamp(0.5, 4.0));
        }
        // Review sizes (SYMPHONY_SHOT_SIZE=1280x800): resize once the window
        // exists, so a maximised or remembered window can't override it.
        if self.frames == 2 {
            if let Some((w, h)) = std::env::var("SYMPHONY_SHOT_SIZE").ok().and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
            }) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
            }
        }
        // A few frames and half a second first, so fonts and layout have
        // settled and opening fades (windows, panels) have finished.
        // SYMPHONY_SHOT_DELAY=20 waits longer, for a test that drives the
        // app from outside (a browser paired with Devices) before the shot.
        let wait = std::env::var("SYMPHONY_SHOT_DELAY")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.5);
        let settled = ctx.input(|i| i.time) >= wait;
        let min_frames = if std::env::var("SYMPHONY_SHOT_DETACHED").as_deref() == Ok("check") {
            28
        } else {
            20
        };
        if self.frames >= min_frames && settled && !self.requested {
            self.requested = true;
            let (path, done, ctx2) = (self.path.clone(), self.done.clone(), ctx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                egui::ScreenshotCallback::new(move |img: Arc<ColorImage>| {
                    let [w, h] = img.size;
                    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    match image::RgbaImage::from_raw(w as u32, h as u32, bytes)
                        .map(|i| i.save(&path))
                    {
                        Some(Ok(())) => println!("Saved {path} ({w}x{h})"),
                        Some(Err(e)) => eprintln!("Couldn't save {path}: {e}"),
                        None => eprintln!("Screenshot had the wrong size"),
                    }
                    done.store(true, Ordering::SeqCst);
                    ctx2.request_repaint();
                }),
            ));
        }
    }
}

pub(super) fn preferences_pointer(ctx: &egui::Context, raw: &mut egui::RawInput) {
    // Synthetic mouse events belong only to the isolated 960 x 600 test scene.
    let n = ctx.cumulative_frame_nr();
    if (16..=21).contains(&n) {
        let pos = egui::pos2(320. + (n - 16) as f32 * 14., 210.);
        raw.events.push(egui::Event::PointerMoved(pos));
        if n == 17 || n == 21 {
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: n == 17,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
}
impl crate::SymphonyApp {
    pub(super) fn checking_preferences(&self) -> bool {
        self.shot.is_some()
            && std::env::var_os("SYMPHONY_SHOT_EMPTY").is_some()
            && std::env::var("SYMPHONY_SHOT_DETACHED").as_deref() == Ok("check")
    }
    // Exercise real child-window creation and close events in an isolated review session.
    pub(super) fn check_preferences_window(&mut self, ctx: &egui::Context) {
        let id = crate::preferences_viewport();
        let exists = ctx.input(|i| i.raw.viewports.contains_key(&id));
        match ctx.cumulative_frame_nr() {
            3 => {
                assert!(exists);
                self.open_preferences();
            }
            6 => {
                assert!(exists);
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Close);
            }
            11 => {
                assert!(!self.show_preferences && !exists);
                self.open_preferences();
            }
            13 => {
                assert!(self.show_preferences && exists);
                eprintln!("Preferences closed and reopened independently");
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.pen = None;
                self.s.tool = crate::Tool::Brush;
            }
            23 => {
                assert!(self.show_preferences && exists);
                // A scene's version advances on undo too. Inspect artwork directly.
                let count = |s: &crate::session::Session| {
                    s.doc
                        .drawings
                        .values()
                        .map(|d| d.strokes.len())
                        .sum::<usize>()
                };
                assert_eq!(count(&self.s), 1);
                self.s.undo();
                assert_eq!(count(&self.s), 0);
                self.s.redo();
                assert_eq!(count(&self.s), 1);
                self.s.undo();
                assert_eq!(count(&self.s), 0);
                eprintln!("Canvas stroke, undo and redo passed with Preferences open");
            }
            _ => (),
        }
    }
}

/// Review a split effect, reversed port order and a detached experiment together.
pub(super) fn branch_scene(
    s: &mut crate::session::Session,
    view: &mut crate::views::node::NodeViewState,
) {
    use symphony_core::graph::{Effect, NodeKind};
    let g = &mut s.doc.graph;
    let drawing = s.doc.layers[0].node;
    let combine = s.doc.composite;
    let blur = || {
        NodeKind::Effect(Effect::Blur {
            radius: 8.,
            mode: Default::default(),
        })
    };
    let soft = g.add("Soft edge", blur());
    let glow = g.add(
        "Glow strength",
        NodeKind::Effect(Effect::Opacity { amount: 0.6 }),
    );
    let crisp = g.add("Detail", NodeKind::Effect(Effect::Opacity { amount: 0.9 }));
    let branch = g.add("Head pass", NodeKind::Composite);
    let spare = g.add("Spare blur", blur());
    g.connect(drawing, soft, 0);
    g.connect(soft, glow, 0);
    g.connect(drawing, crisp, 0);
    g.connect(crisp, branch, 0);
    g.connect(glow, branch, 1);
    g.connect(s.doc.layers[1].node, combine, 0);
    g.connect(branch, combine, 1);
    g.connect(s.doc.layers[2].node, combine, 2);
    s.select_graph_node(soft, true);
    crate::views::node::arrange(s, view);
    if std::env::var_os("SYMPHONY_SHOT_CROSSINGS").is_some() {
        let positions = &mut s.doc.node_positions;
        let left = s.doc.layers[1].peg;
        let right = s.doc.layers[2].peg;
        // Hand-placed example with clear space between the two rows.
        positions.insert(spare, [242., 203.]);
        positions.insert(left, [455., 145.]);
        positions.insert(right, [225., 145.]);
        positions.insert(s.doc.layers[1].node, [225., 298.]);
        positions.insert(s.doc.layers[2].node, [455., 298.]);
    }
}
