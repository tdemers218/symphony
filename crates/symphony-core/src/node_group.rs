//! Node groups (Harmony's Group node), for keeping the Node view tidy.
//!
//! A group only changes how the Node view shows the graph. Its nodes
//! are still ordinary nodes in the one graph, so rendering, keys, the
//! Timeline and undo of everything else are untouched. Outside the group
//! it is one card. Its ports are its open ends: inputs fed from outside
//! or still empty, and outputs that feed outside or go nowhere yet (the
//! part Harmony's Multi-Port-In and Multi-Port-Out nodes play). Groups
//! nest.

use crate::graph::NodeId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GroupId(pub u32);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeGroup {
    pub name: String,
    /// The group it sits in; None at the top of the graph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<GroupId>,
    /// Where its card sits in its parent, in Node view units.
    pub position: [f32; 2],
}

/// Where something shows when the Node view looks at one level (the top,
/// or inside a group).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// As itself, at this level.
    Here,
    /// Folded into this group's card (a group at this level).
    In(GroupId),
    /// Not under this level at all.
    Outside,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NodeGroups {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<GroupId, NodeGroup>,
    /// The group each grouped node is directly in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<NodeId, GroupId>,
}

impl NodeGroups {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.members.is_empty()
    }

    pub fn get(&self, id: GroupId) -> Option<&NodeGroup> {
        self.groups.get(&id)
    }

    /// The group `node` is directly in (one that still exists).
    pub fn group_of(&self, node: NodeId) -> Option<GroupId> {
        self.members
            .get(&node)
            .copied()
            .filter(|g| self.groups.contains_key(g))
    }

    /// `group` and the groups around it, innermost first.
    pub fn chain(&self, group: Option<GroupId>) -> Vec<GroupId> {
        let mut out = Vec::new();
        let mut at = group;
        while let Some(g) = at {
            // A broken file could loop; a group can't be its own ancestor.
            if out.contains(&g) || !self.groups.contains_key(&g) {
                break;
            }
            out.push(g);
            at = self.groups[&g].parent;
        }
        out
    }

    /// From the top down to `level`, for the breadcrumb.
    pub fn path(&self, level: Option<GroupId>) -> Vec<GroupId> {
        let mut path = self.chain(level);
        path.reverse();
        path
    }

    /// Where something directly in `group` shows at `level`.
    fn place_in(&self, group: Option<GroupId>, level: Option<GroupId>) -> Place {
        let chain = self.chain(group);
        match level {
            None => chain.last().map_or(Place::Here, |&top| Place::In(top)),
            Some(level) => match chain.iter().position(|&g| g == level) {
                Some(0) => Place::Here,
                Some(i) => Place::In(chain[i - 1]),
                None => Place::Outside,
            },
        }
    }

    pub fn place(&self, node: NodeId, level: Option<GroupId>) -> Place {
        self.place_in(self.group_of(node), level)
    }

    /// Where a group's own card shows at `level`.
    pub fn group_place(&self, group: GroupId, level: Option<GroupId>) -> Place {
        let parent = self.groups.get(&group).and_then(|g| g.parent);
        match self.place_in(parent, level) {
            Place::Here => Place::In(group),
            other => other,
        }
    }

    /// The groups whose cards show at `level`.
    pub fn children(&self, level: Option<GroupId>) -> Vec<GroupId> {
        self.groups
            .iter()
            .filter(|(_, g)| g.parent == level)
            .map(|(&id, _)| id)
            .collect()
    }

    /// Whether `node` is in `group`, directly or in a group inside it.
    pub fn contains(&self, group: GroupId, node: NodeId) -> bool {
        self.chain(self.group_of(node)).contains(&group)
    }

    fn fresh_id(&self) -> GroupId {
        GroupId(self.groups.keys().next_back().map_or(1, |g| g.0 + 1))
    }

    /// A name no other group uses: "Group", "Group 2", …
    pub fn fresh_name(&self) -> String {
        let taken: BTreeSet<&str> = self.groups.values().map(|g| g.name.as_str()).collect();
        (1..)
            .map(|n| {
                if n == 1 {
                    "Group".to_owned()
                } else {
                    format!("Group {n}")
                }
            })
            .find(|name| !taken.contains(name.as_str()))
            .unwrap_or_default()
    }

    /// Put `nodes` and `groups` (all at `level`) into a new group at
    /// `level`, its card at `position`. Returns the new group.
    pub fn group(
        &mut self,
        nodes: &[NodeId],
        groups: &[GroupId],
        level: Option<GroupId>,
        position: [f32; 2],
    ) -> GroupId {
        let id = self.fresh_id();
        let name = self.fresh_name();
        self.groups.insert(
            id,
            NodeGroup {
                name,
                parent: level,
                position,
            },
        );
        for &node in nodes {
            self.members.insert(node, id);
        }
        for g in groups {
            if *g != id {
                if let Some(group) = self.groups.get_mut(g) {
                    group.parent = Some(id);
                }
            }
        }
        id
    }

    /// Take `group` apart: what was in it moves up to its parent.
    pub fn ungroup(&mut self, group: GroupId) {
        let Some(removed) = self.groups.remove(&group) else {
            return;
        };
        let parent = removed.parent;
        for g in self.groups.values_mut() {
            if g.parent == Some(group) {
                g.parent = parent;
            }
        }
        let inside: Vec<NodeId> = self
            .members
            .iter()
            .filter(|(_, g)| **g == group)
            .map(|(&n, _)| n)
            .collect();
        for node in inside {
            match parent {
                Some(p) => {
                    self.members.insert(node, p);
                }
                None => {
                    self.members.remove(&node);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(i: usize) -> NodeId {
        NodeId(i)
    }

    #[test]
    fn grouped_nodes_fold_into_the_card_at_the_top() {
        let mut g = NodeGroups::default();
        let a = g.group(&[n(1), n(2)], &[], None, [0.0, 0.0]);
        assert_eq!(g.place(n(1), None), Place::In(a));
        assert_eq!(g.place(n(3), None), Place::Here);
        assert_eq!(g.place(n(1), Some(a)), Place::Here);
        assert_eq!(g.place(n(3), Some(a)), Place::Outside);
        assert_eq!(g.group_place(a, None), Place::In(a));
        assert_eq!(g.children(None), vec![a]);
    }

    #[test]
    fn groups_nest() {
        let mut g = NodeGroups::default();
        let inner = g.group(&[n(1)], &[], None, [0.0, 0.0]);
        let outer = g.group(&[n(2)], &[inner], None, [0.0, 0.0]);
        assert_eq!(g.place(n(1), None), Place::In(outer));
        assert_eq!(g.place(n(1), Some(outer)), Place::In(inner));
        assert_eq!(g.place(n(1), Some(inner)), Place::Here);
        assert_eq!(g.path(Some(inner)), vec![outer, inner]);
        assert!(g.contains(outer, n(1)));
        assert_eq!(g.group_place(inner, None), Place::In(outer));
        assert_eq!(g.group_place(inner, Some(outer)), Place::In(inner));
    }

    #[test]
    fn ungrouping_moves_everything_up_a_level() {
        let mut g = NodeGroups::default();
        let inner = g.group(&[n(1)], &[], None, [0.0, 0.0]);
        let outer = g.group(&[n(2)], &[inner], None, [0.0, 0.0]);
        g.ungroup(outer);
        assert_eq!(g.place(n(2), None), Place::Here);
        assert_eq!(g.place(n(1), None), Place::In(inner));
        g.ungroup(inner);
        assert!(g.is_empty());
    }

    #[test]
    fn new_groups_get_their_own_names() {
        let mut g = NodeGroups::default();
        let a = g.group(&[n(1)], &[], None, [0.0, 0.0]);
        let b = g.group(&[n(2)], &[], None, [0.0, 0.0]);
        assert_eq!(g.groups[&a].name, "Group");
        assert_eq!(g.groups[&b].name, "Group 2");
    }

    #[test]
    fn a_looping_file_does_not_hang() {
        let mut g = NodeGroups::default();
        let a = g.group(&[n(1)], &[], None, [0.0, 0.0]);
        if let Some(group) = g.groups.get_mut(&a) {
            group.parent = Some(a);
        }
        assert_eq!(g.chain(Some(a)), vec![a]);
    }
}
