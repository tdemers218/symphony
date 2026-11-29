//! The reference board: pictures and notes kept beside a scene, on a
//! board of their own that never renders. Pictures are imported files in
//! `Scene::media` (copied into the project when it's saved), so a board
//! travels with its project.

use crate::id::Id;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ItemKind {
    /// An imported picture, by its key in `Scene::media`.
    Image {
        media: u64,
    },
    Note {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    pub kind: ItemKind,
    /// Centre x, centre y, width, height, in board units.
    pub rect: [f32; 4],
    /// Shown mirrored, to check a pose or a drawing the other way round.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip: bool,
}

impl Item {
    pub fn contains(&self, p: [f32; 2]) -> bool {
        let [x, y, w, h] = self.rect;
        (p[0] - x).abs() <= w / 2.0 && (p[1] - y).abs() <= h / 2.0
    }
}

/// Back to front: the last item is on top.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

impl Board {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: Id) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// The topmost item under `p`.
    pub fn top_at(&self, p: [f32; 2]) -> Option<Id> {
        self.items
            .iter()
            .rev()
            .find(|i| i.contains(p))
            .map(|i| i.id)
    }

    pub fn bring_to_front(&mut self, id: Id) {
        if let Some(i) = self.items.iter().position(|i| i.id == id) {
            let item = self.items.remove(i);
            self.items.push(item);
        }
    }

    pub fn remove(&mut self, ids: &[Id]) {
        self.items.retain(|i| !ids.contains(&i.id));
    }

    /// Left, top, right, bottom around every item.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        self.items.iter().fold(None, |b, i| {
            let [x, y, w, h] = i.rect;
            let r = [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0];
            Some(match b {
                None => r,
                Some(b) => [
                    b[0].min(r[0]),
                    b[1].min(r[1]),
                    b[2].max(r[2]),
                    b[3].max(r[3]),
                ],
            })
        })
    }

    /// Where a new item of this size goes: to the right of everything,
    /// tops lined up, so nothing already placed moves or gets covered.
    pub fn next_place(&self, size: [f32; 2]) -> [f32; 4] {
        const GAP: f32 = 24.0;
        match self.bounds() {
            None => [0.0, 0.0, size[0], size[1]],
            Some([_, top, right, _]) => [
                right + GAP + size[0] / 2.0,
                top + size[1] / 2.0,
                size[0],
                size[1],
            ],
        }
    }

    /// The media keys the board's pictures use.
    pub fn media(&self) -> impl Iterator<Item = u64> + '_ {
        self.items.iter().filter_map(|i| match i.kind {
            ItemKind::Image { media } => Some(media),
            ItemKind::Note { .. } => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u64, rect: [f32; 4]) -> Item {
        Item {
            id: Id(id),
            kind: ItemKind::Note {
                text: String::new(),
            },
            rect,
            flip: false,
        }
    }

    #[test]
    fn the_top_item_wins_and_can_be_brought_forward() {
        let mut b = Board::default();
        b.items.push(note(1, [0.0, 0.0, 100.0, 100.0]));
        b.items.push(note(2, [20.0, 0.0, 100.0, 100.0]));
        assert_eq!(b.top_at([10.0, 0.0]), Some(Id(2)));
        b.bring_to_front(Id(1));
        assert_eq!(b.top_at([10.0, 0.0]), Some(Id(1)));
        assert_eq!(b.top_at([500.0, 0.0]), None);
    }

    #[test]
    fn new_items_go_beside_the_others() {
        let mut b = Board::default();
        assert_eq!(b.next_place([100.0, 50.0]), [0.0, 0.0, 100.0, 50.0]);
        b.items.push(note(1, [0.0, 0.0, 100.0, 100.0]));
        let [x, y, ..] = b.next_place([40.0, 20.0]);
        assert_eq!([x, y], [50.0 + 24.0 + 20.0, -50.0 + 10.0]);
    }

    #[test]
    fn removing_and_bounds() {
        let mut b = Board::default();
        b.items.push(note(1, [0.0, 0.0, 10.0, 10.0]));
        b.items.push(note(2, [100.0, 0.0, 10.0, 20.0]));
        assert_eq!(b.bounds(), Some([-5.0, -10.0, 105.0, 10.0]));
        b.remove(&[Id(1)]);
        assert_eq!(b.items.len(), 1);
    }
}
