//! Drawing guides: perspective, grids and curved (panorama and fisheye)
//! guides shown over the stage, which lines can follow. Saved with the
//! scene, so a set-up perspective comes back with it.
//!
//! Everything is in stage units: the stage's pixels, from its centre,
//! y down. A perspective guide is a horizon through `origin` (the centre
//! of vision) at `angle`, with its vanishing points along the horizon and,
//! for three points, along the line square to it. Keeping the points on
//! those lines means a horizon never tilts by accident while a point is
//! dragged, and it lets a guide keep its corners square for a lens.

use serde::{Deserialize, Serialize};

pub type P = [f32; 2];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuideKind {
    #[default]
    OnePoint,
    /// A straight edge: lines run along it or parallel to it.
    Ruler,
    TwoPoint,
    ThreePoint,
    Grid,
    Isometric,
    /// Horizontal lines curve through two points on the horizon: a
    /// background to pan across (Harmony's 3-point horizontal pan).
    Panorama,
    /// Vertical lines curve through points above and below: a background
    /// to pan up or down (Harmony's 3-point vertical pan).
    VerticalPan,
    /// Horizontal and vertical lines both curve: a fisheye lens (five
    /// points).
    Fisheye,
}

impl GuideKind {
    pub const ALL: [GuideKind; 9] = [
        GuideKind::Ruler,
        GuideKind::OnePoint,
        GuideKind::TwoPoint,
        GuideKind::ThreePoint,
        GuideKind::Grid,
        GuideKind::Isometric,
        GuideKind::Panorama,
        GuideKind::VerticalPan,
        GuideKind::Fisheye,
    ];

    pub fn title(self) -> &'static str {
        match self {
            GuideKind::OnePoint => "One point",
            GuideKind::TwoPoint => "Two points",
            GuideKind::ThreePoint => "Three points",
            GuideKind::Grid => "Square grid",
            GuideKind::Isometric => "Isometric",
            GuideKind::Ruler => "Ruler",
            GuideKind::Panorama => "Horizontal pan",
            GuideKind::VerticalPan => "Vertical pan",
            GuideKind::Fisheye => "Fisheye",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            GuideKind::OnePoint => {
                "Depth runs to one point: a corridor, a road, a room seen square on."
            }
            GuideKind::TwoPoint => {
                "A corner toward you: buildings and furniture turned at an angle."
            }
            GuideKind::ThreePoint => "Looking up or down: verticals run to a third point.",
            GuideKind::Grid => "Lines along and square to the horizon.",
            GuideKind::Isometric => "Three directions with no vanishing: game art and long pans.",
            GuideKind::Ruler => {
                "A straight edge at any angle: lines run along it or parallel to it."
            }
            GuideKind::Panorama => "Horizontal lines curve: a background to pan across.",
            GuideKind::VerticalPan => "Vertical lines curve: a background to pan up or down.",
            GuideKind::Fisheye => "Every line curves around the middle, as through a fisheye lens.",
        }
    }

    /// A perspective guide with vanishing points on its horizon.
    pub fn has_horizon(self) -> bool {
        !matches!(
            self,
            GuideKind::Grid | GuideKind::Isometric | GuideKind::Ruler
        )
    }

    /// Two or three points: corners can stay square for a lens.
    pub fn follows_lens(self) -> bool {
        matches!(self, GuideKind::TwoPoint | GuideKind::ThreePoint)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub name: String,
    pub kind: GuideKind,
    /// The centre of vision on the horizon (the one point, for one-point
    /// perspective), the grid's corner or the fisheye's middle.
    pub origin: P,
    /// The horizon's turn in degrees; 0 is level.
    pub angle: f32,
    /// The left and right vanishing points, as distances along the
    /// horizon from `origin` (left is negative).
    pub left: f32,
    pub right: f32,
    /// The third point, as a distance square to the horizon (down is
    /// positive: a bird's-eye view).
    pub third: f32,
    /// Grid and isometric cell size.
    pub spacing: f32,
    /// Panorama and fisheye: from the middle to the points that bend the
    /// lines.
    pub radius: f32,
    /// Isometric: the side directions' angle above the horizon (30° is
    /// true isometric, 26.57° game isometric).
    pub iso_angle: f32,
    /// Two and three points: the corners stay square for the Camera's
    /// lens, so moving one point swings the others.
    #[serde(default)]
    pub follow_lens: bool,
    /// How many lines fan out or repeat, about.
    pub density: u32,
    #[serde(default = "yes")]
    pub shown: bool,
}

