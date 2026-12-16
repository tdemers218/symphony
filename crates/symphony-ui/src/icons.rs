//! Symphony's own icon set (docs/DESIGN.md §7). Drawn in code on a 16×16
//! grid with 1.5-unit round strokes, so icons stay sharp at any UI scale.
//! No emoji, no Unicode symbols, no icon fonts (D7.1).

use std::f32::consts::PI;

use egui::{self, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Vec2};

use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Select,
    Cutter,
    Transform,
    Brush,
    /// Vector lines (the Brush tool in vector mode).
    Pen,
    /// The Line tool: a straight line between two dots.
    Line,
    /// The Line tool drawing ellipses and circles.
    Ellipse,
    /// The Line tool drawing rectangles and squares.
    Rectangle,
    /// The Line tool drawing triangles.
    Triangle,
    /// The Text tool: a capital T.
    Text,
    Pencil,
    Eraser,
    Paint,
    Dropper,
    Hand,
    Zoom,
    FirstFrame,
    PrevFrame,
    Play,
    Pause,
    NextFrame,
    LastFrame,
    Eye,
    EyeOff,
    Onion,
    Fit,
    RotateLeft,
    RotateRight,
    Plus,
    AddKeyframe,
    RemoveKeyframe,
    Trash,
    ZoomOut,
    Forbidden,
    Minus,
    CloseGap,
    LineEdit,
    ArtPreview,
    ArtOverlay,
    ArtLine,
    ArtColour,
    ArtUnderlay,
    /// The Sketch art layer: a loose scribble.
    ArtSketch,
    /// Search: a plain magnifier (Zoom's, without the plus).
    Search,
    /// The Guides tool: a ruler.
    Guides,
}

impl Icon {
    pub const ALL: [Icon; 45] = [
        Icon::Select,
        Icon::Cutter,
        Icon::Transform,
        Icon::Brush,
        Icon::Pen,
        Icon::Line,
        Icon::Ellipse,
        Icon::Rectangle,
        Icon::Triangle,
        Icon::Text,
        Icon::Pencil,
        Icon::Eraser,
        Icon::Paint,
        Icon::Dropper,
        Icon::Hand,
        Icon::Zoom,
        Icon::FirstFrame,
        Icon::PrevFrame,
        Icon::Play,
        Icon::Pause,
        Icon::NextFrame,
        Icon::LastFrame,
        Icon::Eye,
        Icon::EyeOff,
        Icon::Onion,
        Icon::Fit,
        Icon::RotateLeft,
        Icon::RotateRight,
        Icon::Plus,
        Icon::AddKeyframe,
        Icon::RemoveKeyframe,
        Icon::Trash,
        Icon::ZoomOut,
        Icon::Forbidden,
        Icon::Minus,
        Icon::CloseGap,
        Icon::LineEdit,
        Icon::ArtPreview,
        Icon::ArtOverlay,
        Icon::ArtLine,
        Icon::ArtColour,
        Icon::ArtUnderlay,
        Icon::ArtSketch,
        Icon::Search,
        Icon::Guides,
    ];
}

/// Maps 16×16 grid units into a screen rect.
struct Grid {
    origin: Pos2,
    unit: f32,
    colour: Color32,
}

