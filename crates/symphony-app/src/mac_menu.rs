//! Native menus mirror the editor registry. AppKit sends an intent, and the
//! editor rechecks focus and availability on its next frame before running it.
use super::{extras, keymap, menu, views, Action, PrefsPage, SymphonyApp, View, Workspace};
use crate::menu::{Item, Special as M};
use crate::search::Command;
use eframe::egui;
use objc2::{define_class, msg_send, rc::Retained, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use std::cell::{Cell, RefCell};

#[derive(Clone, PartialEq)]
enum Intent {
    Run(Command),
    Special(M),
}
#[derive(PartialEq)]
enum Row {
    Sep,
    Group(String, Vec<Row>),
    Button(String, Intent, bool, bool),
}
impl Row {
    fn run(label: impl Into<String>, cmd: Command) -> Self {
        Self::Button(label.into(), Intent::Run(cmd), true, false)
    }
    fn special(label: &str, m: M) -> Self {
        Self::Button(label.into(), Intent::Special(m), true, false)
    }
}

impl SymphonyApp {
    fn native_rows(&self, items: &[Item]) -> Vec<Row> {
        let mut rows = Vec::new();
        for item in items {
            match *item {
                Item::Sep => {
                    if !rows.is_empty() && !matches!(rows.last(), Some(Row::Sep)) {
                        rows.push(Row::Sep)
                    }
                }
                Item::Sub(name, inner) => {
                    let nested = self.native_rows(inner);
                    if !nested.is_empty() {
                        rows.push(Row::Group(name.into(), nested))
                    }
                }
                Item::Do(a) => {
                    if !self.workspace.allows_action(a)
                        || (a == Action::SwitchOverlayUnderlay && !self.s.overlay_underlay)
                    {
                        continue;
                    }
                    let mut label = menu::label(a);
                    let operation = match a {
                        Action::Undo => self.s.history.undo_name(),
                        Action::Redo => self.s.history.redo_name(),
                        _ => None,
                    };
                    if let Some(op) = operation {
                        label.push(' ');
                        label.push_str(op)
                    }
                    // Informational only. Registering key equivalents here would
                    // intercept contextual keys before egui knows who owns them.
                    let key = keymap::label(self.profile, a);
                    if !key.is_empty() {
                        label.push_str("    ");
                        label.push_str(&key)
                    }
                    rows.push(Row::Button(
                        label,
                        Intent::Run(Command::Action(a)),
                        self.menu_enabled(a),
                        self.menu_tick(a).unwrap_or(false),
                    ));
                }
                Item::Special(m) => match m {
                    M::Quit | M::Preferences | M::Version => (),
                    M::ExportGif => rows.push(Row::run(
                        "Animated GIF…",
                        Command::OpenExport(symphony_render::Format::AnimatedGif),
                    )),
                    M::ExportPng => rows.push(Row::run(
                        "Image sequence (PNG)…",
                        Command::OpenExport(symphony_render::Format::PngSequence),
                    )),
                    M::ExportMovie => rows.push(Row::run(
                        "Movie (H.264 MP4)…",
                        Command::OpenExport(symphony_render::Format::Mp4Movie),
                    )),
                    M::TimeLapse => rows.push(Row::special("Time-lapse…", m)),
                    M::Manual => rows.push(Row::special("Manual", m)),
                    M::Shortcuts => rows.push(Row::special("Keyboard shortcuts", m)),
                    M::Licences => rows.push(Row::special("Licences", m)),
                    M::IconSheet => {
                        if cfg!(debug_assertions) {
                            rows.push(Row::special("Icon sheet", m))
                        }
                    }
                    M::Update => rows.push(Row::run("Update Symphony…", Command::UpdateApp)),
                    M::Views => {
                        for v in View::ALL
                            .into_iter()
                            .filter(|v| self.workspace.allows_view(*v))
                        {
                            rows.push(Row::run(v.title(), Command::ShowView(v)))
                        }
                    }
                    M::NodeGroups => {
                        for group in views::node::LIBRARY_GROUPS {
                            let nodes: Vec<_> = views::node::insertable(group)
                                .into_iter()
                                .map(|kind| {
                                    Row::run(views::node::kind_label(&kind), Command::AddNode(kind))
                                })
                                .collect();
                            if !nodes.is_empty() {
                                rows.push(Row::Group(group.to_string(), nodes))
                            }
                        }
                    }
                    M::ExtraGroups => {
                        let mut extra: Vec<_> = self
                            .extras
                            .iter()
                            .filter(|e| {
                                matches!(
                                    e.manifest.kind.as_str(),
                                    extras::NODE_GROUP | extras::NODE
                                )
                            })
                            .map(|e| Row::run(&e.manifest.name, Command::AddExtra(e.dir.clone())))
                            .collect();
                        extra.push(Row::special("Find more…", m));
                        rows.push(Row::Group("Extra tools".into(), extra))
                    }
                    M::InsertFrames => rows.push(Row::special("Insert in-betweens…", m)),
                    M::RemoveFrames => rows.push(Row::special("Remove frames…", m)),
                    M::SceneLength => rows.push(Row::special("Scene length…", m)),
                    M::FrameRate => rows.push(Row::Group(
                        "Frame rate".into(),
                        symphony_ui::widgets::FRAME_RATES
                            .into_iter()
                            .map(|rate| {
                                Row::Button(
                                    format!("{rate} fps"),
                                    Intent::Run(Command::SetFrameRate(rate)),
                                    true,
                                    rate == self.s.doc.settings.fps,
                                )
                            })
                            .collect(),
                    )),
                },
            }
        }
        if matches!(rows.last(), Some(Row::Sep)) {
            rows.pop();
        }
        rows
    }

    fn native_dispatch(&mut self, ctx: &egui::Context, action: Intent) {
        match action {
            Intent::Run(Command::Action(a)) if !self.menu_enabled(a) => (),
            Intent::Run(cmd) => self.run_command(ctx, cmd),
            Intent::Special(m) => match m {
                M::TimeLapse => self.timelapse.open = true,
                M::Manual => self.show_manual(ctx),
                M::Shortcuts => {
                    self.manual.open("shortcuts", None);
                    self.show_manual(ctx)
                }
                M::Licences => self.show_licences = true,
                M::IconSheet => self.show_icon_sheet = true,
                M::ExtraGroups => {
                    self.prefs_page = PrefsPage::Ai;
                    self.open_preferences()
                }
                M::InsertFrames | M::RemoveFrames | M::SceneLength => {
                    let mut p =
                        views::palette::PaletteState::new(ctx.content_rect().center(), None);
                    p.query = match m {
                        M::InsertFrames => format!("insert {} frames", self.inbetween_count.max(1)),
                        M::RemoveFrames => format!("remove {} frames", self.inbetween_count.max(1)),
                        _ => format!("scene length {}", self.s.length()),
                    };
                    self.palette = Some(p);
                }
                _ => (),
            },
        }
    }
}

#[derive(Default)]
struct Actions {
    blocked: Cell<bool>,
    commands: RefCell<Vec<Intent>>,
    pending: RefCell<Option<Intent>>,
    ctx: RefCell<Option<egui::Context>>,
}
define_class!(
    // SAFETY: plain NSObject subclass, confined to AppKit's main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Actions]
    struct SymphonyMenuTarget;
    impl SymphonyMenuTarget {
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, _item: &NSMenuItem) -> bool {
            _item.tag() == -2 || !self.ivars().blocked.get()
        }
        // SAFETY: only installed on NSMenuItem senders below.
        #[unsafe(method(symphonyChoose:))]
        fn choose(&self, sender:&NSMenuItem){
            let state=self.ivars();
            if sender.tag() == -2 {
                // Route the system Quit command through the same unsaved-work
                // guard as a click on the window close button.
                if let Some(ctx) = state.ctx.borrow().as_ref() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx.request_repaint();
                }
                return;
            }
            if state.blocked.get() { return; }
            if sender.tag() == -1 {
                state.pending.replace(Some(Intent::Run(Command::OpenPreferences)));
                if let Some(ctx)=state.ctx.borrow().as_ref(){ctx.request_repaint()}
                return;
            }
            if let Some(action)=state.commands.borrow().get(sender.tag() as usize){
                state.pending.replace(Some(action.clone()));
                if let Some(ctx)=state.ctx.borrow().as_ref(){ctx.request_repaint()}
            }
        }
    }
);