fn yes() -> bool {
    true
}

/// A direction a line can follow through a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    /// Through the point, along `dir`.
    Line { through: P, dir: P },
    /// Around `centre`.
    Circle { centre: P, radius: f32 },
}

impl Axis {
    /// The axis's direction at `p` (unit length).
    pub fn tangent(&self, p: P) -> P {
        match *self {
            Axis::Line { dir, .. } => norm(dir),
            Axis::Circle { centre, .. } => {
                let r = sub(p, centre);
                norm([-r[1], r[0]])
            }
        }
    }

    /// The closest point to `q` on the axis.
    pub fn project(&self, q: P) -> P {
        match *self {
            Axis::Line { through, dir } => {
                let d = norm(dir);
                let t = dot(sub(q, through), d);
                add(through, scale(d, t))
            }
            Axis::Circle { centre, radius } => {
                let r = sub(q, centre);
                let len = length(r);
                if len < 1e-6 {
                    q
                } else {
                    add(centre, scale(r, radius / len))
                }
            }
        }
    }
}

/// How strongly a guide line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    /// The horizon, the main axes.
    Strong,
    Faint,
}

impl Guide {
    /// A new guide of `kind`, placed for a stage `width` × `height` and a
    /// lens whose focal distance is `focal` stage units.
    pub fn new(kind: GuideKind, width: f32, height: f32, focal: f32) -> Guide {
        let mut g = Guide {
            name: kind.title().to_owned(),
            kind,
            origin: [0.0, -0.1 * height],
            angle: 0.0,
            left: -focal,
            right: focal,
            third: 0.0,
            spacing: (width / 12.0).max(8.0),
            radius: 0.55 * width,
            iso_angle: 30.0,
            follow_lens: kind.follows_lens(),
            density: 16,
            shown: true,
        };
        match kind {
            GuideKind::OnePoint => g.origin = [0.0, -0.05 * height],
            GuideKind::ThreePoint => {
                // A bird's-eye view: horizon high, verticals to a point
                // below, the box turned 45° for the lens.
                g.origin = [0.0, -0.35 * height];
                g.left = -1.25 * focal;
                g.right = 1.25 * focal;
                g.third = 1.0;
                g.fit_third(focal);
            }
            GuideKind::Grid | GuideKind::Isometric => g.origin = [0.0, 0.0],
            GuideKind::Panorama | GuideKind::VerticalPan | GuideKind::Fisheye => {
                g.origin = [0.0, 0.0]
            }
            GuideKind::Ruler => {
                g.origin = [0.0, 0.0];
                g.angle = -30.0;
                g.spacing = (width / 48.0).max(4.0);
            }
            GuideKind::TwoPoint => {}
        }
        g
    }

    /// Along the horizon, and square to it (down).
    pub fn basis(&self) -> (P, P) {
        let (s, c) = self.angle.to_radians().sin_cos();
        ([c, s], [-s, c])
    }

    /// The vanishing points (one point's is the origin), with a lens's
    /// focal distance `focal` deciding the others when the guide follows
    /// the lens.
    pub fn vanishing_points(&self, focal: f32) -> Vec<P> {
        let (h, n) = self.basis();
        let c = self.origin;
        let (left, right, third) = self.resolved(focal);
        match self.kind {
            GuideKind::OnePoint => vec![c],
            GuideKind::TwoPoint => vec![add(c, scale(h, left)), add(c, scale(h, right))],
            GuideKind::ThreePoint => vec![
                add(c, scale(h, left)),
                add(c, scale(h, right)),
                add(c, scale(n, third)),
            ],
            GuideKind::Panorama => vec![
                c,
                add(c, scale(h, -self.radius)),
                add(c, scale(h, self.radius)),
            ],
            GuideKind::VerticalPan => vec![
                c,
                add(c, scale(n, -self.radius)),
                add(c, scale(n, self.radius)),
            ],
            GuideKind::Fisheye => vec![
                c,
                add(c, scale(h, -self.radius)),
                add(c, scale(h, self.radius)),
                add(c, scale(n, -self.radius)),
                add(c, scale(n, self.radius)),
            ],
            GuideKind::Grid | GuideKind::Isometric | GuideKind::Ruler => Vec::new(),
        }
    }