impl Grid {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        self.origin + Vec2::new(x, y) * self.unit
    }
    fn pts(&self, xy: &[(f32, f32)]) -> Vec<Pos2> {
        xy.iter().map(|&(x, y)| self.p(x, y)).collect()
    }
    fn stroke(&self) -> Stroke {
        Stroke::new(1.5 * self.unit, self.colour)
    }
    fn line(&self, painter: &Painter, xy: &[(f32, f32)]) {
        // Round each vertex explicitly: the default polyline uses pointed joins.
        for edge in xy.windows(2) {
            painter.line_segment(
                [self.p(edge[0].0, edge[0].1), self.p(edge[1].0, edge[1].1)],
                self.stroke(),
            );
        }
        for &(x, y) in xy {
            self.dot(painter, x, y, 0.75);
        }
    }
    fn closed(&self, painter: &Painter, xy: &[(f32, f32)]) {
        self.line(painter, xy);
        if let (Some(&(x, y)), Some(&(u, v))) = (xy.first(), xy.last()) {
            painter.line_segment([self.p(x, y), self.p(u, v)], self.stroke());
        }
    }
    fn fill(&self, painter: &Painter, xy: &[(f32, f32)]) {
        painter.add(Shape::convex_polygon(
            self.pts(xy),
            self.colour,
            Stroke::NONE,
        ));
    }
    fn circle(&self, painter: &Painter, x: f32, y: f32, r: f32) {
        painter.circle_stroke(self.p(x, y), r * self.unit, self.stroke());
    }
    fn dot(&self, painter: &Painter, x: f32, y: f32, r: f32) {
        painter.circle_filled(self.p(x, y), r * self.unit, self.colour);
    }
}

fn eye_outline(g: &Grid, painter: &Painter) {
    let n = 12;
    let mut pts = Vec::with_capacity(2 * n + 2);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        pts.push((2.0 + 12.0 * t, 8.0 - 4.2 * (PI * t).sin()));
    }
    for i in (1..n).rev() {
        let t = i as f32 / n as f32;
        pts.push((2.0 + 12.0 * t, 8.0 + 4.2 * (PI * t).sin()));
    }
    g.closed(painter, &pts);
    g.dot(painter, 8.0, 8.0, 1.75);
}

