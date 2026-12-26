use std::fmt;

use serde::{Deserialize, Serialize};

use crate::tree::{LayoutNode, MAX_LAYOUT_TREE_DEPTH, TabSlotKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeId(pub u64);

impl NodeId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node-{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SlotId(pub u64);

impl SlotId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for SlotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "slot-{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContentId(pub u64);

impl ContentId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ContentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "content-{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WindowId(pub u64);

impl WindowId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for WindowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "window-{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ColorGroupId(pub u64);

impl ColorGroupId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ColorGroupId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "color-group-{}", self.0)
    }
}

const fn default_next_id() -> u64 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdGenerator {
    next_node: u64,
    next_slot: u64,
    #[serde(default = "default_next_id")]
    next_color_group: u64,
}

impl Default for IdGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl IdGenerator {
    pub const fn new() -> Self {
        Self {
            next_node: 1,
            next_slot: 1,
            next_color_group: 1,
        }
    }

    pub fn next_node_id(&mut self) -> NodeId {
        let id = NodeId(self.next_node);
        self.next_node = self.next_node.saturating_add(1);
        id
    }

    pub fn next_slot_id(&mut self) -> SlotId {
        let id = SlotId(self.next_slot);
        self.next_slot = self.next_slot.saturating_add(1);
        id
    }

    pub fn next_color_group_id(&mut self) -> ColorGroupId {
        let id = ColorGroupId(self.next_color_group);
        self.next_color_group = self.next_color_group.saturating_add(1);
        id
    }

    pub fn observe_node_id(&mut self, id: NodeId) {
        if id.0 >= self.next_node {
            self.next_node = id.0.saturating_add(1);
        }
    }

    pub fn observe_slot_id(&mut self, id: SlotId) {
        if id.0 >= self.next_slot {
            self.next_slot = id.0.saturating_add(1);
        }
    }

    pub fn observe_color_group_id(&mut self, id: ColorGroupId) {
        if id.0 >= self.next_color_group {
            self.next_color_group = id.0.saturating_add(1);
        }
    }

    pub fn sync_from_tree(&mut self, root: &LayoutNode) {
        self.observe_node(root, 0);
    }

    fn observe_node(&mut self, node: &LayoutNode, depth: usize) {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return;
        }
        match node {
            LayoutNode::TabGroup(group) => {
                if group.id.0 >= self.next_node {
                    self.next_node = group.id.0.saturating_add(1);
                }
                for color_group in &group.color_groups {
                    if color_group.id.0 >= self.next_color_group {
                        self.next_color_group = color_group.id.0.saturating_add(1);
                    }
                }
                for slot in &group.slots {
                    if slot.id.0 >= self.next_slot {
                        self.next_slot = slot.id.0.saturating_add(1);
                    }
                    if let Some(cg_id) = slot.color_group_id {
                        if cg_id.0 >= self.next_color_group {
                            self.next_color_group = cg_id.0.saturating_add(1);
                        }
                    }
                    if let TabSlotKind::Nested(sub) = &slot.kind {
                        self.observe_node(sub, depth + 1);
                    }
                }
            }
            LayoutNode::Split(split) => {
                if split.id.0 >= self.next_node {
                    self.next_node = split.id.0.saturating_add(1);
                }
                for child in &split.children {
                    self.observe_node(child, depth + 1);
                }
            }
        }
    }
}