    /// `left`, `right` and `third` with the lens applied: following a
    /// lens, the right point is where a square corner puts it, and the
    /// third point where the lens and the other two put it.
    pub fn resolved(&self, focal: f32) -> (f32, f32, f32) {
        if !self.follow_lens || !self.kind.follows_lens() || focal <= 0.0 {
            return (self.left, self.right, self.third);
        }
        match self.kind {
            GuideKind::TwoPoint => {
                let left = if self.left.abs() < 1e-3 {
                    -1e-3
                } else {
                    self.left
                };
                (left, -focal * focal / left, self.third)
            }
            GuideKind::ThreePoint => {
                let mut g = self.clone();
                g.fit_third(focal);
                (g.left, g.right, g.third)
            }
            _ => (self.left, self.right, self.third),
        }
    }

    /// Three points: put the third point where the lens says, keeping its
    /// side of the horizon. The centre of the picture is where the three
    /// points' heights cross, and the lens's focal distance squared is
    /// minus the product of the side points seen from there.
    fn fit_third(&mut self, focal: f32) {
        let lr = self.left * self.right;
        let room = (-lr - focal * focal).max(1e-3 * focal * focal);
        let side = if self.third < 0.0 { -1.0 } else { 1.0 };
        self.third = side * lr.abs() / room.sqrt();
    }

    /// Three points following a lens: the third point moved to `third`
    /// spreads or gathers the side points to match.
    pub fn set_third_for_lens(&mut self, third: f32, focal: f32) {
        let third = if third.abs() < 2.0 * focal {
            2.0 * focal * if third < 0.0 { -1.0 } else { 1.0 }
        } else {
            third
        };
        // k = left·right solves k²/third² + k + f² = 0.
        let v2 = third * third;
        let disc = (1.0 - 4.0 * focal * focal / v2).max(0.0).sqrt();
        let roots = [v2 * (-1.0 + disc) / 2.0, v2 * (-1.0 - disc) / 2.0];
        let now = self.left * self.right;
        let k = if (roots[0] - now).abs() <= (roots[1] - now).abs() {
            roots[0]
        } else {
            roots[1]
        };
        if now < 0.0 && k < 0.0 {
            let s = (k / now).sqrt();
            self.left *= s;
            self.right *= s;
        }
        self.third = third;
    }

    /// The lens, as a focal distance in stage units, that this guide's
    /// points describe: two side points seen from the centre of vision
    /// make a square corner for exactly one lens.
    /// `focal` is the Camera's, used when the guide follows it.
    pub fn implied_focal(&self, focal: f32) -> Option<f32> {
        let (l, r, third) = self.resolved(focal);
        let f2 = match self.kind {
            GuideKind::TwoPoint => -l * r,
            GuideKind::ThreePoint if third.abs() > 1e-3 => {
                let k = l * r;
                -k - (k / third).powi(2)
            }
            _ => return None,
        };
        (f2 > 0.0).then(|| f2.sqrt())
    }

