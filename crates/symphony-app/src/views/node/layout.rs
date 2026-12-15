//! Layout follows the ports as drawn, from Camera back to the source artwork.
//! All coordinates are editor-only. The graph and its stacking order stay intact.
use super::*;

#[derive(Default)]
struct Card {
    inputs: Vec<(usize, NodeId)>,
    outputs: Vec<NodeId>,
    width: f32,
    band: usize,
}

type Cards = BTreeMap<NodeId, Card>;

/// Reserve a lane for each input branch, including the second use of a
/// shared source. Visit each subgraph just once, even in a large diamond DAG.
fn lanes(cards: &Cards, sinks: &[NodeId]) -> BTreeMap<NodeId, f32> {
    let mut x = BTreeMap::new();
    let mut cursor = 0.;
    let mut stack: Vec<_> = sinks.iter().rev().map(|&id| (id, None)).collect();
    while let Some((id, start)) = stack.pop() {
        if let Some(start) = start {
            x.insert(id, (start + cursor) * 0.5);
            continue;
        }
        let card = &cards[&id];
        if x.contains_key(&id) {
            cursor += W + NODE_GAP * 2.;
            continue;
        }
        let start = cursor;
        x.insert(id, cursor);
        stack.push((id, Some(start)));
        if card.inputs.is_empty() {
            cursor += card.width + NODE_GAP * 2.;
        }
        for &(_, source) in card.inputs.iter().rev() {
            stack.push((source, None));
        }
    }
    x
}

fn component(
    cards: &Cards,
    ids: &[NodeId],
    camera: Option<NodeId>,
) -> (BTreeMap<NodeId, Vec2>, Rect) {
    let mut depth = BTreeMap::new();
    let mut pending = BTreeMap::new();
    let mut ready = Vec::new();
    let mut sinks = Vec::new();
    for &id in ids {
        let card = &cards[&id];
        depth.insert(id, (card.band, 0usize));
        pending.insert(id, card.inputs.len());
        if card.inputs.is_empty() {
            ready.push(id);
        }
        if card.outputs.is_empty() {
            sinks.push(id);
        }
    }
    sinks.sort_by_key(|&id| (Some(id) != camera, id));
    while let Some(id) = ready.pop() {
        let (band, level) = depth[&id];
        for next in &cards[&id].outputs {
            if band >= cards[next].band {
                let target = depth.get_mut(next).unwrap();
                *target = (*target).max((band, level + 1));
            }
            let count = pending.get_mut(next).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.push(*next);
            }
        }
    }
    // Collapsing a group can introduce a cycle between otherwise acyclic cards.
    sinks.extend(
        pending
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(&id, _)| id),
    );
    // Drop short inputs alongside a nested Combine. Otherwise their long
    // cables converge behind it and seem to enter the wrong card.
    for &id in ids {
        let (band, level) = depth[&id];
        if band == 3 && level > 0 && pending[&id] == 0 {
            for &(_, source) in &cards[&id].inputs {
                if cards[&source].outputs.len() == 1 && cards[&source].band > 0 {
                    depth.insert(source, (band, level - 1));
                }
            }
        }
    }
    let mut x = lanes(cards, &sinks);
    let mut rows = BTreeMap::<_, Vec<NodeId>>::new();
    for &id in ids {
        rows.entry(depth[&id]).or_default().push(id);
    }
    // A fork sits over its destinations. Propagate this back up single
    // chains without reordering neighbouring branches or overlapping cards.
    for row in rows.values_mut().rev() {
        row.sort_by(|a, b| x[a].total_cmp(&x[b]));
        let mut right = f32::NEG_INFINITY;
        let mut shift = 0.;
        for &id in row.iter() {
            let card = &cards[&id];
            let target = if card.outputs.is_empty()
                || card.inputs.len() > 1
                || (card.outputs.len() == 1 && cards[&card.outputs[0]].inputs.len() > 1)
            {
                x[&id]
            } else {
                let (lo, hi) = card
                    .outputs
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), to| {
                        (lo.min(x[to]), hi.max(x[to]))
                    });
                (lo + hi) * 0.5
            };
            let at = target.max(right + card.width * 0.5);
            shift += target - at;
            right = at + card.width * 0.5 + NODE_GAP * 2.;
            x.insert(id, at);
        }
        let offset = shift / row.len() as f32;
        for id in row {
            *x.get_mut(id).unwrap() += offset;
        }
    }
    let mut bounds = Rect::NOTHING;
    let mut out = BTreeMap::new();
    let mut y = 0.;
    let mut prior = None;
    for ((band, _), row) in rows {
        if let Some(previous) = prior {
            y += if band == previous { 72. } else { 94. };
        }
        prior = Some(band);
        for id in row {
            let pos = Vec2::new(x[&id], y);
            out.insert(id, pos);
            bounds = bounds.union(Rect::from_center_size(
                pos.to_pos2(),
                Vec2::new(cards[&id].width, H),
            ));
        }
    }
    (out, bounds)
}

