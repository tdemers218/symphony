//! The Camera node's own settings, as on a real camera: what's in focus
//! (depth of field, from each layer's depth), how it takes the light
//! (exposure, white balance, glow, vignette) and what it records on (the
//! look: lens flaws, film, VHS). All of it happens in the camera, after the
//! scene is composited, so it reaches every export and the Camera view.

use crate::anim::Value;
use crate::graph::{Bokeh, NodeId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraSettings {
    /// The kind of lens: its shape of picture and its own blur.
    pub lens: Lens,
    pub focus: DepthOfField,
    pub light: Light,
    pub look: Look,
}

impl CameraSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Anything changes the picture after it's composited (the lens, the
    /// light or the look). Depth of field happens while compositing.
    pub fn post(&self) -> bool {
        self.lens.changes_picture() || self.light.changes_picture() || self.look.changes_picture()
    }

    /// Anything at all changes the picture.
    pub fn active(&self) -> bool {
        self.focus.on || self.post()
    }

    /// The settings that can have keys, with their names.
    pub fn values_mut(&mut self) -> [(&'static str, &mut Value); 3] {
        [
            ("Focus distance", &mut self.focus.depth),
            ("Aperture", &mut self.focus.aperture),
            ("Exposure", &mut self.light.exposure),
        ]
    }
}

/// What the camera focuses on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusOn {
    /// Depth 0, where artwork sits unless a peg moves it in Z.
    #[default]
    Stage,
    /// A layer's drawing node: focus follows it as it moves in depth.
    Layer(NodeId),
    /// A depth set by hand (`DepthOfField::depth`), which can have keys
    /// for a focus pull.
    Depth,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DepthOfField {
    pub on: bool,
    pub focus: FocusOn,
    /// The depth in focus with `FocusOn::Depth`, in scene units (as a
    /// peg's Z: more is farther from the camera).
    pub depth: Value,
    /// The f-number: lower blurs more (f/1.4), higher keeps more sharp
    /// (f/16).
    pub aperture: Value,
    /// Blur in the lens's shape (bright spots become disks or polygons)
    /// instead of a soft blur.
    pub bokeh: Option<Bokeh>,
}

impl Default for DepthOfField {
    fn default() -> Self {
        DepthOfField {
            on: false,
            focus: FocusOn::Stage,
            depth: Value::Constant(0.0),
            aperture: Value::Constant(2.8),
            bokeh: None,
        }
    }
}

/// How much a stage-wide picture blurs at f/1 for a plane twice as far as
/// the focus, as a share of the picture's width. Gives a 20 px radius at
/// f/2.8 on a 1920-wide picture.
const BLUR_AT_F1: f32 = 0.12;

/// How much blur still reads as sharp, as a share of the picture's width
/// (about 1.5 px on a 1920-wide picture): a lens's "circle of confusion".
const SHARP: f32 = 0.0008;

impl DepthOfField {
    pub const APERTURES: [f32; 9] = [1.4, 2.0, 2.8, 4.0, 5.6, 8.0, 11.0, 16.0, 22.0];

    /// The depth (a peg's Z) in focus on `frame`. `layer` gives a layer's
    /// depth by its drawing node; one not showing leaves the stage in focus.
    pub fn focus_depth(&self, frame: u32, layer: impl Fn(NodeId) -> Option<f32>) -> f32 {
        let depth = match self.focus {
            FocusOn::Stage => 0.0,
            FocusOn::Depth => self.depth.at(frame),
            FocusOn::Layer(node) => layer(node).unwrap_or(0.0),
        };
        if depth.is_finite() {
            depth
        } else {
            0.0
        }
    }

    /// The nearest and farthest distances from the camera that still look
    /// sharp, with `focus` in focus: the depth of field, as a lens's scale
    /// marks it. The far end is infinite once everything behind is sharp.
    pub fn sharp_range(&self, frame: u32, focus: f32, zoom: f32) -> (f32, f32) {
        // blur(d) = c |d - focus| / d, solved for blur = SHARP each side.
        let c = self.blur(frame, 2.0 * focus, focus, zoom) * 2.0;
        if c.is_nan() || c <= 0.0 || !focus.is_finite() {
            return (0.0, f32::INFINITY);
        }
        let near = c * focus / (c + SHARP);
        let far = if c > SHARP {
            c * focus / (c - SHARP)
        } else {
            f32::INFINITY
        };
        (near, far)
    }

    /// The blur radius, as a share of the picture's width, for a plane
    /// `distance` from the camera when `focus` is in focus. As in a lens,
    /// it grows with the distance from focus over the distance from the
    /// camera, with the lens's length (`zoom`, the camera's framing scale)
    /// and with a wider aperture.
    pub fn blur(&self, frame: u32, distance: f32, focus: f32, zoom: f32) -> f32 {
        let n = self.aperture.at(frame);
        let n = if n.is_finite() {
            n.clamp(0.7, 64.0)
        } else {
            2.8
        };
        if !(distance > 0.0 && focus > 0.0) || !zoom.is_finite() {
            return 0.0;
        }
        let blur = BLUR_AT_F1 * zoom.clamp(0.1, 10.0) / n * (distance - focus).abs() / distance;
        // A tenth of the picture is already a blur nothing reads through.
        blur.min(0.1)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Light {
    /// Off keeps the settings but leaves the picture as it is.
    pub on: bool,
    /// In stops: +1 doubles the light, -1 halves it.
    pub exposure: Value,
    /// Cooler (below 0, blue) or warmer (above 0, orange), -1 to 1.
    pub temperature: f32,
    /// Greener (below 0) or more magenta (above 0), -1 to 1.
    pub tint: f32,
    /// 0 is grey, 1 as it is, 2 doubled.
    pub saturation: f32,
    /// Bright parts glow into what's around them, 0 to 1.
    pub glow: f32,
    /// How bright a part must be to glow, 0 to 1.
    pub glow_threshold: f32,
    /// How far the glow spreads, in stage pixels.
    pub glow_size: f32,
    /// Film's red-orange halo around bright edges, 0 to 1.
    pub halation: f32,
    /// Darker corners, 0 to 1.
    pub vignette: f32,
    /// Ghosts of bright lights across the picture, 0 to 1.
    pub flare: f32,
}

impl Light {
    pub fn changes_picture(&self) -> bool {
        self.on
            && *self
                != (Light {
                    on: true,
                    ..Light::default()
                })
    }
}

impl Default for Light {
    fn default() -> Self {
        Light {
            on: true,
            exposure: Value::Constant(0.0),
            temperature: 0.0,
            tint: 0.0,
            saturation: 1.0,
            glow: 0.0,
            glow_threshold: 0.75,
            glow_size: 24.0,
            halation: 0.0,
            vignette: 0.0,
            flare: 0.0,
        }
    }
}

/// What the camera records on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Medium {
    #[default]
    Digital,
    Film,
    Vhs,
}

impl Medium {
    pub const ALL: [Medium; 3] = [Medium::Digital, Medium::Film, Medium::Vhs];

    pub fn title(self) -> &'static str {
        match self {
            Medium::Digital => "Digital",
            Medium::Film => "Film",
            Medium::Vhs => "VHS",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Off keeps the settings but leaves the picture as it is.
    pub on: bool,
    /// Colour fringes toward the corners, in stage pixels at the edge.
    pub fringe: f32,
    /// Lost sharpness, 0 to 1 (a cheap lens or a low resolution).
    pub softness: f32,
    /// Grain or noise, 0 to 1, new on every frame.
    pub grain: f32,
    pub medium: Medium,
    /// Film: the picture shifts a little each frame in the gate, 0 to 1.
    pub weave: f32,
    /// Film: brightness flickers from frame to frame, 0 to 1.
    pub flicker: f32,
    /// Film: dust and hairs, a few each frame, 0 to 1.
    pub dust: f32,
    /// VHS: colour smears sideways past the edges, 0 to 1.
    pub bleed: f32,
    /// VHS: dark lines across the picture, 0 to 1.
    pub scanlines: f32,
    /// VHS: rows jitter sideways, with a band of noise rolling through,
    /// 0 to 1.
    pub tracking: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            on: true,
            fringe: 0.0,
            softness: 0.0,
            grain: 0.0,
            medium: Medium::Digital,
            weave: 0.0,
            flicker: 0.0,
            dust: 0.0,
            bleed: 0.0,
            scanlines: 0.0,
            tracking: 0.0,
        }
    }
}

impl Look {
    pub fn changes_picture(&self) -> bool {
        self.on
            && *self
                != (Look {
                    on: true,
                    ..Look::default()
                })
    }
}

/// The lens: most keep the picture's shape; some bend it or blur parts of
/// it by where they are in the picture, as special lenses do.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lens {
    /// Straight lines stay nearly straight. `distortion` below 0 bows them
    /// out (barrel), above 0 in (pincushion), -1 to 1.
    Standard { distortion: f32 },
    /// The picture bends around its middle, 0 to 1; `circular` shows the
    /// round image a full fisheye makes, black outside it.
    Fisheye { amount: f32, circular: bool },
    /// Cinema's widescreen lens: out-of-focus blur and bokeh are taller
    /// than wide by `squeeze` (1.33 or 2), and bright lights throw long
    /// blue `streaks` (0 to 1).
    Anamorphic { squeeze: f32, streaks: f32 },
    /// A tilted lens: only a band across the picture is sharp, which makes
    /// a scene look like a miniature. `angle` in degrees, `position` from
    /// -1 (top) to 1 (bottom), `width` of the sharp band 0 to 1, `blur` in
    /// stage pixels at the edges.
    TiltShift {
        angle: f32,
        position: f32,
        width: f32,
        blur: f32,
    },
    /// A sharp spot (`centre` from -1 to 1 each way, `size` 0 to 1) and
    /// blur around it, as with a Lensbaby.
    SweetSpot {
        centre: [f32; 2],
        size: f32,
        blur: f32,
    },
    /// A Petzval portrait lens: the background swirls around the middle,
    /// more toward the edges, 0 to 1.
    Swirl { amount: f32 },
    /// No glass at all: everything a little soft (`softness` 0 to 1) and
    /// dark toward the edges (`falloff` 0 to 1).
    Pinhole { softness: f32, falloff: f32 },
}