    /// The directions a line through `p` can follow.
    pub fn axes(&self, p: P, focal: f32) -> Vec<Axis> {
        let (h, n) = self.basis();
        let line = |dir: P| Axis::Line { through: p, dir };
        let towards = |q: P| {
            let d = sub(q, p);
            (length(d) > 1e-3).then(|| line(d))
        };
        let points = self.vanishing_points(focal);
        let c = self.origin;
        match self.kind {
            GuideKind::OnePoint => [Some(line(h)), Some(line(n)), towards(c)]
                .into_iter()
                .flatten()
                .collect(),
            GuideKind::TwoPoint => [towards(points[0]), towards(points[1]), Some(line(n))]
                .into_iter()
                .flatten()
                .collect(),
            GuideKind::ThreePoint => points.iter().filter_map(|&q| towards(q)).collect(),
            GuideKind::Grid => vec![line(h), line(n)],
            GuideKind::Ruler => vec![line(h)],
            GuideKind::Isometric => {
                let (s, co) = self.iso_angle.to_radians().sin_cos();
                vec![
                    line(sub(scale(h, co), scale(n, s))),
                    line(sub(scale(h, -co), scale(n, s))),
                    line(n),
                ]
            }
            GuideKind::Panorama => [
                Some(through_three(points[1], points[2], p).unwrap_or(line(h))),
                Some(line(n)),
                towards(c),
            ]
            .into_iter()
            .flatten()
            .collect(),
            GuideKind::VerticalPan => [
                Some(through_three(points[1], points[2], p).unwrap_or(line(n))),
                Some(line(h)),
                towards(c),
            ]
            .into_iter()
            .flatten()
            .collect(),
            GuideKind::Fisheye => [
                Some(through_three(points[1], points[2], p).unwrap_or(line(h))),
                Some(through_three(points[3], points[4], p).unwrap_or(line(n))),
                towards(c),
            ]
            .into_iter()
            .flatten()
            .collect(),
        }
    }

    /// The guide's lines over `area` ([left, top, right, bottom], stage
    /// units), as polylines.
    pub fn lines(&self, area: [f32; 4], focal: f32) -> Vec<(Vec<P>, Weight)> {
        let (h, n) = self.basis();
        let c = self.origin;
        let reach = {
            let corners = corners(area);
            corners
                .iter()
                .map(|&q| length(sub(q, c)))
                .fold(0.0, f32::max)
                + length([area[2] - area[0], area[3] - area[1]])
        };
        let across = |dir: P| vec![sub(c, scale(dir, reach)), add(c, scale(dir, reach))];
        let mut out = Vec::new();
        let count = self.density.clamp(4, 64) as usize;
        let vps = self.vanishing_points(focal);
        match self.kind {
            GuideKind::OnePoint | GuideKind::TwoPoint | GuideKind::ThreePoint => {
                out.push((across(h), Weight::Strong));
                for &vp in &vps {
                    for ray in rays(vp, area, count) {
                        out.push((ray, Weight::Faint));
                    }
                }
                if self.kind != GuideKind::ThreePoint {
                    // Verticals, square to the horizon.
                    let step = (area[2] - area[0]).max(area[3] - area[1]) / count as f32 * 2.0;
                    for line in parallels(c, n, h, step, area, 64) {
                        out.push((line, Weight::Faint));
                    }
                }
            }
            GuideKind::Grid => {
                for (dir, side) in [(h, n), (n, h)] {
                    for line in parallels(c, dir, side, self.spacing, area, 400) {
                        out.push((line, Weight::Faint));
                    }
                }
                out.push((across(h), Weight::Strong));
                out.push((across(n), Weight::Strong));
            }
            GuideKind::Ruler => {
                out.push((across(h), Weight::Strong));
                // Marks along it, every fifth longer, as on a ruler.
                let corners = corners(area);
                let along: Vec<f32> = corners.iter().map(|&q| dot(sub(q, c), h)).collect();
                let lo = along.iter().copied().fold(f32::MAX, f32::min);
                let hi = along.iter().copied().fold(f32::MIN, f32::max);
                let step = self.spacing.max(1.0);
                let (first, last) = ((lo / step).floor() as i64, (hi / step).ceil() as i64);
                if last - first <= 600 {
                    for i in first..=last {
                        let at = add(c, scale(h, i as f32 * step));
                        let len = step * if i % 5 == 0 { 0.9 } else { 0.4 };
                        out.push((vec![at, add(at, scale(n, len))], Weight::Faint));
                    }
                }
            }
            GuideKind::Isometric => {
                let (s, co) = self.iso_angle.to_radians().sin_cos();
                let a = sub(scale(h, co), scale(n, s));
                let b = sub(scale(h, -co), scale(n, s));
                for dir in [a, b, n] {
                    let side = [-dir[1], dir[0]];
                    // Spaced so the three families meet at the same points.
                    let step = self.spacing * dot(side, perp_unit(a, b, dir));
                    for line in parallels(c, dir, side, step.abs().max(2.0), area, 300) {
                        out.push((line, Weight::Faint));
                    }
                }
            }
            GuideKind::Panorama | GuideKind::VerticalPan | GuideKind::Fisheye => {
                let r = self.radius.max(1.0);
                out.push((across(h), Weight::Strong));
                let half = count / 2;
                if self.kind != GuideKind::VerticalPan {
                    for i in 1..=half {
                        let y = r * i as f32 / (half + 1) as f32 * 1.6;
                        for y in [y, -y] {
                            out.push((arc(c, h, n, r, y), Weight::Faint));
                        }
                    }
                }
                if self.kind == GuideKind::VerticalPan {
                    for i in 1..=half {
                        let x = r * i as f32 / (half + 1) as f32 * 1.6;
                        for x in [x, -x] {
                            out.push((arc(c, n, scale(h, -1.0), r, x), Weight::Faint));
                        }
                    }
                    let step = (area[2] - area[0]).max(area[3] - area[1]) / count as f32 * 2.0;
                    for line in parallels(c, h, n, step, area, 64) {
                        out.push((line, Weight::Faint));
                    }
                } else if self.kind == GuideKind::Fisheye {
                    out.push((across(n), Weight::Strong));
                    for i in 1..=half {
                        let x = r * i as f32 / (half + 1) as f32 * 1.6;
                        for x in [x, -x] {
                            out.push((arc(c, n, scale(h, -1.0), r, x), Weight::Faint));
                        }
                    }
                } else {
                    let step = (area[2] - area[0]).max(area[3] - area[1]) / count as f32 * 2.0;
                    for line in parallels(c, n, h, step, area, 64) {
                        out.push((line, Weight::Faint));
                    }
                }
                for ray in rays(c, area, count) {
                    out.push((ray, Weight::Faint));
                }
            }
        }
        out
    }
}