/// Paint `icon` filling `rect` (square) in `colour`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, colour: Color32) {
    let side = rect.width().min(rect.height());
    let g = Grid {
        origin: rect.center() - Vec2::splat(side / 2.0),
        unit: side / 16.0,
        colour,
    };
    let p = painter;
    match icon {
        Icon::Select => g.closed(
            p,
            &[
                (4.0, 2.5),
                (4.0, 13.0),
                (6.8, 10.4),
                (9.0, 14.0),
                (10.8, 13.0),
                (8.7, 9.5),
                (12.5, 9.2),
            ],
        ),
        Icon::Cutter => {
            g.closed(p, &[(3.0, 10.5), (10.5, 3.0), (13.0, 5.5), (5.5, 13.0)]);
            g.line(p, &[(8.5, 5.0), (11.0, 7.5)]);
            g.line(p, &[(10.5, 3.0), (12.0, 1.5), (14.5, 4.0), (13.0, 5.5)]);
        }
        Icon::Transform => {
            g.closed(p, &[(4.0, 4.0), (12.0, 4.0), (12.0, 12.0), (4.0, 12.0)]);
            for (x, y) in [(4.0, 4.0), (12.0, 4.0), (12.0, 12.0), (4.0, 12.0)] {
                g.fill(
                    p,
                    &[
                        (x - 1.6, y - 1.6),
                        (x + 1.6, y - 1.6),
                        (x + 1.6, y + 1.6),
                        (x - 1.6, y + 1.6),
                    ],
                );
            }
        }
        Icon::Brush => {
            g.closed(
                p,
                &[
                    (7.1, 7.8),
                    (12.7, 2.4),
                    (13.5, 2.5),
                    (13.7, 3.3),
                    (9.1, 9.5),
                ],
            );
            g.closed(
                p,
                &[
                    (7.0, 8.2),
                    (8.8, 9.8),
                    (8.0, 11.6),
                    (6.4, 12.8),
                    (4.3, 13.3),
                    (2.4, 13.1),
                    (3.7, 11.8),
                    (4.3, 9.9),
                    (5.4, 8.7),
                ],
            );
        }
        Icon::Text => {
            // A capital T with small serifs.
            g.line(p, &[(3.5, 4.5), (3.5, 3.5), (12.5, 3.5), (12.5, 4.5)]);
            g.line(p, &[(8.0, 3.5), (8.0, 12.5)]);
            g.line(p, &[(6.2, 12.5), (9.8, 12.5)]);
        }
        Icon::Line => {
            g.line(p, &[(3.5, 12.5), (12.5, 3.5)]);
            g.dot(p, 3.5, 12.5, 1.6);
            g.dot(p, 12.5, 3.5, 1.6);
        }
        Icon::Ellipse => {
            let ring: Vec<(f32, f32)> = (0..28)
                .map(|i| {
                    let a = i as f32 / 28.0 * std::f32::consts::TAU;
                    (8.0 + 5.6 * a.cos(), 8.0 + 4.4 * a.sin())
                })
                .collect();
            g.closed(p, &ring);
        }
        Icon::Rectangle => {
            g.closed(p, &[(2.8, 4.2), (13.2, 4.2), (13.2, 11.8), (2.8, 11.8)]);
        }
        Icon::Triangle => {
            g.closed(p, &[(8.0, 3.2), (13.4, 12.6), (2.6, 12.6)]);
        }
        Icon::Pen => {
            // A fountain-pen nib: vector lines.
            g.closed(
                p,
                &[
                    (3.6, 12.4),
                    (5.2, 6.0),
                    (8.1, 4.2),
                    (11.8, 7.9),
                    (10.0, 10.8),
                ],
            );
            g.closed(p, &[(8.3, 4.3), (10.1, 2.5), (13.5, 5.9), (11.7, 7.7)]);
            g.line(p, &[(4.0, 12.0), (6.9, 9.1)]);
        }
        Icon::Pencil => {
            g.closed(
                p,
                &[
                    (2.2, 13.8),
                    (3.0, 10.1),
                    (10.8, 2.3),
                    (12.0, 2.0),
                    (14.0, 4.0),
                    (13.7, 5.2),
                    (5.9, 13.0),
                ],
            );
            g.line(p, &[(9.4, 3.7), (12.3, 6.6)]);
        }
        Icon::Eraser => {
            g.closed(
                p,
                &[
                    (2.0, 9.4),
                    (9.3, 2.1),
                    (14.0, 6.8),
                    (7.4, 13.4),
                    (5.9, 13.4),
                ],
            );
            g.line(p, &[(5.9, 5.5), (10.5, 10.1)]);
            g.line(p, &[(7.2, 13.5), (14.0, 13.5)]);
        }
        Icon::Paint => {
            g.closed(p, &[(2.4, 8.0), (7.4, 3.0), (12.2, 7.8), (7.0, 13.0)]);
            g.line(p, &[(4.1, 2.1), (7.4, 5.4)]);
            g.line(p, &[(3.2, 8.8), (11.2, 8.8)]);
            g.fill(
                p,
                &[
                    (13.0, 9.6),
                    (14.4, 12.2),
                    (14.1, 13.3),
                    (13.0, 13.8),
                    (11.9, 13.3),
                    (11.6, 12.2),
                ],
            );
        }
        Icon::Dropper => {
            g.closed(
                p,
                &[
                    (2.0, 14.0),
                    (2.8, 10.5),
                    (8.8, 4.5),
                    (11.5, 7.2),
                    (5.5, 13.2),
                ],
            );
            g.line(p, &[(7.5, 3.8), (12.1, 8.4)]);
            g.line(p, &[(10.0, 5.8), (12.6, 3.2)]);
            g.dot(p, 12.2, 3.8, 2.3);
        }
        Icon::Hand => {
            // Side-on thumb and grouped fingers leave a single open palm at 16 px.
            g.closed(
                p,
                &[
                    (6.4, 13.4),
                    (2.2, 8.3),
                    (2.3, 7.5),
                    (3.2, 7.2),
                    (5.2, 8.9),
                    (4.8, 4.2),
                    (5.3, 3.4),
                    (6.1, 3.5),
                    (6.8, 7.0),
                    (6.8, 2.7),
                    (7.5, 2.1),
                    (8.3, 2.6),
                    (8.6, 6.7),
                    (8.9, 3.4),
                    (9.6, 2.9),
                    (10.3, 3.5),
                    (10.5, 7.0),
                    (11.0, 5.2),
                    (11.8, 4.8),
                    (12.6, 5.5),
                    (12.9, 9.1),
                    (12.4, 11.3),
                    (11.0, 13.4),
                ],
            );
        }
        Icon::Zoom => {
            g.circle(p, 7.0, 7.0, 4.2);
            g.line(p, &[(10.2, 10.2), (13.6, 13.6)]);
            g.line(p, &[(5.0, 7.0), (9.0, 7.0)]);
            g.line(p, &[(7.0, 5.0), (7.0, 9.0)]);
        }
        Icon::Search => {
            g.circle(p, 7.0, 7.0, 4.2);
            g.line(p, &[(10.2, 10.2), (13.6, 13.6)]);
        }
        Icon::Guides => {
            // A ruler laid at an angle, with marks along one edge.
            g.closed(p, &[(1.8, 10.6), (10.6, 1.8), (14.2, 5.4), (5.4, 14.2)]);
            for (x, y, long) in [
                (4.0, 8.4, false),
                (5.8, 6.6, true),
                (7.6, 4.8, false),
                (9.4, 3.0, false),
            ] {
                let k = if long { 2.4 } else { 1.4 };
                g.line(p, &[(x, y), (x + k, y + k)]);
            }
        }
        Icon::ZoomOut => {
            g.circle(p, 7.0, 7.0, 4.2);
            g.line(p, &[(10.2, 10.2), (13.6, 13.6)]);
            g.line(p, &[(5.0, 7.0), (9.0, 7.0)]);
        }
        Icon::Forbidden => {
            g.circle(p, 8.0, 8.0, 5.5);
            g.line(p, &[(4.1, 11.9), (11.9, 4.1)]);
        }
        Icon::FirstFrame => {
            g.line(p, &[(3.5, 3.5), (3.5, 12.5)]);
            g.fill(p, &[(12.5, 3.5), (12.5, 12.5), (5.5, 8.0)]);
        }
        Icon::PrevFrame => g.line(p, &[(10.5, 3.2), (5.6, 8.0), (10.5, 12.8)]),
        Icon::Play => g.fill(p, &[(4.5, 2.8), (4.5, 13.2), (13.0, 8.0)]),
        Icon::Pause => {
            g.fill(p, &[(4.0, 3.0), (6.8, 3.0), (6.8, 13.0), (4.0, 13.0)]);
            g.fill(p, &[(9.2, 3.0), (12.0, 3.0), (12.0, 13.0), (9.2, 13.0)]);
        }
        Icon::NextFrame => g.line(p, &[(5.5, 3.2), (10.4, 8.0), (5.5, 12.8)]),
        Icon::LastFrame => {
            g.fill(p, &[(3.5, 3.5), (3.5, 12.5), (10.5, 8.0)]);
            g.line(p, &[(12.5, 3.5), (12.5, 12.5)]);
        }
        Icon::Eye => eye_outline(&g, p),
        Icon::EyeOff => {
            g.line(
                p,
                &[
                    (2.2, 7.4),
                    (4.7, 9.8),
                    (7.8, 10.7),
                    (11.1, 9.9),
                    (13.8, 7.4),
                ],
            );
            for (x, y, dx) in [(4.5, 9.9, -1.1), (8.0, 10.8, 0.0), (11.5, 9.9, 1.1)] {
                g.line(p, &[(x, y), (x + dx, y + 1.8)]);
            }
        }
        // Three overlapping sheets: onion skin.
        Icon::Onion => {
            g.closed(p, &[(2.2, 2.2), (10.4, 2.2), (10.4, 10.4), (2.2, 10.4)]);
            g.line(p, &[(12.6, 4.8), (12.6, 12.6), (4.8, 12.6)]);
            g.line(p, &[(14.8, 7.2), (14.8, 14.8), (7.2, 14.8)]);
        }
        Icon::Fit => {
            for (x, y, dx, dy) in [
                (2.5, 2.5, 1.0, 1.0),
                (13.5, 2.5, -1.0, 1.0),
                (2.5, 13.5, 1.0, -1.0),
                (13.5, 13.5, -1.0, -1.0),
            ] {
                g.line(p, &[(x, y + 3.5 * dy), (x, y), (x + 3.5 * dx, y)]);
            }
            g.closed(p, &[(6.0, 6.0), (10.0, 6.0), (10.0, 10.0), (6.0, 10.0)]);
        }
        Icon::RotateLeft | Icon::RotateRight => {
            let direction = if icon == Icon::RotateRight { 1.0 } else { -1.0 };
            let arc: Vec<_> = (0..=20)
                .map(|i| {
                    let angle = (65.0 + 245.0 * i as f32 / 20.0).to_radians();
                    (8.0 + direction * 5.0 * angle.cos(), 8.5 + 5.0 * angle.sin())
                })
                .collect();
            g.line(p, &arc);
            g.line(
                p,
                &[
                    (8.0 + direction * 3.3, 2.1),
                    (8.0 + direction * 3.3, 4.8),
                    (8.0 + direction * 0.6, 4.8),
                ],
            );
        }
        Icon::Minus => g.line(p, &[(3.0, 8.0), (13.0, 8.0)]),
        // Two line ends with a dotted bridge between them.
        // A curve with a point being pulled off it.
        Icon::LineEdit => {
            g.line(
                p,
                &[
                    (1.5, 12.5),
                    (4.5, 8.5),
                    (8.0, 6.5),
                    (11.5, 8.5),
                    (14.5, 12.5),
                ],
            );
            g.dot(p, 8.0, 6.5, 1.6);
            g.line(p, &[(8.0, 4.5), (8.0, 1.5)]);
            g.line(p, &[(6.5, 3.0), (8.0, 1.5), (9.5, 3.0)]);
        }
        Icon::CloseGap => {
            g.line(p, &[(1.5, 12.0), (3.0, 9.5), (5.0, 7.0)]);
            g.line(p, &[(11.0, 7.0), (13.2, 5.0), (14.5, 2.8)]);
            g.dot(p, 5.0, 7.0, 1.35);
            g.dot(p, 11.0, 7.0, 1.35);
            g.dot(p, 8.0, 7.0, 0.65);
        }
        // Art layers: a stack of three sheets, the current one filled.
        Icon::ArtPreview | Icon::ArtOverlay | Icon::ArtUnderlay => {
            let sheet = |y: f32| [(2.0, y), (10.5, y), (14.0, y - 3.5), (5.5, y - 3.5)];
            for (i, y) in [6.0, 9.5, 13.0].into_iter().enumerate() {
                let filled = matches!((icon, i), (Icon::ArtOverlay, 0) | (Icon::ArtUnderlay, 2));
                if filled {
                    g.fill(p, &sheet(y));
                }
                g.closed(p, &sheet(y));
            }
        }
        // Line Art: an outline. Colour Art: the paint inside it.
        Icon::ArtLine => g.circle(p, 8.0, 8.0, 5.0),
        Icon::ArtSketch => {
            // A loose looping scribble.
            g.line(
                p,
                &[
                    (2.5, 11.5),
                    (5.0, 5.5),
                    (7.0, 10.5),
                    (9.0, 4.5),
                    (11.0, 10.0),
                    (13.5, 6.0),
                ],
            );
        }
        Icon::ArtColour => {
            g.dot(p, 8.0, 8.0, 5.0);
        }
        Icon::AddKeyframe | Icon::RemoveKeyframe => {
            g.closed(p, &[(8.0, 1.6), (14.4, 8.0), (8.0, 14.4), (1.6, 8.0)]);
            if icon == Icon::AddKeyframe {
                g.line(p, &[(8.0, 5.8), (8.0, 10.2)]);
            }
            g.line(p, &[(5.8, 8.0), (10.2, 8.0)]);
        }
        Icon::Plus => {
            g.line(p, &[(8.0, 3.0), (8.0, 13.0)]);
            g.line(p, &[(3.0, 8.0), (13.0, 8.0)]);
        }
        Icon::Trash => {
            g.line(p, &[(2.5, 4.5), (13.5, 4.5)]);
            g.line(p, &[(6.0, 4.5), (6.5, 2.5), (9.5, 2.5), (10.0, 4.5)]);
            g.closed(p, &[(4.0, 4.5), (12.0, 4.5), (11.2, 13.5), (4.8, 13.5)]);
            g.line(p, &[(6.8, 7.0), (6.8, 11.0)]);
            g.line(p, &[(9.2, 7.0), (9.2, 11.0)]);
        }
    }
}

