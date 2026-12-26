#![forbid(unsafe_op_in_unsafe_fn)]

use core::panic::Location;
use unbound_math::{Rect, Vec2};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct SourceLoc {
    pub file: &'static str,
    pub line: u32,
    pub column: u32,
}

impl SourceLoc {
    #[must_use]
    #[track_caller]
    pub fn caller() -> Self {
        Self::from_location(Location::caller())
    }

    #[must_use]
    pub fn from_location(location: &'static Location<'static>) -> Self {
        Self {
            file: location.file(),
            line: location.line(),
            column: location.column(),
        }
    }
}

impl core::fmt::Display for SourceLoc {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.column)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Container,
    Text { ink: Rect, ellipsis: bool },
    Interactive { min_size: Vec2, occluded: bool },
    Portal,
}

impl NodeKind {
    pub const DEFAULT_MIN_SIZE: Vec2 = Vec2 { x: 24.0, y: 24.0 };

    #[must_use]
    pub fn is_interactive(&self) -> bool {
        matches!(self, Self::Interactive { .. })
    }

    #[must_use]
    pub fn is_text(&self) -> bool {
        matches!(self, Self::Text { .. })
    }

    #[must_use]
    pub fn is_portal(&self) -> bool {
        matches!(self, Self::Portal)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TextColors {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeSnapshot {
    pub id: u64,
    pub parent: Option<u64>,
    pub children: Vec<u64>,
    pub loc: SourceLoc,
    pub path: String,
    pub rect: Rect,
    pub clip: Option<Rect>,
    pub kind: NodeKind,
    pub overlays_siblings: bool,
    pub scrollable: bool,
    pub text_colors: Option<TextColors>,
}

impl NodeSnapshot {
    #[must_use]
    pub fn visible_rect(&self) -> Rect {
        match self.clip {
            Some(clip) => self.rect.intersect(&clip),
            None => self.rect,
        }
    }

    #[must_use]
    pub fn in_scroll_container(&self) -> bool {
        self.scrollable
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub viewport: Rect,
    pub nodes: Vec<NodeSnapshot>,
    index: Vec<usize>,
    sparse: Option<Vec<(u64, usize)>>,
}

impl Frame {
    #[must_use]
    pub fn new(viewport: Rect) -> Self {
        Self {
            viewport,
            nodes: Vec::new(),
            index: Vec::new(),
            sparse: None,
        }
    }

    #[must_use]
    pub fn from_nodes(viewport: Rect, nodes: Vec<NodeSnapshot>) -> Self {
        let mut frame = Self {
            viewport,
            nodes,
            index: Vec::new(),
            sparse: None,
        };
        frame.rebuild_index();
        frame
    }

    fn rebuild_index(&mut self) {
        self.index = Vec::new();
        self.sparse = None;
        let count = self.nodes.len();
        if count == 0 {
            return;
        }
        let mut index = vec![usize::MAX; count];
        let mut dense = true;
        for (position, node) in self.nodes.iter().enumerate() {
            let Some(slot) = usize::try_from(node.id)
                .ok()
                .and_then(|id| id.checked_sub(1))
            else {
                dense = false;
                break;
            };
            if slot >= count || index[slot] != usize::MAX {
                dense = false;
                break;
            }
            index[slot] = position;
        }
        if dense {
            self.index = index;
        } else {
            let sorted = self.sorted_positions();
            self.sparse = Some(sorted);
        }
    }

    fn sorted_positions(&self) -> Vec<(u64, usize)> {
        let mut sorted: Vec<(u64, usize)> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(position, node)| (node.id, position))
            .collect();
        sorted.sort_unstable_by_key(|(id, _)| *id);
        sorted
    }

    fn position_of(&self, id: u64) -> Option<usize> {
        if let Some(sparse) = &self.sparse {
            return sparse
                .binary_search_by_key(&id, |(node_id, _)| *node_id)
                .ok()
                .map(|at| sparse[at].1);
        }
        let slot = usize::try_from(id).ok()?.checked_sub(1)?;
        let position = *self.index.get(slot)?;
        if position == usize::MAX || position >= self.nodes.len() {
            None
        } else {
            Some(position)
        }
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<&NodeSnapshot> {
        self.position_of(id).map(|position| &self.nodes[position])
    }

    #[must_use]
    pub fn chain(&self, id: u64) -> Vec<u64> {
        let mut chain = Vec::new();
        let mut seen: Option<std::collections::HashSet<u64>> = None;
        let mut current = Some(id);
        let limit = self.nodes.len();
        while let Some(node) = current {
            if chain.len() >= limit {
                break;
            }
            if let Some(set) = seen.as_mut() {
                if !set.insert(node) {
                    break;
                }
            } else if chain.contains(&node) {
                break;
            } else if chain.len() == 32 {
                let mut set = std::collections::HashSet::with_capacity(64);
                set.extend(chain.iter().copied());
                set.insert(node);
                seen = Some(set);
            }
            chain.push(node);
            current = self.get(node).and_then(|n| n.parent);
        }
        chain.reverse();
        chain
    }
}

#[derive(Debug)]
pub struct FrameBuilder {
    frame: Frame,
    stack: Vec<(u64, bool)>,
    next_id: u64,
    scroll_depth: u32,
}

impl FrameBuilder {
    #[must_use]
    pub fn new(viewport: Rect) -> Self {
        Self {
            frame: Frame::new(viewport),
            stack: Vec::new(),
            next_id: 1,
            scroll_depth: 0,
        }
    }

    #[track_caller]
    pub fn open(&mut self, kind: NodeKind, rect: Rect, label: &str) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let parent = self.stack.last().map(|(id, _)| *id);
        let (path, clip) = match parent.and_then(|p| self.frame.get(p)) {
            Some(parent_node) => {
                let path = if label.is_empty() {
                    parent_node.path.clone()
                } else {
                    let mut path = String::with_capacity(parent_node.path.len() + 1 + label.len());
                    path.push_str(&parent_node.path);
                    path.push('/');
                    path.push_str(label);
                    path
                };
                (path, parent_node.clip)
            }
            None => (label.to_owned(), None),
        };
        if let Some(parent_id) = parent {
            if let Some(node) = self.frame.get_mut(parent_id) {
                node.children.push(id);
            }
        }
        let scrollable = self.scroll_depth > 0;
        let position = self.frame.nodes.len();
        let slot = usize::try_from(id).ok().and_then(|v| v.checked_sub(1));
        if slot == Some(self.frame.index.len()) {
            self.frame.index.push(position);
        } else if let Some(slot) = slot {
            if slot >= self.frame.index.len() {
                self.frame.index.resize(slot + 1, usize::MAX);
            }
            self.frame.index[slot] = position;
        }
        self.frame.nodes.push(NodeSnapshot {
            id,
            parent,
            children: Vec::new(),
            loc: SourceLoc::caller(),
            path,
            rect,
            clip,
            kind,
            overlays_siblings: false,
            scrollable,
            text_colors: None,
        });
        self.stack.push((id, false));
        id
    }

    pub fn close(&mut self) {
        if let Some((_, guard)) = self.stack.pop() {
            if guard {
                self.scroll_depth = self.scroll_depth.saturating_sub(1);
            }
        }
    }

    pub fn set_overlays_siblings(&mut self, value: bool) {
        if let Some((id, _)) = self.stack.last().copied() {
            if let Some(node) = self.frame.get_mut(id) {
                node.overlays_siblings = value;
            }
        }
    }

    pub fn set_scrollable(&mut self, value: bool) {
        if let Some(entry) = self.stack.last_mut() {
            if value && !entry.1 {
                entry.1 = true;
                self.scroll_depth = self.scroll_depth.saturating_add(1);
                if let Some(node) = self.frame.get_mut(entry.0) {
                    node.scrollable = true;
                }
            } else if !value && entry.1 {
                entry.1 = false;
                self.scroll_depth = self.scroll_depth.saturating_sub(1);
                let still_scrollable = self.scroll_depth > 0;
                if let Some(node) = self.frame.get_mut(entry.0) {
                    node.scrollable = still_scrollable;
                }
            }
        }
    }

    pub fn set_clip(&mut self, rect: Rect) {
        if let Some(id) = self.stack.last().map(|(id, _)| *id) {
            let inherited = self.frame.get(id).and_then(|n| n.clip);
            let clip = match inherited {
                Some(existing) => existing.intersect(&rect),
                None => rect,
            };
            if let Some(node) = self.frame.get_mut(id) {
                node.clip = Some(clip);
            }
        }
    }

    pub fn set_text_colors(&mut self, foreground: [u8; 3], background: [u8; 3]) {
        if let Some((id, _)) = self.stack.last().copied() {
            if let Some(node) = self.frame.get_mut(id) {
                if node.kind.is_text() {
                    node.text_colors = Some(TextColors {
                        foreground,
                        background,
                    });
                }
            }
        }
    }

    #[must_use]
    pub fn current(&self) -> Option<u64> {
        self.stack.last().map(|(id, _)| *id)
    }

    #[must_use]
    pub fn build(self) -> Frame {
        self.frame
    }
}

impl Frame {
    fn get_mut(&mut self, id: u64) -> Option<&mut NodeSnapshot> {
        let position = self.position_of(id)?;
        self.nodes.get_mut(position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn the_builder_nests_and_names_nodes() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 800.0, 600.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 800.0, 600.0), "Root");
        b.open(NodeKind::Container, rect(0.0, 0.0, 400.0, 40.0), "Toolbar");
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect(10.0, 5.0, 80.0, 30.0),
            "Button \"Save\"",
        );
        b.close();
        b.close();
        b.close();
        let frame = b.build();
        assert_eq!(frame.nodes.len(), 3);
        assert_eq!(frame.nodes[2].path, "Root/Toolbar/Button \"Save\"");
        assert_eq!(frame.chain(3), vec![1, 2, 3]);
        assert_eq!(frame.nodes[0].children, vec![2]);
    }

    #[test]
    fn every_push_records_the_calling_line() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Root");
        let frame = b.build();
        assert!(frame.nodes[0].loc.file.ends_with("frame.rs"));
        assert!(frame.nodes[0].loc.line > 0);
        assert!(frame.nodes[0].loc.column > 0);
    }