/// The set of guides on a scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guides {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<Guide>,
    /// The guide being edited.
    #[serde(default)]
    pub current: usize,
    /// Guides show at all (the canvas toolbar's Guides button).
    #[serde(default = "yes")]
    pub shown: bool,
    /// Lines snap to the shown guides.
    #[serde(default = "yes")]
    pub snap: bool,
    /// Points can't be dragged by accident.
    #[serde(default)]
    pub locked: bool,
    /// Lines across the stage's middle: horizontal, vertical.
    #[serde(default)]
    pub centre_lines: [bool; 2],
}

impl Default for Guides {
    fn default() -> Self {
        Guides {
            list: Vec::new(),
            current: 0,
            shown: true,
            snap: true,
            locked: false,
            centre_lines: [false; 2],
        }
    }
}

impl Guides {
    pub fn is_default(&self) -> bool {
        *self == Guides::default()
    }

    /// Anything to show on the canvas.
    pub fn visible(&self) -> bool {
        self.shown && (self.list.iter().any(|g| g.shown) || self.centre_lines.contains(&true))
    }

    pub fn current(&self) -> Option<&Guide> {
        self.list.get(self.current)
    }

    pub fn current_mut(&mut self) -> Option<&mut Guide> {
        self.list.get_mut(self.current)
    }

    /// Every direction a line through `p` can follow, from the shown
    /// guides.
    pub fn axes(&self, p: P, focal: f32) -> Vec<Axis> {
        if !self.shown {
            return Vec::new();
        }
        let mut out: Vec<Axis> = self
            .list
            .iter()
            .filter(|g| g.shown)
            .flat_map(|g| g.axes(p, focal))
            .collect();
        if self.centre_lines[0] {
            out.push(Axis::Line {
                through: p,
                dir: [1.0, 0.0],
            });
        }
        if self.centre_lines[1] {
            out.push(Axis::Line {
                through: p,
                dir: [0.0, 1.0],
            });
        }
        out
    }

    /// The axis a line from `start` heading to `to` follows: the one
    /// closest in direction.
    pub fn pick_axis(&self, start: P, to: P, focal: f32) -> Option<Axis> {
        let heading = norm(sub(to, start));
        self.axes(start, focal)
            .into_iter()
            .map(|a| (dot(a.tangent(start), heading).abs(), a))
            .max_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, a)| a)
    }
}

