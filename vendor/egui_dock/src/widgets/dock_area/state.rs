use egui::{Context, Id, Pos2};

use super::drag_and_drop::{DragData, DragDropState, HoverData};
use super::show::SeparatorAxis;
use crate::{NodePath, Style, SurfaceIndex};

#[derive(Clone, Debug, Default)]
pub(super) struct State {
    // Symphony: preview geometry is transient and never enters the saved tree.
    pub edge_hover: Option<(NodePath, crate::Split, f64)>,
    pub pending_split: Option<(NodePath, crate::Split, f64)>,
    pub preview: Option<(NodePath, crate::Split)>,
    pub tab_slot: Option<(NodePath, usize)>,
    pub tab_width: f32,
    pub live: Option<crate::TabPath>,
    pub lifted: Option<egui::Rect>,
    pub drag_start: Option<Pos2>,
    pub last_hover_pos: Option<Pos2>,
    pub dnd: Option<DragDropState>,
    pub window_fade: Option<(f64, SurfaceIndex)>,
    pub dragged_junction: Option<Vec<(NodePath, SeparatorAxis)>>,
}

impl State {
    #[inline(always)]
    pub(super) fn load(ctx: &Context, id: Id) -> Self {
        ctx.data_mut(|d| d.get_temp(id)).unwrap_or_default()
    }

    #[inline(always)]
    pub(super) fn store(self, ctx: &Context, id: Id) {
        ctx.data_mut(|d| d.insert_temp(id, self));
    }

    pub(super) fn reset_drag(&mut self) {
        self.edge_hover = None;
        self.pending_split = None;
        self.preview = None;
        self.tab_slot = None;
        self.live = None;
        self.lifted = None;
        self.tab_width = 0.;
        self.dnd = None;
        self.window_fade = None;
        self.drag_start = None;
        self.dragged_junction = None;
    }

    pub(super) fn set_drag_and_drop(
        &mut self,
        drag: DragData,
        drop: HoverData,
        ctx: &Context,
        style: &Style,
    ) {
        if !self.is_drag_drop_locked(ctx, style) {
            self.dnd = Some(DragDropState {
                hover: drop,
                drag,
                pointer: ctx.pointer_hover_pos().unwrap_or(Pos2::ZERO),
                locked: None,
            })
        }
    }

    #[inline(always)]
    fn is_drag_drop_locked(&self, ctx: &Context, style: &Style) -> bool {
        self.dnd
            .as_ref()
            .is_some_and(|drag_drop_state| drag_drop_state.is_locked(style, ctx))
    }
}

// Symphony: retarget from the current paint position when the pointer
// reverses. Ease out quickly, overshoot by just under 2%, then settle.
#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    to: f32,
    start: f64,
}

pub(super) fn glide(ctx: &Context, id: Id, target: f32, seconds: f32) -> f32 {
    if seconds <= 0. {
        ctx.data_mut(|d| d.remove::<Glide>(id));
        return target;
    }
    let now = ctx.input(|i| i.time);
    let (value, moving) = ctx.data_mut(|d| {
        let g = d.get_temp::<Glide>(id).unwrap_or(Glide { from: 0., to: 0., start: now });
        let t = ((now - g.start) as f32 / seconds).clamp(0., 1.);
        let u = t - 1.;
        let value = g.to + (g.to - g.from) * u * u * (1.65 * u + 0.65);
        if target != g.to {
            d.insert_temp(id, Glide { from: value, to: target, start: now });
            (value, true)
        } else {
            (value, t < 1. && g.to != g.from)
        }
    });
    if moving { ctx.request_repaint(); }
    value
}