impl Default for Lens {
    fn default() -> Self {
        Lens::Standard { distortion: 0.0 }
    }
}

impl Lens {
    pub const KINDS: [Lens; 7] = [
        Lens::Standard { distortion: 0.0 },
        Lens::Fisheye {
            amount: 0.7,
            circular: false,
        },
        Lens::Anamorphic {
            squeeze: 1.33,
            streaks: 0.4,
        },
        Lens::TiltShift {
            angle: 0.0,
            position: 0.15,
            width: 0.25,
            blur: 18.0,
        },
        Lens::SweetSpot {
            centre: [0.0, 0.0],
            size: 0.35,
            blur: 20.0,
        },
        Lens::Swirl { amount: 0.5 },
        Lens::Pinhole {
            softness: 0.4,
            falloff: 0.6,
        },
    ];

    pub fn title(&self) -> &'static str {
        match self {
            Lens::Standard { .. } => "Standard",
            Lens::Fisheye { .. } => "Fisheye",
            Lens::Anamorphic { .. } => "Anamorphic",
            Lens::TiltShift { .. } => "Tilt-shift",
            Lens::SweetSpot { .. } => "Sweet spot",
            Lens::Swirl { .. } => "Swirl (Petzval)",
            Lens::Pinhole { .. } => "Pinhole",
        }
    }

    pub fn changes_picture(&self) -> bool {
        match *self {
            Lens::Standard { distortion } => distortion != 0.0,
            Lens::Fisheye { amount, circular } => amount > 0.0 || circular,
            Lens::Anamorphic { streaks, .. } => streaks > 0.0,
            Lens::TiltShift { blur, .. } | Lens::SweetSpot { blur, .. } => blur > 0.0,
            Lens::Swirl { amount } => amount > 0.0,
            Lens::Pinhole { softness, falloff } => softness > 0.0 || falloff > 0.0,
        }
    }

    /// How much taller than wide out-of-focus blur is.
    pub fn squeeze(&self) -> f32 {
        match *self {
            Lens::Anamorphic { squeeze, .. } if squeeze.is_finite() => squeeze.clamp(1.0, 3.0),
            _ => 1.0,
        }
    }
}

