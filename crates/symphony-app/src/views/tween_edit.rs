//! Seeing and fixing which line matches which between two keys
//! (docs/plans/inbetweening.md, milestone 2). Both keys show over the
//! canvas: each pair in its own colour, bright in the first key and faint
//! in the second, with a thread between them; a line with no partner is
//! dashed. Click a line, then its partner in the other key, to pair them.
//! Click a thread's dot to part a pair. Right-click a pair for more.

use eframe::egui::{self, Align2, Color32, Pos2, Stroke as EStroke, Vec2};
use symphony_core::id::Id;
use symphony_core::math::Affine;
use symphony_core::stroke::Drawing;
use symphony_core::tween::{self, Pair};
use symphony_ui::theme;

use super::chart_edit::{bar_frame, bar_style, hint};
use crate::session::{ApplyMode, Session};

/// A line (or paint zone) in one of the two keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    /// In the second key.
    pub second: bool,
    pub fill: bool,
    pub id: Id,
}

/// The match editor, open on one set of in-betweens.
#[derive(Clone, Debug)]
pub struct MatchEdit {
    pub tween: Id,
    /// The first half of a pairing: the line clicked first.
    pub picked: Option<Pick>,
    /// The pair a right-click opened the menu on.
    menu: Option<usize>,
    /// The pairs as matched now, cached with what they came from: both
    /// keys' fingerprints and the stored pairs. Matching runs again only
    /// when one of those changes, never every frame.
    shown: Option<(u64, u64, Vec<Pair>, Vec<Pair>)>,
}

impl MatchEdit {
    pub fn new(tween: Id) -> Self {
        MatchEdit {
            tween,
            picked: None,
            menu: None,
            shown: None,
        }
    }
}

/// What the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Line(Pick),
    /// Pair `i`'s thread (its dot).
    Thread(usize),
}

/// A line or outline of a key, on screen.
struct Drawn {
    pair: usize,
    pick: Pick,
    points: Vec<Pos2>,
}

/// The points of line (or paint zone outline) `id` in `d`.
fn shape(d: &Drawing, fill: bool, id: Id) -> Option<Vec<[f32; 2]>> {
    if fill {
        d.fills
            .iter()
            .find(|f| f.id == id)
            .and_then(|f| f.contours.first().cloned())
    } else {
        d.strokes
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.points.iter().map(|p| [p.x, p.y]).collect())
    }
}

/// Pair `i`'s colour: hues spread by the golden angle, so neighbours in
/// the list never look alike.
fn colour(i: usize) -> Color32 {
    let hue = (i as f32 * 0.618_034).fract();
    egui::ecolor::Hsva::new(hue, 0.62, 0.98, 1.0).into()
}

/// The point halfway along a line, or an outline's centre.
fn middle(points: &[Pos2], closed: bool) -> Pos2 {
    if closed {
        let n = points.len().max(1) as f32;
        let sum = points.iter().fold(Vec2::ZERO, |acc, p| acc + p.to_vec2());
        return (sum / n).to_pos2();
    }
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = total / 2.0;
    for w in points.windows(2) {
        let d = w[0].distance(w[1]);
        if d >= left && d > 0.0 {
            return w[0] + (w[1] - w[0]) * (left / d);
        }
        left -= d;
    }
    points.first().copied().unwrap_or_default()
}

fn distance_to(p: Pos2, points: &[Pos2], closed: bool) -> f32 {
    let segment = |a: Pos2, b: Pos2| {
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
        p.distance(a + ab * t)
    };
    let mut best = points.first().map_or(f32::INFINITY, |&a| p.distance(a));
    for w in points.windows(2) {
        best = best.min(segment(w[0], w[1]));
    }
    if closed && points.len() > 2 {
        best = best.min(segment(points[points.len() - 1], points[0]));
    }
    best
}

