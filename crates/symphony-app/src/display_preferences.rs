//! Resolve OS accessibility requests without overwriting the artist's settings.
use eframe::egui;
use symphony_ui::theme;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Display {
    reduce_motion: bool,
    reduce_transparency: bool,
    contrast: bool,
}

impl Display {
    pub fn system(follow: bool) -> Self {
        #[cfg(target_os = "macos")]
        if follow {
            let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
            return Self {
                reduce_motion: workspace.accessibilityDisplayShouldReduceMotion(),
                reduce_transparency: workspace.accessibilityDisplayShouldReduceTransparency(),
                contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
            };
        }
        let _ = follow;
        Self::default()
    }

    fn resolve(self, effects: bool, animations: bool) -> (bool, bool) {
        (
            effects && !self.reduce_transparency,
            effects && animations && !self.reduce_motion,
        )
    }

    pub fn apply(self, ctx: &egui::Context, effects: bool, animations: bool) {
        let (glass, motion) = self.resolve(effects, animations);
        theme::set_effects(ctx, glass);
        theme::set_motion(ctx, motion);
        theme::set_contrast(ctx, self.contrast);
    }
}

#[test]
fn motion_and_transparency_are_independent() {
    let mut display = Display::default();
    assert_eq!(display.resolve(false, true), (false, false));
    display.reduce_motion = true;
    assert_eq!(display.resolve(true, true), (true, false));
    display.reduce_motion = false;
    display.reduce_transparency = true;
    assert_eq!(display.resolve(true, true), (false, true));
    assert_eq!(display.resolve(true, false), (false, false));
}