/// The horizontal field of view, in degrees, of a lens `mm` long on a
/// full-frame (36 mm wide) camera.
pub fn fov_of_mm(mm: f32) -> f32 {
    (2.0 * (18.0 / mm.max(1.0)).atan()).to_degrees()
}

/// The lens length, in mm on a full-frame camera, for a horizontal field
/// of view in degrees.
pub fn mm_of_fov(fov: f32) -> f32 {
    18.0 / (fov.clamp(1.0, 179.0).to_radians() / 2.0).tan()
}

/// Lenses from a camera bag: a length and a kind. Picking one sets both.
pub const KIT: [(&str, f32, Lens); 12] = [
    (
        "16 mm fisheye",
        16.0,
        Lens::Fisheye {
            amount: 0.9,
            circular: false,
        },
    ),
    (
        "14 mm ultra-wide",
        14.0,
        Lens::Standard { distortion: -0.15 },
    ),
    ("24 mm wide", 24.0, Lens::Standard { distortion: -0.05 }),
    ("35 mm", 35.0, Lens::Standard { distortion: 0.0 }),
    ("50 mm normal", 50.0, Lens::Standard { distortion: 0.0 }),
    ("85 mm portrait", 85.0, Lens::Standard { distortion: 0.0 }),
    (
        "200 mm telephoto",
        200.0,
        Lens::Standard { distortion: 0.03 },
    ),
    (
        "40 mm anamorphic",
        40.0,
        Lens::Anamorphic {
            squeeze: 2.0,
            streaks: 0.5,
        },
    ),
    (
        "45 mm tilt-shift",
        45.0,
        Lens::TiltShift {
            angle: 0.0,
            position: 0.15,
            width: 0.25,
            blur: 18.0,
        },
    ),
    (
        "50 mm sweet spot",
        50.0,
        Lens::SweetSpot {
            centre: [0.0, 0.0],
            size: 0.35,
            blur: 20.0,
        },
    ),
    ("85 mm Petzval", 85.0, Lens::Swirl { amount: 0.6 }),
    (
        "Pinhole",
        30.0,
        Lens::Pinhole {
            softness: 0.4,
            falloff: 0.6,
        },
    ),
];

