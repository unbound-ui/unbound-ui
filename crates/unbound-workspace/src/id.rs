//! 工作区强类型身份标识与确定性 ID 生成器。
//!
//! 四类标识（`NodeId`、`SlotId`、`ContentId`、`WindowId`）通过独立的 Newtype 包装，
//! 在编译期彻底杜绝不同语义 ID 之间的混用。

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::tree::{LayoutNode, MAX_LAYOUT_TREE_DEPTH, TabSlotKind};

/// 布局树节点唯一标识（对应 `TabGroupNode` 或 `SplitNode`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeId(pub u64);

impl NodeId {
    /// 从原始 `u64` 构造节点标识。
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 获取底层 `u64` 原始值。
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node-{}", self.0)
    }
}

/// 标签槽位唯一标识（对应 `TabSlot`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SlotId(pub u64);

impl SlotId {
    /// 从原始 `u64` 构造槽位标识。
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 获取底层 `u64` 原始值。
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for SlotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "slot-{}", self.0)
    }
}

/// 业务内容唯一标识（同窗移动时保持稳定，避免内容视图重建）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContentId(pub u64);

impl ContentId {
    /// 从原始 `u64` 构造内容标识。
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 获取底层 `u64` 原始值。
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ContentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "content-{}", self.0)
    }
}

/// 顶层窗口唯一标识（用于区分主窗、副窗及跨窗迁移来源与目标）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WindowId(pub u64);

impl WindowId {
    /// 从原始 `u64` 构造窗口标识。
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 获取底层 `u64` 原始值。
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for WindowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "window-{}", self.0)
    }
}

/// 标签色彩组唯一标识（对应 `TabColorGroup`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ColorGroupId(pub u64);

impl ColorGroupId {
    /// 从原始 `u64` 构造标签色彩组标识。
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 获取底层 `u64` 原始值。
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

/// 单调递增的工作区局部 ID 分配器。
///
/// 随事务一起克隆与提交：若事务回滚，未提交的 ID 分配会同步撤销，避免产生无意义空洞。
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
    /// 创建从 1 开始计数的分配器。
    pub const fn new() -> Self {
        Self {
            next_node: 1,
            next_slot: 1,
            next_color_group: 1,
        }
    }

    /// 分配下一个 `NodeId`。
    pub fn next_node_id(&mut self) -> NodeId {
        let id = NodeId(self.next_node);
        self.next_node = self.next_node.saturating_add(1);
        id
    }

    /// 分配下一个 `SlotId`。
    pub fn next_slot_id(&mut self) -> SlotId {
        let id = SlotId(self.next_slot);
        self.next_slot = self.next_slot.saturating_add(1);
        id
    }

    /// 分配下一个 `ColorGroupId`。
    pub fn next_color_group_id(&mut self) -> ColorGroupId {
        let id = ColorGroupId(self.next_color_group);
        self.next_color_group = self.next_color_group.saturating_add(1);
        id
    }

    /// 推进 `NodeId` 水位线，确保后续分配不会与指定 `id` 冲突。
    pub fn observe_node_id(&mut self, id: NodeId) {
        if id.0 >= self.next_node {
            self.next_node = id.0.saturating_add(1);
        }
    }

    /// 推进 `SlotId` 水位线，确保后续分配不会与指定 `id` 冲突。
    pub fn observe_slot_id(&mut self, id: SlotId) {
        if id.0 >= self.next_slot {
            self.next_slot = id.0.saturating_add(1);
        }
    }

    /// 推进 `ColorGroupId` 水位线，确保后续分配不会与指定 `id` 冲突。
    pub fn observe_color_group_id(&mut self, id: ColorGroupId) {
        if id.0 >= self.next_color_group {
            self.next_color_group = id.0.saturating_add(1);
        }
    }

    /// 根据现有布局树推进水位线，确保后续分配的 ID 不会与外部导入或反序列化树冲突。
    pub fn sync_from_tree(&mut self, root: &LayoutNode) {
        self.observe_node(root, 0);
    }

    /// 递归扫描节点、槽位与标签色彩组以更新内部水位线（受 `MAX_LAYOUT_TREE_DEPTH` 保护防栈溢出）。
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