    #[test]
    fn clips_are_inherited_and_intersected() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Root");
        b.set_clip(rect(0.0, 0.0, 50.0, 50.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Inner");
        b.set_clip(rect(25.0, 25.0, 100.0, 100.0));
        let id = b.current().unwrap();
        b.close();
        b.close();
        let frame = b.build();
        let inner = frame.get(id).unwrap();
        assert_eq!(inner.clip, Some(rect(25.0, 25.0, 25.0, 25.0)));
    }

    #[test]
    fn the_visible_rect_is_the_clipped_rect() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Root");
        b.set_clip(rect(0.0, 0.0, 30.0, 30.0));
        let id = b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Big");
        b.close();
        b.close();
        let frame = b.build();
        let node = frame.get(id).unwrap();
        assert_eq!(node.visible_rect(), rect(0.0, 0.0, 30.0, 30.0));
    }

    #[test]
    fn a_node_with_id_zero_is_still_addressable() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Root");
        b.close();
        let built = b.build();
        let mut nodes = built.nodes;
        nodes[0].id = 0;
        let frame = Frame::from_nodes(built.viewport, nodes);
        assert!(
            frame.get(0).is_some(),
            "a node with id 0 must still be found"
        );
    }

    #[test]
    fn an_absurd_id_does_not_demand_an_absurd_allocation() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Root");
        b.close();
        let built = b.build();
        let mut nodes = built.nodes;
        nodes[0].id = u64::MAX;
        let frame = Frame::from_nodes(built.viewport, nodes);
        assert!(frame.get(u64::MAX).is_some());
    }

    #[test]
    fn duplicate_ids_do_not_alias_and_do_not_panic() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Root");
        b.close();
        let built = b.build();
        let mut nodes = built.nodes;
        nodes[0].id = 1;
        let frame = Frame::from_nodes(built.viewport, nodes);
        assert!(frame.get(1).is_some());
    }

    #[test]
    fn a_builder_frame_uses_the_dense_index() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Root");
        let id = b.open(NodeKind::Container, rect(0.0, 0.0, 10.0, 10.0), "Child");
        b.close();
        b.close();
        let frame = b.build();
        assert!(frame.sparse.is_none(), "a builder frame must stay dense");
        assert!(frame.get(id).is_some());
    }

    #[test]
    fn cyclic_parent_links_terminate_in_chain() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "A");
        b.open(NodeKind::Container, rect(0.0, 0.0, 50.0, 50.0), "B");
        b.close();
        b.close();
        let mut nodes = b.build().nodes;
        nodes[0].parent = Some(2);
        nodes[1].parent = Some(1);
        let frame = Frame::from_nodes(rect(0.0, 0.0, 100.0, 100.0), nodes);
        assert_eq!(frame.chain(2), vec![1, 2]);
        assert_eq!(frame.chain(1), vec![2, 1]);
    }

    #[test]
    fn deep_chain_and_scrollable_toggle_behave_accurately() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 100.0, 100.0));
        let mut last = 0;
        for _ in 0..48 {
            last = b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "N");
        }
        b.set_scrollable(true);
        b.set_scrollable(false);
        let child = b.open(NodeKind::Container, rect(0.0, 0.0, 50.0, 50.0), "Leaf");
        for _ in 0..49 {
            b.close();
        }
        let frame = b.build();
        assert!(!frame.get(last).unwrap().scrollable);
        assert!(!frame.get(child).unwrap().scrollable);
        let chain = frame.chain(child);
        assert_eq!(chain.len(), 49);
        assert_eq!(*chain.last().unwrap(), child);
    }
}