/// Starting points for the light and look together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Clean,
    Film,
    EightMm,
    Vhs,
    Camcorder,
}

impl Preset {
    pub const ALL: [Preset; 5] = [
        Preset::Clean,
        Preset::Film,
        Preset::EightMm,
        Preset::Vhs,
        Preset::Camcorder,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Preset::Clean => "Clean",
            Preset::Film => "Film",
            Preset::EightMm => "8 mm",
            Preset::Vhs => "VHS",
            Preset::Camcorder => "Camcorder",
        }
    }

    /// Apply to `camera`'s light and look. Exposure and its keys stay, as
    /// does depth of field: those belong to the shot, not the stock.
    pub fn apply(self, camera: &mut CameraSettings) {
        let exposure = camera.light.exposure.clone();
        let (light, look) = match self {
            Preset::Clean => (Light::default(), Look::default()),
            Preset::Film => (
                Light {
                    temperature: 0.1,
                    saturation: 0.95,
                    glow: 0.15,
                    halation: 0.35,
                    vignette: 0.2,
                    ..Light::default()
                },
                Look {
                    grain: 0.25,
                    medium: Medium::Film,
                    weave: 0.15,
                    flicker: 0.1,
                    dust: 0.1,
                    ..Look::default()
                },
            ),
            Preset::EightMm => (
                Light {
                    temperature: 0.3,
                    tint: 0.05,
                    saturation: 0.85,
                    glow: 0.25,
                    halation: 0.5,
                    vignette: 0.55,
                    ..Light::default()
                },
                Look {
                    softness: 0.35,
                    grain: 0.55,
                    medium: Medium::Film,
                    weave: 0.5,
                    flicker: 0.35,
                    dust: 0.45,
                    fringe: 1.5,
                    ..Look::default()
                },
            ),
            Preset::Vhs => (
                Light {
                    temperature: -0.05,
                    tint: -0.08,
                    saturation: 1.2,
                    glow: 0.2,
                    vignette: 0.15,
                    ..Light::default()
                },
                Look {
                    softness: 0.45,
                    grain: 0.2,
                    medium: Medium::Vhs,
                    bleed: 0.6,
                    scanlines: 0.3,
                    tracking: 0.35,
                    fringe: 2.0,
                    ..Look::default()
                },
            ),
            Preset::Camcorder => (
                Light {
                    temperature: -0.1,
                    saturation: 1.1,
                    glow: 0.1,
                    vignette: 0.1,
                    ..Light::default()
                },
                Look {
                    softness: 0.25,
                    grain: 0.3,
                    medium: Medium::Vhs,
                    bleed: 0.25,
                    scanlines: 0.1,
                    tracking: 0.05,
                    fringe: 1.0,
                    ..Look::default()
                },
            ),
        };
        camera.light = Light { exposure, ..light };
        camera.look = look;
    }

    /// The preset these settings match, if any.
    pub fn matching(camera: &CameraSettings) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| {
            let mut probe = camera.clone();
            p.apply(&mut probe);
            probe == *camera
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_camera_changes_nothing() {
        let camera = CameraSettings::default();
        assert!(camera.is_default() && !camera.active());
        assert_eq!(Preset::matching(&camera), Some(Preset::Clean));
    }

    #[test]
    fn the_plane_in_focus_is_sharp_and_blur_grows_away_from_it() {
        let dof = DepthOfField {
            on: true,
            ..DepthOfField::default()
        };
        assert_eq!(dof.blur(1, 1920.0, 1920.0, 1.0), 0.0);
        let behind = dof.blur(1, 3840.0, 1920.0, 1.0);
        let further = dof.blur(1, 7680.0, 1920.0, 1.0);
        assert!(behind > 0.0 && further > behind);
        // A plane twice as far, at f/2.8: about 2 % of the width.
        assert!((behind - 0.0214).abs() < 0.001, "{behind}");
    }

    #[test]
    fn the_sharp_range_surrounds_the_focus_and_narrows_wide_open() {
        let mut dof = DepthOfField::default();
        let (near, far) = dof.sharp_range(1, 1920.0, 1.0);
        assert!(near < 1920.0 && 1920.0 < far, "{near} {far}");
        // At its edges the blur is just the sharp limit.
        let edge = dof.blur(1, near, 1920.0, 1.0);
        assert!((edge - SHARP).abs() < 1e-5, "{edge}");
        dof.aperture = Value::Constant(16.0);
        let (near16, far16) = dof.sharp_range(1, 1920.0, 1.0);
        assert!(near16 < near && far16 > far);
    }

    #[test]
    fn focus_follows_its_layer() {
        let dof = DepthOfField {
            focus: FocusOn::Layer(NodeId(7)),
            ..DepthOfField::default()
        };
        assert_eq!(
            dof.focus_depth(1, |n| (n == NodeId(7)).then_some(250.0)),
            250.0
        );
        assert_eq!(dof.focus_depth(1, |_| None), 0.0);
    }

    #[test]
    fn a_smaller_aperture_keeps_more_sharp() {
        let wide = DepthOfField::default();
        let narrow = DepthOfField {
            aperture: Value::Constant(16.0),
            ..DepthOfField::default()
        };
        assert!(narrow.blur(1, 3840.0, 1920.0, 1.0) < wide.blur(1, 3840.0, 1920.0, 1.0));
    }

    #[test]
    fn a_preset_keeps_the_shots_exposure_and_focus() {
        let mut camera = CameraSettings::default();
        camera.focus.on = true;
        camera.light.exposure = Value::Constant(1.0);
        Preset::Vhs.apply(&mut camera);
        assert!(camera.focus.on);
        assert_eq!(camera.light.exposure, Value::Constant(1.0));
        assert_eq!(camera.look.medium, Medium::Vhs);
        assert_eq!(Preset::matching(&camera), Some(Preset::Vhs));
        camera.look.grain = 0.9;
        assert_eq!(Preset::matching(&camera), None);
    }

    #[test]
    fn switching_a_section_off_keeps_its_settings_but_not_its_effect() {
        let mut camera = CameraSettings::default();
        Preset::Film.apply(&mut camera);
        assert!(camera.post());
        camera.light.on = false;
        camera.look.on = false;
        assert!(!camera.post());
        assert!(camera.look.grain > 0.0);
    }

    #[test]
    fn lens_lengths_and_fields_of_view_agree() {
        // A 50 mm on full frame sees about 39.6 degrees across.
        assert!((fov_of_mm(50.0) - 39.6).abs() < 0.1);
        assert!((mm_of_fov(fov_of_mm(85.0)) - 85.0).abs() < 0.01);
        // The kit's lenses all fit the camera's range.
        for (_, mm, _) in KIT {
            let fov = fov_of_mm(mm);
            assert!((6.0..=150.0).contains(&fov), "{mm} mm");
        }
    }

    #[test]
    fn a_plain_lens_changes_nothing() {
        assert!(!Lens::default().changes_picture());
        assert!(Lens::KINDS[1..].iter().all(Lens::changes_picture));
    }

    #[test]
    fn old_scenes_read_without_camera_settings() {
        let camera: CameraSettings = serde_json::from_str("{}").unwrap();
        assert!(camera.is_default());
        let light: Light = serde_json::from_str(r#"{"glow":0.5}"#).unwrap();
        assert_eq!(light.glow, 0.5);
        assert_eq!(light.saturation, 1.0);
    }
}