pub(super) fn arrange(s: &mut Session, state: &mut NodeViewState) {
    let graph = &s.doc.graph;
    let groups = &s.doc.node_groups;
    let mut cards = Cards::new();
    let mut group_ids = BTreeMap::new();
    let mut group_inputs = BTreeMap::new();
    let has_chart = graph
        .nodes()
        .any(|(_, n)| matches!(n.kind, NodeKind::Chart(_)));
    // Graph IDs index real nodes. Temporary IDs are used only in this layout.
    let start = graph.nodes().map(|(id, _)| id.0).max().unwrap_or(0) + 1;
    for (index, g) in groups.children(state.group).into_iter().enumerate() {
        let id = NodeId(start + index);
        group_ids.insert(g, id);
        let (inputs, outputs) = group_ports(graph, groups, g, has_chart);
        let width = W.max(inputs.len().max(outputs.len()) as f32 * 16. + 16. + GROUP_ARROW);
        group_inputs.extend(inputs.into_iter().enumerate().map(|(k, input)| (input, k)));
        cards.insert(
            id,
            Card {
                width,
                band: 1,
                ..Default::default()
            },
        );
    }
    let visible = |id| match groups.place(id, state.group) {
        Place::Here => Some(id),
        Place::In(g) => group_ids.get(&g).copied(),
        Place::Outside => None,
    };
    for (id, node) in graph.nodes() {
        if visible(id) == Some(id) {
            cards.insert(
                id,
                Card {
                    width: W,
                    band: arrange_band(&node.kind),
                    ..Default::default()
                },
            );
        }
    }
    for link in graph.links() {
        let (Some(from), Some(to)) = (visible(link.from), visible(link.to)) else {
            continue;
        };
        if from == to || !cards.contains_key(&from) || !cards.contains_key(&to) {
            continue;
        }
        let port = group_inputs
            .get(&(link.to, link.port))
            .copied()
            .unwrap_or(link.port);
        cards.get_mut(&from).unwrap().outputs.push(to);
        cards.get_mut(&to).unwrap().inputs.push((port, from));
    }
    for (&id, card) in &mut cards {
        card.inputs.sort_unstable();
        if graph
            .node(id)
            .is_some_and(|n| matches!(n.kind, NodeKind::Composite))
        {
            card.width = W.max((card.inputs.len() + 2) as f32 * 16.);
        }
    }
    let camera = visible(s.doc.display);
    let mut unseen: BTreeSet<_> = cards.keys().copied().collect();
    let mut positions = BTreeMap::new();
    let mut bounds = Rect::NOTHING;
    let mut shelf = 0.;
    let mut top = 0.;
    let mut shelf_bottom = 0.0_f32;
    let mut next = 0.;
    let mut limit = 0.;
    while let Some(seed) = camera
        .filter(|c| unseen.contains(c))
        .or_else(|| unseen.first().copied())
    {
        let mut ids = vec![];
        let mut todo = vec![seed];
        while let Some(id) = todo.pop() {
            if !unseen.remove(&id) {
                continue;
            }
            ids.push(id);
            todo.extend(cards[&id].inputs.iter().map(|&(_, id)| id));
            todo.extend(&cards[&id].outputs);
        }
        let (local, rect) = component(&cards, &ids, camera);
        let origin = if !bounds.is_finite() {
            shelf = rect.width() * 0.5 + 100.;
            next = shelf;
            limit = shelf + rect.width().max(3. * (W + 36.));
            Vec2::new(-rect.width() * 0.5, 25.)
        } else {
            if next > shelf && next + rect.width() > limit {
                next = shelf;
                top = shelf_bottom + 64.;
            }
            shelf_bottom = shelf_bottom.max(top + rect.height());
            let at = Vec2::new(next, 25. + top);
            next += rect.width() + 64.;
            at
        };
        let offset = origin - rect.min.to_vec2();
        bounds = bounds.union(rect.translate(offset));
        positions.extend(
            local
                .into_iter()
                .map(|(id, p)| (id, [p.x + offset.x, p.y + offset.y])),
        );
    }
    let mut edits = Vec::new();
    if !group_ids.is_empty() {
        let mut after = groups.clone();
        for (g, id) in group_ids {
            after.groups.get_mut(&g).unwrap().position = positions.remove(&id).unwrap();
        }
        if &after != groups {
            edits.push(Edit::SetNodeGroups {
                before: Box::new(groups.clone()),
                after: Box::new(after),
            });
        }
    }
    for (id, after) in positions {
        let before = s.doc.node_positions.get(&id).copied();
        if before != Some(after) {
            edits.push(Edit::MoveNode { id, before, after });
        }
    }
    s.history.apply(&mut s.doc, "Arrange nodes", edits);
    state.fit_next = bounds.is_finite().then_some(bounds);
    state.drag = None;
}
