use duplicate::duplicate;
use egui::{Context, Pos2, Rect, Sense, StrokeKind, Ui, Vec2};
use paste::paste;

use super::{drag_and_drop::TreeComponent, state::State, tab_removal::TabRemoval};
use crate::NodePath;
use crate::dock_area::tab_removal::ForcedRemoval;
use crate::tab_viewer::OnCloseResponse;
use crate::{
    AllowedSplits, DockArea, Node, NodeIndex, OverlayType, Style, SurfaceIndex, TabDestination,
    TabViewer,
    utils::{expand_to_pixel, fade_dock_style, map_to_pixel},
};

mod leaf;
mod main_surface;
mod separator;
mod window_surface;

pub(super) use separator::SeparatorAxis;

impl<Tab> DockArea<'_, Tab> {
    /// Symphony: where two dividers cross (a 2x2 grid of views), the long
    /// divider is really two segments. When the pointer rests on one
    /// segment, away from the crossing and with no button held, the grid
    /// is re-stored so that segment is its own divider: dragging it then
    /// moves only the views beside it (a right-hand panel can grow over the
    /// Timeline without moving the Camera above). Nothing moves on screen.
    fn transpose_for_pointer(&mut self, ui: &Ui) {
        let (Some(p), false) = (
            ui.input(|i| i.pointer.hover_pos()),
            ui.input(|i| i.pointer.any_down()),
        ) else {
            return;
        };
        let reach = {
            let s = &self.style.as_ref().unwrap().separator;
            s.width * 0.5 + s.extra_interact_width * 0.5 + 1.0
        };
        let tree = self.dock_state.main_surface_mut();
        let mut target = None;
        for (index, node) in tree.iter().enumerate() {
            let (split, horizontal) = match node {
                Node::Horizontal(s) => (s, true),
                Node::Vertical(s) => (s, false),
                _ => continue,
            };
            let i = crate::NodeIndex(index);
            let child = |c: crate::NodeIndex| match tree.iter().nth(c.0) {
                Some(Node::Vertical(s)) if horizontal => Some(s),
                Some(Node::Horizontal(s)) if !horizontal => Some(s),
                _ => None,
            };
            let (Some(a), Some(b)) = (child(i.left()), child(i.right())) else {
                continue;
            };
            let r = split.rect;
            if horizontal {
                // Columns of rows: is the pointer on the long vertical
                // divider, and are the two row dividers lined up?
                let x = r.left() + r.width() * split.fraction;
                let (ya, yb) = (
                    a.rect.top() + a.rect.height() * a.fraction,
                    b.rect.top() + b.rect.height() * b.fraction,
                );
                if (p.x - x).abs() <= reach
                    && (r.top()..=r.bottom()).contains(&p.y)
                    && (ya - yb).abs() <= 1.0
                    && (p.y - ya).abs() > 12.0
                {
                    target = Some(i);
                }
            } else {
                let y = r.top() + r.height() * split.fraction;
                let (xa, xb) = (
                    a.rect.left() + a.rect.width() * a.fraction,
                    b.rect.left() + b.rect.width() * b.fraction,
                );
                if (p.y - y).abs() <= reach
                    && (r.left()..=r.right()).contains(&p.x)
                    && (xa - xb).abs() <= 1.0
                    && (p.x - xa).abs() > 12.0
                {
                    target = Some(i);
                }
            }
        }
        if let Some(i) = target {
            tree.transpose_grid(i);
        }
    }

    /// Shows the docking hierarchy inside a [`Ui`].
    pub fn show_inside(mut self, ui: &mut Ui, tab_viewer: &mut impl TabViewer<Tab = Tab>) {
        self.style
            .get_or_insert(Style::from_egui(ui.style().as_ref()));
        self.window_bounds.get_or_insert(ui.ctx().content_rect());

        let mut state = State::load(ui.ctx(), self.id);

        // Symphony: let lined-up dividers move independently (see
        // `transpose_for_pointer`).
        self.transpose_for_pointer(ui);

        // Delay hover position one frame. On touch screens hover_pos() is None when any_released()
        if !ui.input(|i| i.pointer.any_released()) {
            state.last_hover_pos = ui.input(|i| i.pointer.hover_pos());
        }

        let (drag_data, hover_data) = ui.memory_mut(|mem| {
            (
                mem.data.remove_temp(self.id.with("drag_data")).flatten(),
                mem.data.remove_temp(self.id.with("hover_data")).flatten(),
            )
        });

        let pending_split = state.pending_split.take();
        state.preview = None;
        state.tab_slot = None;
        if hover_data.is_none() || drag_data.is_none() {
            state.edge_hover = None;
        }
        if let (Some(source), Some(hover)) = (drag_data, hover_data) {
            let style = self.style.as_ref().unwrap();
            state.set_drag_and_drop(source, hover, ui.ctx(), style);
            let tab_dst = self.show_drag_drop_overlay(ui, &mut state, tab_viewer);
            if let Some(TabDestination::Node(path, crate::TabInsert::Split(edge))) = &tab_dst {
                // Symphony: a quick pass over a split button should only light
                // it up. Physical edges have already waited for their dwell.
                // Never defer the drop itself or the panel under the pointer.
                const DELAY: f64 = 0.10;
                let now = ui.input(|i| i.time);
                let since = state.edge_hover.or(pending_split)
                    .filter(|(p, e, _)| p == path && e == edge)
                    .map_or(now, |(_, _, start)| start);
                state.pending_split = Some((*path, *edge, since));
                let remaining = DELAY - (now - since);
                if remaining <= 0.0 {
                    state.preview = Some((*path, *edge));
                } else {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(remaining));
                }
            }
            if let Some(TabDestination::Node(path, insert)) = &tab_dst {
                state.tab_slot = match insert {
                    crate::TabInsert::Insert(index) => Some((*path, index.0)),
                    crate::TabInsert::Append => Some((*path, self.dock_state[*path].tabs_count())),
                    _ => None,
                };
            }
            if ui.input(|i| i.pointer.primary_released())
                && let Some(destination) = tab_dst
            {
                let source = {
                    match state.dnd.as_ref().unwrap().drag.src {
                        TreeComponent::Tab(src) => src,
                        _ => todo!(
                            "collections of tabs, like nodes and surfaces can't be docked (yet)"
                        ),
                    }
                };
                let src_tab_count = self.dock_state[source.node_path()].tabs_count();
                // Symphony: moving within the strip already has its own indicator.
                let reorder = matches!(&destination, TabDestination::Node(dst, insert)
                    if *dst == source.node_path() &&
                    (src_tab_count == 1 || !matches!(insert, crate::TabInsert::Split(_))));
                if !reorder && let Ok(leaf) = self.dock_state.leaf(source.node_path()) {
                    tab_viewer.on_tab_move(ui.ctx(), &leaf.tabs[source.tab.0], state.lifted.unwrap_or(leaf.rect()));
                }
                let destination = match (destination, state.lifted) {
                    (TabDestination::Window(mut rect), Some(panel)) if state.live.is_some() => {
                        rect = Rect::from_min_size(panel.min, rect.size());
                        TabDestination::Window(rect)
                    }
                    (other, _) => other,
                };
                self.dock_state.move_tab(source, destination);
                // unhide tab bar on the source leaf when a tab is dragged out
                if self.hidable_tab_bars
                    && let Ok(leaf) = self.dock_state.leaf_mut(source.node_path())
                    && leaf.tabs.len() < src_tab_count
                    && leaf.tab_bar_hidden
                {
                    leaf.tab_bar_hidden = false;
                }
            }
        }

        if ui.input(|i| i.pointer.primary_released()) {
            state.reset_drag();
        }

        let style = self.style.as_ref().unwrap();
        let fade_surface =
            self.hovered_window_surface(&mut state, style.overlay.feel.fade_hold_time, ui.ctx());
        let fade_style = {
            fade_surface.is_some().then(|| {
                let mut fade_style = style.clone();
                fade_dock_style(&mut fade_style, style.overlay.surface_fade_opacity);
                (fade_style, style.overlay.surface_fade_opacity)
            })
        };

        for &surface_index in self.dock_state.valid_surface_indices().iter() {
            self.show_surface_inside(
                surface_index,
                ui,
                tab_viewer,
                &mut state,
                fade_style.as_ref().map(|(style, factor)| {
                    (style, *factor, fade_surface.unwrap_or(SurfaceIndex::main()))
                }),
            );
        }

        for removal in self.to_remove.drain(..).rev() {
            match removal {
                TabRemoval::Tab(path, ForcedRemoval(is_forced)) => {
                    if is_forced {
                        self.dock_state.remove_tab(path);
                    } else {
                        let leaf = &mut self.dock_state.leaf_mut(path.node_path()).unwrap();
                        match tab_viewer.on_close(&mut leaf.tabs[path.tab.0]) {
                            OnCloseResponse::Close => {
                                self.dock_state.remove_tab(path);
                            }
                            OnCloseResponse::Focus => {
                                leaf.active = path.tab;
                                self.new_focused = Some(path.node_path());
                            }
                            OnCloseResponse::Ignore => {
                                // no-op
                            }
                        }
                    }
                }
                TabRemoval::Node(path) => {
                    let mut all_tabs_are_closable = true;
                    for tab in self.dock_state[path].iter_tabs_mut() {
                        if !(tab_viewer.is_closeable(tab)
                            && matches!(tab_viewer.on_close(tab), OnCloseResponse::Close))
                        {
                            all_tabs_are_closable = false;
                        }
                    }
                    if all_tabs_are_closable {
                        self.dock_state.remove_leaf(path);
                    }
                }
                TabRemoval::Window(surface) => {
                    let mut all_tabs_are_closable = true;
                    for node in self.dock_state[surface].iter_mut() {
                        for tab in node.iter_tabs_mut() {
                            if !(tab_viewer.is_closeable(tab)
                                && matches!(tab_viewer.on_close(tab), OnCloseResponse::Close))
                            {
                                all_tabs_are_closable = false;
                            }
                        }
                    }
                    if all_tabs_are_closable {
                        self.dock_state.remove_surface(surface);
                    }
                }
            }
        }

        for path in self.to_detach.drain(..).rev() {
            let mouse_pos = state.last_hover_pos;
            // Symphony: Eject uses the same landing as dragging a tab out.
            if let Ok(leaf) = self.dock_state.leaf(path.node_path()) {
                tab_viewer.on_tab_move(ui.ctx(), &leaf.tabs[path.tab.0], leaf.rect());
            }
            self.dock_state.detach_tab(
                path,
                Rect::from_min_size(
                    mouse_pos.unwrap_or(Pos2::ZERO),
                    self.dock_state[path.node_path()]
                        .rect()
                        .map_or(Vec2::new(100., 150.), |rect| rect.size()),
                ),
            );
        }

        if let Some(focused) = self.new_focused {
            self.dock_state.set_focused_node_and_surface(focused);
        }

        state.store(ui.ctx(), self.id);
    }

    /// Returns some when windows are fading, and what surface index is being hovered over
    #[inline(always)]
    fn hovered_window_surface(
        &self,
        state: &mut State,
        hold_time: f32,
        ctx: &Context,
    ) -> Option<SurfaceIndex> {
        if let Some(dnd_state) = &state.dnd
            && dnd_state.is_locked(self.style.as_ref().unwrap(), ctx)
        {
            state.window_fade =
                Some((ctx.input(|i| i.time), dnd_state.hover.dst.surface_address()));
        }

        state.window_fade.and_then(|(time, surface)| {
            ctx.request_repaint();
            (hold_time > (ctx.input(|i| i.time) - time) as f32).then_some(surface)
        })
    }

    /// Resolve where a dragged tab would land given it's dropped this frame, returns `None` when the resulting drop is an invalid move.
    fn show_drag_drop_overlay(
        &mut self,
        ui: &Ui,
        state: &mut State,
        tab_viewer: &impl TabViewer<Tab = Tab>,
    ) -> Option<TabDestination> {
        let drag_state = state.dnd.as_mut().unwrap();
        let style = self.style.as_ref().unwrap();

        let deserted_node = {
            match (
                drag_state.drag.src.node_address(),
                drag_state.hover.dst.node_address(),
            ) {
                ((src_surf, Some(src_node)), (dst_surf, Some(dst_node))) => {
                    src_surf == dst_surf
                        && src_node == dst_node
                        && self.dock_state[src_surf][src_node].tabs_count() == 1
                }
                _ => false,
            }
        };

        // Not all scenarios can house all splits.
        let restricted_splits = if drag_state.hover.dst.is_surface() || deserted_node {
            AllowedSplits::None
        } else {
            AllowedSplits::All
        };
        let allowed_splits = self.allowed_splits & restricted_splits;

        let allowed_in_window = match drag_state.drag.src {
            TreeComponent::Tab(path) => {
                let Node::Leaf(leaf) = &mut self.dock_state[path.node_path()] else {
                    unreachable!("tab drags can only come from leaf nodes")
                };
                tab_viewer.allowed_in_windows(&mut leaf.tabs[path.tab.0])
            }
            _ => todo!("collections of tabs, like nodes or surfaces, can't be dragged! (yet)"),
        };

        if let Some(pointer) = state.last_hover_pos {
            drag_state.pointer = pointer;
        }

        let window_bounds = self.window_bounds.unwrap();
        if drag_state.is_on_title_bar() {
            state.edge_hover = None;
        }
        match (style.overlay.overlay_type, drag_state.is_on_title_bar()) {
            (OverlayType::HighlightedAreas, _) | (_, true) => drag_state.resolve_traditional(
                ui,
                style,
                allowed_splits,
                allowed_in_window,
                window_bounds,
            ),
            (OverlayType::Widgets, false) => drag_state.resolve_icon_based(
                &mut state.edge_hover,
                ui,
                style,
                allowed_splits,
                allowed_in_window,
                window_bounds,
            ),
        }
    }

    /// Show a single surface of a [`DockState`].
    fn show_surface_inside(
        &mut self,
        surf_index: SurfaceIndex,
        ui: &mut Ui,
        tab_viewer: &mut impl TabViewer<Tab = Tab>,
        state: &mut State,
        fade_style: Option<(&Style, f32, SurfaceIndex)>,
    ) {
        if surf_index.is_main() {
            self.show_root_surface_inside(ui, tab_viewer, state);
        } else {
            self.show_window_surface(ui, surf_index, tab_viewer, state, fade_style);
        }
    }

    fn render_nodes(
        &mut self,
        ui: &mut Ui,
        tab_viewer: &mut impl TabViewer<Tab = Tab>,
        state: &mut State,
        surf_index: SurfaceIndex,
        fade_style: Option<(&Style, f32)>,
    ) {
        // First compute all rect sizes in the node graph.
        let max_rect = self.allocate_area_for_root_node(ui, surf_index);
        for node_index in self.dock_state[surf_index].breadth_first_index_iter() {
            let path = NodePath {
                surface: surf_index,
                node: node_index,
            };
            if self.dock_state[path].is_parent() {
                self.compute_rect_sizes(ui, path, max_rect);
            }
        }

        // Then, draw the bodies of each leaves.
        for node_index in self.dock_state[surf_index].breadth_first_index_iter() {
            let path = NodePath {
                surface: surf_index,
                node: node_index,
            };
            if self.dock_state[path].is_leaf() {
                self.show_leaf(ui, state, path, tab_viewer, fade_style);
            }
        }

        // Finally, draw separators so that their "interaction zone" is above
        // bodies (see `SeparatorStyle::extra_interact_width`).
        let fade_style = fade_style.map(|(style, _)| style);
        let mut separators = Vec::new();
        for node_index in self.dock_state[surf_index].breadth_first_index_iter() {
            let path = NodePath {
                surface: surf_index,
                node: node_index,
            };
            if self.dock_state[surf_index][node_index].is_parent() {
                separators.extend(self.show_separator(ui, path, fade_style));
            }
        }

        if self.draggable_separator_junctions {
            self.show_separator_junctions(ui, state, surf_index, &separators, fade_style);
        }
    }

    fn allocate_area_for_root_node(&mut self, ui: &mut Ui, surface: SurfaceIndex) -> Rect {
        let style = self.style.as_ref().unwrap();
        let mut rect = ui.available_rect_before_wrap();

        if let Some(margin) = style.dock_area_padding {
            rect.min += margin.left_top();
            rect.max -= margin.right_bottom();
        }

        ui.painter().rect_stroke(
            rect,
            style.main_surface_border_rounding,
            style.main_surface_border_stroke,
            StrokeKind::Inside,
        );
        if surface == SurfaceIndex::main() {
            rect = rect.expand(-style.main_surface_border_stroke.width / 2.0);
        }
        ui.allocate_rect(rect, Sense::hover());

        if self.dock_state[surface].is_empty() {
            return rect;
        }
        self.dock_state[surface][NodeIndex::root()].set_rect(rect);
        rect
    }

    fn compute_rect_sizes(&mut self, ui: &Ui, path: NodePath, max_rect: Rect) {
        assert!(self.dock_state[path].is_parent());

        let style = self.style.as_ref().unwrap();
        let pixels_per_point = ui.ctx().pixels_per_point();

        let left_collapsed_count = self.dock_state[path.left_node()].collapsed_leaf_count();
        let right_collapsed_count = self.dock_state[path.right_node()].collapsed_leaf_count();
        let left_collapsed = self.dock_state[path.left_node()].is_collapsed();
        let right_collapsed = self.dock_state[path.right_node()].is_collapsed();

        if (left_collapsed || right_collapsed)
            && let Node::Vertical(split) = &mut self.dock_state[path.surface][path.node]
        {
            let rect = split.rect();
            debug_assert!(!rect.any_nan() && rect.is_finite());
            let rect = expand_to_pixel(rect, pixels_per_point);

            // A subtree of `n` collapsed leaves stacks `n` tab bars with `n - 1` separators
            // between them; the half separator is the one straddling `border_y` itself.
            let collapsed_height = |leaf_count: i32| {
                leaf_count as f32 * style.tab_bar.height
                    + (leaf_count as f32 - 0.5) * style.separator.width
            };

            if left_collapsed {
                // EITHER only left collapsed OR left and right both collapsed
                let border_y = rect.min.y + collapsed_height(left_collapsed_count);
                let left_separator_border = map_to_pixel(
                    border_y - style.separator.width * 0.5,
                    pixels_per_point,
                    f32::round,
                );
                let right_separator_border = map_to_pixel(
                    border_y + style.separator.width * 0.5,
                    pixels_per_point,
                    f32::round,
                );
                let left = rect
                    .intersect(Rect::everything_above(left_separator_border))
                    .intersect(max_rect);
                let right = rect
                    .intersect(Rect::everything_below(right_separator_border))
                    .intersect(max_rect);
                self.dock_state[path.left_node()].set_rect(left);
                self.dock_state[path.right_node()].set_rect(right);
            } else {
                // Only right collapsed
                let border_y = rect.max.y - collapsed_height(right_collapsed_count);
                let left_separator_border = map_to_pixel(
                    border_y - style.separator.width * 0.5,
                    pixels_per_point,
                    f32::round,
                );
                let right_separator_border = map_to_pixel(
                    border_y + style.separator.width * 0.5,
                    pixels_per_point,
                    f32::round,
                );
                let left = rect
                    .intersect(Rect::everything_above(left_separator_border))
                    .intersect(max_rect);
                let right = rect
                    .intersect(Rect::everything_below(right_separator_border))
                    .intersect(max_rect);
                self.dock_state[path.left_node()].set_rect(left);
                self.dock_state[path.right_node()].set_rect(right);
            }
            return;
        }

        duplicate! {
            [
                orientation   dim_point  dim_size  left_of    right_of;
                [Horizontal]  [x]        [width]   [left_of]  [right_of];
                [Vertical]    [y]        [height]  [above]    [below];
            ]
            if let Node::orientation(split) = &mut self.dock_state[path.surface][path.node] {
                let rect = split.rect;
                debug_assert!(!rect.any_nan() && rect.is_finite());
                let rect = expand_to_pixel(rect, pixels_per_point);

                let dim_size = rect.dim_size();
                let midpoint = if dim_size > 0.0 {
                    rect.min.dim_point + dim_size * split.fraction
                } else {
                    rect.min.dim_point
                };

                let left_separator_border = map_to_pixel(
                    midpoint - style.separator.width * 0.5,
                    pixels_per_point,
                    f32::round
                );
                let right_separator_border = map_to_pixel(
                    midpoint + style.separator.width * 0.5,
                    pixels_per_point,
                    f32::round
                );

                paste! {
                    let left = rect.intersect(Rect::[<everything_ left_of>](left_separator_border)).intersect(max_rect);
                    let right = rect.intersect(Rect::[<everything_ right_of>](right_separator_border)).intersect(max_rect);
                }

                self.dock_state[path.left_node()].set_rect(left);
                self.dock_state[path.right_node()].set_rect(right);
            }
        }
    }
}
