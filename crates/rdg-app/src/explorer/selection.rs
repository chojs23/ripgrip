//! Which lines of the tree are selected.

use std::collections::HashSet;

use super::tree::{Node, NodeId};

#[derive(Default)]
pub(super) struct Selection {
    /// The keys go on from here.
    last: Option<NodeId>,
    /// The other end, while a range grows.
    anchor: Option<NodeId>,
    all: HashSet<NodeId>,
}

impl Selection {
    pub fn contains(&self, id: NodeId) -> bool {
        self.all.contains(&id)
    }

    pub fn last_index(&self, nodes: &[Node]) -> Option<usize> {
        nodes.iter().position(|node| Some(node.id) == self.last)
    }

    pub fn only(&mut self, id: NodeId) {
        *self = Self { last: Some(id), anchor: Some(id), all: HashSet::from([id]) };
    }

    pub fn set(&mut self, ids: impl IntoIterator<Item = NodeId>) {
        self.all = ids.into_iter().collect();
        self.last = self.all.iter().next().copied();
        self.anchor = self.last;
    }

    /// Adds a line, or takes it away. One always stays, as the keys need a place to start from.
    pub fn toggle(&mut self, id: NodeId) {
        if self.all.len() > 1 && self.all.remove(&id) {
            self.last = self.last.filter(|last| *last != id).or_else(|| self.all.iter().next().copied());
        } else {
            self.all.insert(id);
            self.last = Some(id);
        }
        self.anchor = self.last;
    }

    /// Selects everything from where the range has started.
    pub fn extend_to(&mut self, index: usize, nodes: &[Node]) {
        let start = nodes.iter().position(|node| Some(node.id) == self.anchor).unwrap_or(index);
        self.anchor = Some(nodes[start].id);
        self.last = Some(nodes[index].id);
        self.all = nodes[start.min(index)..=start.max(index)].iter().map(|node| node.id).collect();
    }

    /// The selected line, and those that are next to it in the same folder.
    pub fn neighbours(&mut self, nodes: &[Node]) {
        let Some(index) = self.last_index(nodes) else { return };
        let depth = nodes[index].depth;
        let above = nodes[..index].iter().rev().take_while(|node| node.depth >= depth);
        let below = nodes[index..].iter().take_while(|node| node.depth >= depth);
        self.all = above.chain(below).filter(|node| node.depth == depth).map(|node| node.id).collect();
    }
}