/// A toolbar icon button (D6.2: 24 px target, 16 px icon). `active` shows
/// the on state (D7.3). Disabled buttons still show their tooltip.
pub fn button(
    ui: &mut egui::Ui,
    icon: Icon,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    sized_button(
        ui,
        icon,
        theme::TOOLBAR_BUTTON,
        16.0,
        active,
        enabled,
        tooltip,
    )
}

/// A Tools-toolbar button (D6.2: 32 px pen target, 20 px icon).
pub fn tool_button(
    ui: &mut egui::Ui,
    icon: Icon,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    sized_button(
        ui,
        icon,
        theme::TOOL_BUTTON,
        theme::TOOL_ICON,
        active,
        enabled,
        tooltip,
    )
}

fn sized_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    icon_size: f32,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let enabled = enabled && ui.is_enabled();
    let sense = if enabled && size == theme::TOOL_BUTTON {
        Sense::click_and_drag()
    } else if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), sense);
    let painter = ui.painter();
    // Hover and selection blend with the shared Select motion (D9.4).
    let transition = |key, on: bool| {
        crate::motion::value(
            ui.ctx(),
            response.id.with(key),
            f32::from(on),
            crate::motion::Motion::Select,
        )
    };
    let hover = transition("hover", enabled && response.hovered());
    let selected = transition("selected", enabled && active);
    // Pressed: a quick darken, so a click feels like it lands.
    let pressed = enabled && response.is_pointer_button_down_on();
    // The current tool is the one chosen of many: the solid selection
    // fill. A toolbar button that's on is a toggle: a tint with a cel
    // blue edge (D6.10).
    let tool = size == theme::TOOL_BUTTON;
    let on = if tool {
        theme::ACCENT_SELECT_FILL
    } else {
        theme::ACCENT_SELECT_TINT
    };
    let bg = egui::Color32::TRANSPARENT
        .lerp_to_gamma(theme::BG_HOVER, hover)
        .lerp_to_gamma(on, selected);
    let bg = if pressed {
        bg.lerp_to_gamma(egui::Color32::BLACK, 0.25)
    } else {
        bg
    };
    let radius = if size == theme::TOOL_BUTTON {
        if selected > 0.0 {
            painter.add(
                egui::epaint::Shadow {
                    offset: [0, 0],
                    blur: 8,
                    spread: 0,
                    color: theme::ACCENT_SELECT.gamma_multiply(0.22 * selected),
                }
                .as_shape(rect, theme::GLASS_CONTROL_RADIUS),
            );
        }
        theme::GLASS_CONTROL_RADIUS
    } else {
        theme::RADIUS_CONTROL
    };
    painter.rect_filled(rect, radius, bg);
    if !tool && selected > 0.0 {
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(1.0, theme::ACCENT_SELECT.gamma_multiply(selected)),
            egui::StrokeKind::Inside,
        );
    }
    let fg = if !enabled {
        theme::TEXT_DISABLED
    } else if tool {
        theme::TEXT_PRIMARY.lerp_to_gamma(theme::ON_ACCENT, selected)
    } else {
        theme::TEXT_PRIMARY
    };
    // The icon dips slightly while pressed.
    let icon_size = if pressed { icon_size * 0.92 } else { icon_size };
    paint(
        painter,
        Rect::from_center_size(rect.center(), Vec2::splat(icon_size)),
        icon,
        fg,
    );
    theme::focus_ring(ui, &response);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, tooltip));
    response.on_hover_text(tooltip)
}