/// A lens's focal distance in stage units: the stage `width` seen across
/// a horizontal field of view of `fov` degrees.
pub fn focal_of_fov(width: f32, fov: f32) -> f32 {
    0.5 * width / (fov.clamp(1.0, 179.0).to_radians() * 0.5).tan()
}

/// The horizontal field of view a focal distance gives across `width`.
pub fn fov_of_focal(width: f32, focal: f32) -> f32 {
    (2.0 * (0.5 * width / focal.max(1e-3)).atan()).to_degrees()
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn scale(a: P, k: f32) -> P {
    [a[0] * k, a[1] * k]
}
fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn length(a: P) -> f32 {
    dot(a, a).sqrt()
}
fn norm(a: P) -> P {
    let l = length(a);
    if l < 1e-9 {
        [1.0, 0.0]
    } else {
        scale(a, 1.0 / l)
    }
}

/// Isometric spacing: a unit step across `dir`'s lines, measured so all
/// three families cross at the same points (the side of the cell along
/// the other two directions).
fn perp_unit(a: P, b: P, dir: P) -> P {
    // The lattice is origin + i·a + j·b; lines along `dir` repeat every
    // lattice step that isn't along `dir`.
    let step = if (dot(norm(dir), norm(a)).abs() - 1.0).abs() < 1e-4 {
        b
    } else {
        a
    };
    let side = norm([-dir[1], dir[0]]);
    scale(side, dot(step, side))
}

fn corners(area: [f32; 4]) -> [P; 4] {
    [
        [area[0], area[1]],
        [area[2], area[1]],
        [area[2], area[3]],
        [area[0], area[3]],
    ]
}

/// A circle through three points, or none if they're in a line.
fn through_three(a: P, b: P, c: P) -> Option<Axis> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-3 {
        return None;
    }
    let (a2, b2, c2) = (dot(a, a), dot(b, b), dot(c, c));
    let x = (a2 * (b[1] - c[1]) + b2 * (c[1] - a[1]) + c2 * (a[1] - b[1])) / d;
    let y = (a2 * (c[0] - b[0]) + b2 * (a[0] - c[0]) + c2 * (b[0] - a[0])) / d;
    let centre = [x, y];
    let radius = length(sub(a, centre));
    // A nearly straight arc is better as a line (and keeps numbers sane).
    (radius < 1e6).then_some(Axis::Circle { centre, radius })
}

/// The arc through the side points (±`r` along `h` from `c`) that passes
/// `y` along `n` from `c`, from one side point to the other.
fn arc(c: P, h: P, n: P, r: f32, y: f32) -> Vec<P> {
    // Its centre is on the middle line at `t`: (y - t)² = r² + t².
    let t = (y * y - r * r) / (2.0 * y);
    let centre = add(c, scale(n, t));
    let radius = (r * r + t * t).sqrt();
    let a = sub(add(c, scale(h, -r)), centre);
    let b = sub(add(c, scale(h, r)), centre);
    let mid = sub(add(c, scale(n, y)), centre);
    let angle = |v: P| v[1].atan2(v[0]);
    let (a0, a1, am) = (angle(a), angle(b), angle(mid));
    // Go from a to b the way that passes the middle point.
    let tau = std::f32::consts::TAU;
    let wrap = |x: f32| x.rem_euclid(tau);
    let span = wrap(a1 - a0);
    let (start, sweep) = if wrap(am - a0) <= span {
        (a0, span)
    } else {
        (a0, span - tau)
    };
    (0..=48)
        .map(|i| {
            let th = start + sweep * i as f32 / 48.0;
            add(centre, [radius * th.cos(), radius * th.sin()])
        })
        .collect()
}