/// Draw the match editor over the canvas and handle its clicks. `to_screen`
/// takes the keys' drawing space to the screen. True while it's open: the
/// canvas's tools stand aside.
pub fn ui(
    ui: &egui::Ui,
    response: &egui::Response,
    painter: &egui::Painter,
    s: &mut Session,
    to_screen: Affine,
) -> bool {
    let Some(edit) = s.match_edit.as_mut() else {
        return false;
    };
    let Some(index) = s.doc.tweens.iter().position(|t| t.id == edit.tween) else {
        s.match_edit = None;
        return false;
    };
    let tween = &s.doc.tweens[index];
    let (Some(a), Some(b)) = (
        s.doc.drawings.get(&tween.from),
        s.doc.drawings.get(&tween.to),
    ) else {
        s.match_edit = None;
        return false;
    };
    let prints = (tween::print(a), tween::print(b));
    let fresh = matches!(&edit.shown, Some((pa, pb, from, _))
        if (*pa, *pb) == prints && *from == tween.pairs);
    if !fresh {
        let pairs = tween::match_keys(a, b, &tween.pairs);
        edit.shown = Some((prints.0, prints.1, tween.pairs.clone(), pairs));
    }
    let pairs: Vec<Pair> = edit.shown.as_ref().map(|c| c.3.clone()).unwrap_or_default();

    let screen = |p: [f32; 2]| {
        let (x, y) = to_screen.apply(p[0], p[1]);
        Pos2::new(x, y)
    };
    let mut drawn: Vec<Drawn> = Vec::new();
    for (i, pair) in pairs.iter().enumerate() {
        for (second, id) in [(false, pair.a), (true, pair.b)] {
            let Some(id) = id else {
                continue;
            };
            let key = if second { b } else { a };
            let path = pair
                .path(key, second)
                .map(|points| points.into_iter().map(|p| [p.x, p.y]).collect());
            if let Some(points) = path.or_else(|| shape(key, pair.fill, id)) {
                drawn.push(Drawn {
                    pair: i,
                    pick: Pick {
                        second,
                        fill: pair.fill,
                        id,
                    },
                    points: points.into_iter().map(screen).collect(),
                });
            }
        }
    }
    let ends = |i: usize| {
        let of = |second: bool| {
            drawn
                .iter()
                .find(|d| d.pair == i && d.pick.second == second)
                .map(|d| middle(&d.points, d.pick.fill))
        };
        of(false).zip(of(true))
    };

    // What's under the pointer: a thread's dot first (it's small), then
    // the nearest line.
    let hover = response.hover_pos().and_then(|p| {
        let thread = (0..pairs.len())
            .filter_map(|i| ends(i).map(|(x, y)| (i, p.distance(x.lerp(y, 0.5)))))
            .filter(|&(_, d)| d < 8.0)
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(i, _)| Hit::Thread(i));
        thread.or_else(|| {
            drawn
                .iter()
                .map(|d| (d.pick, distance_to(p, &d.points, d.pick.fill)))
                .filter(|&(_, d)| d < 7.0)
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(pick, _)| Hit::Line(pick))
        })
    });

    // The keys over a dimmed canvas.
    painter.rect_filled(response.rect, 0.0, theme::BG_BASE.gamma_multiply(0.78));
    let picked = edit.picked;
    for d in &drawn {
        let pair = &pairs[d.pair];
        let matched = pair.a.is_some() && pair.b.is_some();
        let lit = hover == Some(Hit::Line(d.pick))
            || hover == Some(Hit::Thread(d.pair))
            || picked == Some(d.pick);
        let mut c = if picked == Some(d.pick) {
            theme::ACCENT_SELECT
        } else if matched {
            colour(d.pair)
        } else {
            theme::TEXT_SECONDARY
        };
        if d.pick.second && picked != Some(d.pick) {
            c = c.gamma_multiply(0.5);
        }
        let width = if d.pick.second { 1.75 } else { 2.5 } + if lit { 1.5 } else { 0.0 };
        let mut points = d.points.clone();
        if d.pick.fill && points.len() > 2 {
            points.push(points[0]);
        }
        if matched {
            painter.add(egui::Shape::line(points, EStroke::new(width, c)));
        } else {
            painter.extend(egui::Shape::dashed_line(
                &points,
                EStroke::new(width, c),
                6.0,
                4.0,
            ));
        }
    }
    for (i, pair) in pairs.iter().enumerate() {
        let Some((x, y)) = ends(i) else {
            continue;
        };
        let c = colour(i);
        let lit = hover == Some(Hit::Thread(i));
        painter.line_segment(
            [x, y],
            EStroke::new(if lit { 2.0 } else { 1.0 }, c.gamma_multiply(0.7)),
        );
        let dot = x.lerp(y, 0.5);
        painter.circle_filled(dot, if lit { 5.5 } else { 4.0 }, theme::BG_BASE);
        painter.circle_filled(dot, if lit { 4.0 } else { 2.75 }, c);
        // Where each line starts, so a pair running the wrong way shows:
        // the dots should sit at the same end of both lines.
        if !pair.fill {
            let start = |second: bool, last: bool| {
                drawn
                    .iter()
                    .find(|d| d.pair == i && d.pick.second == second)
                    .and_then(|d| {
                        if last {
                            d.points.last()
                        } else {
                            d.points.first()
                        }
                    })
                    .copied()
            };
            for p in [start(false, false), start(true, pair.reversed)]
                .into_iter()
                .flatten()
            {
                painter.circle_filled(p, 3.5, theme::BG_BASE);
                painter.circle_filled(p, 2.25, c);
            }
        }
    }

    let unmatched = pairs
        .iter()
        .filter(|p| p.a.is_none() || p.b.is_none())
        .count();
    let paired = pairs.len() - unmatched;
    let help = match picked {
        Some(p) if p.second => "Now click its partner in the first key (bright)   Esc to let go",
        Some(_) => "Now click its partner in the second key (faint)   Esc to let go",
        None => "Click a line, then its partner   Click a thread's dot to part a pair   Right-click for more",
    };
    painter.text(
        response.rect.center_top() + Vec2::new(0.0, 8.0),
        Align2::CENTER_TOP,
        help,
        theme::dense(),
        theme::TEXT_PRIMARY,
    );
    if hover.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // What to do, decided while `s` is only read; done after.
    enum Act {
        Pair(bool, Id, Id),
        Unpair(usize),
        Flip(usize),
        Release(usize),
        Update,
        Close,
    }
    let mut act = None;
    let Some(edit) = s.match_edit.as_mut() else {
        return true;
    };
    if response.clicked() {
        match hover {
            Some(Hit::Thread(i)) => act = Some(Act::Unpair(i)),
            Some(Hit::Line(pick)) => match edit.picked {
                Some(first) if first == pick => edit.picked = None,
                Some(first) if first.second != pick.second && first.fill == pick.fill => {
                    let (ia, ib) = if first.second {
                        (pick.id, first.id)
                    } else {
                        (first.id, pick.id)
                    };
                    act = Some(Act::Pair(pick.fill, ia, ib));
                    edit.picked = None;
                }
                _ => edit.picked = Some(pick),
            },
            None => edit.picked = None,
        }
    }
    if response.secondary_clicked() {
        edit.menu = match hover {
            Some(Hit::Thread(i)) => Some(i),
            Some(Hit::Line(pick)) => drawn.iter().find(|d| d.pick == pick).map(|d| d.pair),
            None => None,
        };
    }
    let menu = edit.menu;
    response.context_menu(|ui| {
        if let Some(i) = menu.filter(|&i| i < pairs.len()) {
            let pair = &pairs[i];
            let both = pair.a.is_some() && pair.b.is_some();
            let separate = if pair.is_chain() {
                "Separate Strokes"
            } else {
                "Part These Lines"
            };
            if both && ui.button(separate).clicked() {
                act = Some(Act::Unpair(i));
                ui.close();
            }
            if both && !pair.fill && ui.button("Flip Direction").clicked() {
                act = Some(Act::Flip(i));
                ui.close();
            }
            if ui
                .add_enabled(pair.pinned, egui::Button::new("Let Symphony Match"))
                .on_hover_text("Forget your choice for these lines")
                .clicked()
            {
                act = Some(Act::Release(i));
                ui.close();
            }
            ui.separator();
        }
        if ui.button("Update Motion Assist").clicked() {
            act = Some(Act::Update);
            ui.close();
        }
        if ui.button("Done").clicked() {
            act = Some(Act::Close);
            ui.close();
        }
    });
    let (escape, enter) = ui.ctx().input(|i| {
        (
            i.key_pressed(egui::Key::Escape),
            i.key_pressed(egui::Key::Enter),
        )
    });
    if escape {
        if edit.picked.is_some() {
            edit.picked = None;
        } else {
            act = Some(Act::Close);
        }
    }
    if enter {
        act = Some(Act::Close);
    }

    // The bar: what's matched, and the way out.
    let waits = s.apply_mode == ApplyMode::Button;
    egui::Area::new(egui::Id::unique("tween-match-bar"))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(response.rect.center_bottom() - Vec2::new(0.0, 14.0))
        .constrain_to(response.rect.shrink(8.0))
        .show(ui.ctx(), |ui| {
            bar_frame().show(ui, |ui| {
                bar_style(ui);
                ui.horizontal(|ui| {
                    hint(
                        ui,
                        &format!(
                            "{paired} pair{}, {unmatched} without a partner",
                            if paired == 1 { "" } else { "s" }
                        ),
                    );
                    let update = if waits {
                        symphony_ui::widgets::primary_button(ui, "Update Motion Assist", true)
                    } else {
                        ui.button("Update Motion Assist")
                    };
                    if update
                        .on_hover_text("Match the keys again and draw the in-betweens again")
                        .clicked()
                    {
                        act = Some(Act::Update);
                    }
                    if ui.button("Done").clicked() {
                        act = Some(Act::Close);
                    }
                });
            });
        });

    let redraw = !waits;
    let result = match act {
        None => Ok(0),
        Some(Act::Close) => {
            s.match_edit = None;
            Ok(0)
        }
        Some(Act::Update) => s.retween(index, "Update Motion Assist", true, |a, b, p| {
            tween::match_keys(a, b, p)
        }),
        Some(Act::Pair(fill, ia, ib)) => s.retween(index, "Pair lines", redraw, |a, b, p| {
            tween::pin_pair(a, b, p, fill, ia, ib)
        }),
        Some(Act::Unpair(i)) => s.retween(index, "Part lines", redraw, |a, b, p| {
            tween::unpair(a, b, p, i)
        }),
        Some(Act::Flip(i)) => s.retween(index, "Flip line direction", redraw, |a, b, p| {
            tween::flip(a, b, p, i)
        }),
        Some(Act::Release(i)) => s.retween(index, "Let Symphony match", redraw, |a, b, p| {
            tween::release(a, b, p, i)
        }),
    };
    match result {
        Ok(kept) if kept > 0 => s.note(format!(
            "Drawn again, except {kept} in-between{} you changed by hand.",
            if kept == 1 { "" } else { "s" }
        )),
        Ok(_) => {}
        Err(e) => s.note(e),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_hit_near_it_and_its_middle_is_halfway() {
        let line = [Pos2::new(0.0, 0.0), Pos2::new(100.0, 0.0)];
        assert!(distance_to(Pos2::new(50.0, 5.0), &line, false) < 5.01);
        assert_eq!(middle(&line, false), Pos2::new(50.0, 0.0));
        assert_ne!(colour(0), colour(1));
    }
}