fn populate(mtm: MainThreadMarker, menu: &NSMenu, rows: &[Row], target: &SymphonyMenuTarget) {
    for row in rows {
        let item = NSMenuItem::new(mtm);
        match row {
            Row::Sep => {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            }
            Row::Group(name, children) => {
                let title = NSString::from_str(name);
                item.setTitle(&title);
                let sub = NSMenu::new(mtm);
                sub.setTitle(&title);
                sub.setAutoenablesItems(false);
                populate(mtm, &sub, children, target);
                item.setSubmenu(Some(&sub));
            }
            Row::Button(name, intent, enabled, checked) => {
                item.setTitle(&NSString::from_str(name));
                let mut commands = target.ivars().commands.borrow_mut();
                item.setTag(commands.len() as isize);
                commands.push(intent.clone());
                // SAFETY: the main-thread target outlives its menu items.
                unsafe {
                    item.setTarget(Some(target));
                    item.setAction(Some(sel!(symphonyChoose:)));
                }
                item.setEnabled(*enabled);
                item.setState(isize::from(*checked));
            }
        }
        menu.addItem(&item);
    }
}

struct Bar {
    target: Retained<SymphonyMenuTarget>,
    rows: Vec<Row>,
    blocked: bool,
    last: f64,
    review_effect: Option<bool>,
    settings: Retained<NSMenuItem>,
    installed: Vec<Retained<NSMenuItem>>,
}
thread_local! {static BAR:RefCell<Option<Bar>>=const { RefCell::new(None) };}
pub fn sync(app: &mut SymphonyApp, ctx: &egui::Context) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(root) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return;
    };
    let blocked = app.welcome.is_some()
        || app.preferences_owns_input(ctx)
        || app.palette.is_some()
        || app.pending.is_some()
        || app.save_dialog.is_some()
        || app.versions.is_some()
        || app.error.is_some()
        || app.opening.is_some()
        || !app.recovered.is_empty()
        || ctx.text_edit_focused()
        || ctx.memory(|m| m.top_modal_layer().is_some());
    let now = ctx.input(|i| i.time);
    BAR.with_borrow_mut(|slot| {
        let bar = slot.get_or_insert_with(|| {
            let this = SymphonyMenuTarget::alloc(mtm).set_ivars(Actions::default());
            // SAFETY: NSObject initializer on a freshly allocated subclass.
            let target: Retained<SymphonyMenuTarget> = unsafe { msg_send![super(this), init] };
            target.ivars().ctx.replace(Some(ctx.clone()));
            let settings = NSMenuItem::new(mtm);
            settings.setTitle(&NSString::from_str("Settings…"));
            settings.setTag(-1);
            // SAFETY: AppKit only sends this selector from the settings item.
            unsafe {
                settings.setTarget(Some(&target));
                settings.setAction(Some(sel!(symphonyChoose:)));
            }
            if let Some(application) = root.itemAtIndex(0).and_then(|item| item.submenu()) {
                for index in 0..application.numberOfItems() {
                    if let Some(item) = application
                        .itemAtIndex(index)
                        .filter(|item| item.keyEquivalent().to_string() == "q")
                    {
                        item.setTag(-2);
                        // SAFETY: same NSMenuItem target/action as Settings.
                        unsafe {
                            item.setTarget(Some(&target));
                            item.setAction(Some(sel!(symphonyChoose:)));
                        }
                    }
                }
                let at = application.numberOfItems().min(2);
                application.insertItem_atIndex(&settings, at);
                application.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), at + 1);
            }
            Bar {
                settings,
                target,
                rows: Vec::new(),
                blocked: false,
                last: f64::NEG_INFINITY,
                review_effect: None,
                installed: Vec::new(),
            }
        });
        bar.target.ivars().blocked.set(blocked);
        if let Some(intent) = bar.target.ivars().pending.take() {
            if !blocked {
                app.native_dispatch(ctx, intent)
            }
            bar.last = f64::NEG_INFINITY;
            ctx.request_repaint();
            return;
        }
        // Refresh on completed interactions, with a slower fallback for
        // background changes. Never schedule repaints just to update menus.
        let changed = ctx.input(|i| {
            i.pointer.any_released()
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                })
        });
        if blocked == bar.blocked
            && (blocked || (!changed && now - bar.last < 0.5))
            && !bar.rows.is_empty()
        {
            return;
        }
        bar.last = now;
        let shortcut = if app.mac_settings_shortcut() { "," } else { "" };
        if bar.settings.keyEquivalent().to_string() != shortcut {
            bar.settings.setKeyEquivalent(&NSString::from_str(shortcut));
        }
        let rows: Vec<Row> = menu::BAR
            .iter()
            .filter(|(title, _)| {
                app.workspace != Workspace::Drawing || !matches!(*title, "Play" | "Scene")
            })
            .map(|(title, items)| Row::Group((*title).into(), app.native_rows(items)))
            .collect();
        let state_changed = blocked != bar.blocked;
        bar.blocked = blocked;
        if rows == bar.rows {
            if state_changed {
                for (item, row) in bar.installed.iter().zip(&rows) {
                    if let (Row::Group(_, children), Some(sub)) = (row, item.submenu()) {
                        update_enabled(&sub, children, blocked);
                    }
                }
            }
        } else {
            for item in bar.installed.drain(..) {
                root.removeItem(&item)
            }
            bar.target.ivars().commands.borrow_mut().clear();
            let start = root.numberOfItems();
            populate(mtm, &root, &rows, &bar.target);
            for index in start..root.numberOfItems() {
                if let Some(item) = root.itemAtIndex(index) {
                    if let Some(sub) = item.submenu() {
                        sub.setAutoenablesItems(false);
                        if let (true, Row::Group(_, children)) =
                            (blocked, &rows[bar.installed.len()])
                        {
                            update_enabled(&sub, children, true);
                        }
                    }
                    bar.installed.push(item);
                }
            }
        }
        if !blocked
            && app.shot.is_some()
            && std::env::var_os("SYMPHONY_SHOT_NATIVE_SETTINGS").is_some()
        {
            // Exercise AppKit target/action in a throwaway screenshot session.
            let view = root
                .itemWithTitle(&NSString::from_str("View"))
                .unwrap()
                .submenu()
                .unwrap();
            let show = view
                .itemWithTitle(&NSString::from_str("Show"))
                .unwrap()
                .submenu()
                .unwrap();
            let commands = bar.target.ivars().commands.borrow();
            let index = (0..show.numberOfItems())
                .find(|&i| {
                    let item = show.itemAtIndex(i).unwrap();
                    !item.isSeparatorItem()
                        && matches!(
                            commands.get(item.tag() as usize),
                            Some(Intent::Run(Command::Action(Action::ToggleCameraEffects)))
                        )
                })
                .unwrap();
            drop(commands);
            let checked = show.itemAtIndex(index).unwrap().state() != 0;
            assert_eq!(checked, app.camera.render_effects);
            if bar.review_effect.is_none() {
                bar.review_effect = Some(checked);
                show.performActionForItemAtIndex(index);
                bar.rows = rows;
                return;
            }
            assert_ne!(bar.review_effect, Some(checked));
            eprintln!("Native View > Show toggled Camera effects and updated its checkmark");
            let application = root.itemAtIndex(0).unwrap().submenu().unwrap();
            application.performActionForItemAtIndex(application.indexOfItem(&bar.settings));
            assert!(matches!(
                *bar.target.ivars().pending.borrow(),
                Some(Intent::Run(Command::OpenPreferences))
            ));
        }
        if blocked
            && app.shot.is_some()
            && std::env::var_os("SYMPHONY_SHOT_NATIVE_SETTINGS").is_some()
        {
            assert!(app.show_preferences);
            assert!(!bar.installed[0]
                .submenu()
                .unwrap()
                .itemAtIndex(0)
                .unwrap()
                .isEnabled());
            eprintln!("Native Settings opened, editor commands disabled");
        }
        bar.rows = rows;
    });
}

fn update_enabled(menu: &NSMenu, rows: &[Row], blocked: bool) {
    for (i, row) in rows.iter().enumerate() {
        if let Some(item) = menu.itemAtIndex(i as isize) {
            match row {
                Row::Sep => (),
                Row::Button(_, _, enabled, _) => item.setEnabled(!blocked && *enabled),
                Row::Group(_, children) => {
                    item.setEnabled(!blocked);
                    if let Some(sub) = item.submenu() {
                        update_enabled(&sub, children, blocked)
                    }
                }
            }
        }
    }
}