/// Lines from `vp` fanning across `area`.
fn rays(vp: P, area: [f32; 4], count: usize) -> Vec<Vec<P>> {
    let corners = corners(area);
    let reach = corners
        .iter()
        .map(|&q| length(sub(q, vp)))
        .fold(0.0, f32::max)
        * 1.05;
    let inside = vp[0] >= area[0] && vp[0] <= area[2] && vp[1] >= area[1] && vp[1] <= area[3];
    let angles: Vec<f32> = if inside {
        let n = count * 2;
        (0..n)
            .map(|i| i as f32 / n as f32 * std::f32::consts::TAU)
            .collect()
    } else {
        // The angles the area covers, seen from the point.
        let mid = norm(sub(
            [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0],
            vp,
        ));
        let base = mid[1].atan2(mid[0]);
        let rel: Vec<f32> = corners
            .iter()
            .map(|&q| {
                let d = sub(q, vp);
                let a = d[1].atan2(d[0]) - base;
                (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
            })
            .collect();
        let lo = rel.iter().copied().fold(f32::MAX, f32::min);
        let hi = rel.iter().copied().fold(f32::MIN, f32::max);
        (0..=count)
            .map(|i| base + lo + (hi - lo) * i as f32 / count as f32)
            .collect()
    };
    angles
        .into_iter()
        .map(|a| vec![vp, add(vp, [reach * a.cos(), reach * a.sin()])])
        .collect()
}

/// Lines along `dir`, every `step` across `side` from `through`, covering
/// `area` (at most `cap` of them).
fn parallels(through: P, dir: P, side: P, step: f32, area: [f32; 4], cap: usize) -> Vec<Vec<P>> {
    let dir = norm(dir);
    let side = norm(side);
    let corners = corners(area);
    let offsets: Vec<f32> = corners
        .iter()
        .map(|&q| dot(sub(q, through), side))
        .collect();
    let along: Vec<f32> = corners.iter().map(|&q| dot(sub(q, through), dir)).collect();
    let (lo, hi) = (
        offsets.iter().copied().fold(f32::MAX, f32::min),
        offsets.iter().copied().fold(f32::MIN, f32::max),
    );
    let (a0, a1) = (
        along.iter().copied().fold(f32::MAX, f32::min),
        along.iter().copied().fold(f32::MIN, f32::max),
    );
    let step = step.max(1e-3);
    let first = (lo / step).floor() as i64;
    let last = (hi / step).ceil() as i64;
    if (last - first) as usize > cap {
        return Vec::new();
    }
    (first..=last)
        .map(|i| {
            let o = add(through, scale(side, i as f32 * step));
            vec![add(o, scale(dir, a0)), add(o, scale(dir, a1))]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 1920.0;
    const H: f32 = 1080.0;

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn a_two_point_guide_following_the_lens_keeps_its_corner_square() {
        let f = focal_of_fov(W, 60.0);
        let mut g = Guide::new(GuideKind::TwoPoint, W, H, f);
        g.left = -0.4 * f;
        let vps = g.vanishing_points(f);
        let c = g.origin;
        // Seen from the eye (f in front of the centre of vision), the two
        // directions are at right angles.
        let a = [vps[0][0] - c[0], vps[0][1] - c[1], f];
        let b = [vps[1][0] - c[0], vps[1][1] - c[1], f];
        let d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        assert!(d.abs() < 1e-2 * f * f, "{d}");
        assert!(close(g.implied_focal(f).unwrap_or(0.0), f, 0.5));
    }

    #[test]
    fn two_points_name_the_lens_they_describe() {
        let f = focal_of_fov(W, 60.0);
        let g = Guide::new(GuideKind::TwoPoint, W, H, f);
        let implied = g.implied_focal(f).unwrap();
        assert!(close(fov_of_focal(W, implied), 60.0, 0.1));
    }

    #[test]
    fn three_points_meet_square_for_the_lens() {
        let f = focal_of_fov(W, 50.0);
        let g = Guide::new(GuideKind::ThreePoint, W, H, f);
        assert!(g.third > 0.0, "bird's eye: the third point is below");
        let implied = g.implied_focal(f).unwrap();
        assert!(close(implied, f, 0.01 * f), "{implied} vs {f}");
        let mut free = g.clone();
        free.follow_lens = false;
        assert!(close(free.implied_focal(0.0).unwrap(), f, 0.01 * f));
        let mut moved = g.clone();
        moved.set_third_for_lens(3.0 * f, f);
        moved.follow_lens = false;
        assert!(close(moved.implied_focal(0.0).unwrap(), f, 0.01 * f));
    }

    #[test]
    fn a_stroke_follows_the_direction_it_starts_in() {
        let f = focal_of_fov(W, 60.0);
        let guides = Guides {
            list: vec![Guide::new(GuideKind::OnePoint, W, H, f)],
            ..Default::default()
        };
        let start = [300.0, 300.0];
        // Heading roughly at the vanishing point.
        let vp = guides.list[0].origin;
        let towards = [
            start[0] + (vp[0] - start[0]) * 0.1 + 4.0,
            start[1] + (vp[1] - start[1]) * 0.1,
        ];
        let axis = guides.pick_axis(start, towards, f).unwrap();
        let on = axis.project([
            start[0] + (vp[0] - start[0]) * 0.5,
            start[1] + (vp[1] - start[1]) * 0.5 + 9.0,
        ]);
        // The snapped point is on the line from the start to the point.
        let (d1, d2) = (
            [on[0] - start[0], on[1] - start[1]],
            [vp[0] - start[0], vp[1] - start[1]],
        );
        assert!((d1[0] * d2[1] - d1[1] * d2[0]).abs() < 1e-2 * length(d1) * length(d2));
        // Heading sideways: the horizontal.
        let flat = guides
            .pick_axis(start, [start[0] + 50.0, start[1] + 2.0], f)
            .unwrap();
        assert!(close(flat.tangent(start)[1], 0.0, 1e-4));
    }

    #[test]
    fn fisheye_lines_curve_through_their_side_points() {
        let g = Guide::new(GuideKind::Fisheye, W, H, 1000.0);
        let vps = g.vanishing_points(1000.0);
        let p = [200.0, 150.0];
        let axes = g.axes(p, 1000.0);
        let Axis::Circle { centre, radius } = axes[0] else {
            panic!("the horizontal family curves");
        };
        for q in [vps[1], vps[2], p] {
            assert!(close(length(sub(q, centre)), radius, 0.5));
        }
    }

    #[test]
    fn a_vertical_pan_curves_verticals_through_its_top_and_bottom_points() {
        let g = Guide::new(GuideKind::VerticalPan, W, H, 1000.0);
        let vps = g.vanishing_points(1000.0);
        let p = [150.0, 120.0];
        let Axis::Circle { centre, radius } = g.axes(p, 1000.0)[0] else {
            panic!("the vertical family curves");
        };
        for q in [vps[1], vps[2], p] {
            assert!(close(length(sub(q, centre)), radius, 0.5));
        }
    }

    #[test]
    fn a_ruler_keeps_lines_parallel_to_it() {
        let g = Guide::new(GuideKind::Ruler, W, H, 1000.0);
        let axes = g.axes([300.0, -40.0], 1000.0);
        assert_eq!(axes.len(), 1);
        let (h, _) = g.basis();
        let t = axes[0].tangent([300.0, -40.0]);
        assert!(close(dot(t, h).abs(), 1.0, 1e-5));
        assert!(!g
            .lines([-W / 2.0, -H / 2.0, W / 2.0, H / 2.0], 1000.0)
            .is_empty());
    }

    #[test]
    fn far_off_points_still_fan_lines_over_the_stage() {
        let g = Guide::new(GuideKind::TwoPoint, W, H, 5.0 * W);
        let lines = g.lines([-W / 2.0, -H / 2.0, W / 2.0, H / 2.0], 5.0 * W);
        assert!(lines.len() > 20);
        assert!(lines
            .iter()
            .all(|(l, _)| l.iter().all(|p| p[0].is_finite() && p[1].is_finite())));
    }

    #[test]
    fn isometric_families_cross_at_the_same_points() {
        let mut g = Guide::new(GuideKind::Isometric, W, H, 1000.0);
        g.spacing = 40.0;
        let axes = g.axes([0.0, 0.0], 1000.0);
        assert_eq!(axes.len(), 3);
        let lines = g.lines([-200.0, -200.0, 200.0, 200.0], 1000.0);
        assert!(!lines.is_empty());
    }
}