/// `icon` as SVG on its 16×16 grid, in `currentColor`: the same shapes
/// `paint` draws, recorded through a headless egui pass. For pages that
/// show Symphony's controls outside the app (the remote workspace), so
/// they use the very same icons.
pub fn svg(icon: Icon) -> String {
    let ctx = egui::Context::default();
    let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| {
        let painter = ctx.layer_painter(egui::LayerId::background());
        let grid = Rect::from_min_size(Pos2::ZERO, Vec2::splat(16.0));
        paint(&painter, grid, icon, Color32::WHITE);
    });
    // Nothing is drawn on a screen, so the font atlas is never uploaded.
    out.textures_delta.clear();
    let mut body = String::new();
    for clipped in &out.shapes {
        svg_shape(&clipped.shape, &mut body);
    }
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">{body}</svg>"#)
}

fn svg_shape(shape: &Shape, out: &mut String) {
    use std::fmt::Write;
    let n = |v: f32| (v * 1000.0).round() / 1000.0;
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|s| svg_shape(s, out)),
        Shape::LineSegment {
            points: [a, b],
            stroke,
        } => {
            let _ = write!(
                out,
                r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="currentColor" stroke-width="{}"/>"#,
                n(a.x),
                n(a.y),
                n(b.x),
                n(b.y),
                n(stroke.width)
            );
        }
        Shape::Circle(c) => {
            let (fill, stroke) = if c.fill != Color32::TRANSPARENT {
                ("currentColor".to_owned(), String::new())
            } else {
                (
                    "none".to_owned(),
                    format!(
                        r#" stroke="currentColor" stroke-width="{}""#,
                        n(c.stroke.width)
                    ),
                )
            };
            let _ = write!(
                out,
                r#"<circle cx="{}" cy="{}" r="{}" fill="{fill}"{stroke}/>"#,
                n(c.center.x),
                n(c.center.y),
                n(c.radius)
            );
        }
        Shape::Path(p) => {
            let points: Vec<String> = p
                .points
                .iter()
                .map(|q| format!("{},{}", n(q.x), n(q.y)))
                .collect();
            let fill = if p.fill != Color32::TRANSPARENT {
                "currentColor"
            } else {
                "none"
            };
            let stroke = match &p.stroke.color {
                egui::epaint::ColorMode::Solid(c)
                    if *c != Color32::TRANSPARENT && p.stroke.width > 0.0 =>
                {
                    format!(
                        r#" stroke="currentColor" stroke-width="{}""#,
                        n(p.stroke.width)
                    )
                }
                _ => String::new(),
            };
            let tag = if p.closed { "polygon" } else { "polyline" };
            let _ = write!(
                out,
                r#"<{tag} points="{}" fill="{fill}"{stroke}/>"#,
                points.join(" ")
            );
        }
        _ => {}
    }
}

#[cfg(test)]
mod svg_tests {
    use super::*;

    #[test]
    fn every_icon_becomes_svg_with_its_shapes() {
        for icon in Icon::ALL {
            let svg = svg(icon);
            assert!(svg.starts_with("<svg"), "{icon:?}");
            assert!(
                ["<line", "<circle", "<polygon", "<polyline"]
                    .iter()
                    .any(|t| svg.contains(t)),
                "{icon:?} has no shapes: {svg}"
            );
        }
        let play = svg(Icon::Play);
        assert!(
            play.contains(r#"<polygon points="4.5,2.8 4.5,13.2 13,8""#),
            "{play}"
        );
    }
}
