//! N 路工作区布局树模型、自底向上归一化（Normalize）与全局不变量校验（Validate）。

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::WorkspaceError;
use crate::id::{ColorGroupId, ContentId, IdGenerator, NodeId, SlotId};
use crate::policy::WorkspacePolicy;

/// 权重归一化总和校验容差。
pub const WEIGHT_SUM_EPSILON: f64 = 1e-6;

/// 布局树允许的最大结构递归深度（含 `Split` 与 `Nested` 叠加），防止畸形输入触发栈溢出。
pub const MAX_LAYOUT_TREE_DEPTH: usize = 64;

/// 分屏方向（主轴排布方向）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitOrientation {
    /// 水平排布（子节点从左到右排列）。
    Horizontal,
    /// 垂直排布（子节点从上到下排列）。
    Vertical,
}

/// 四方向枚举（用于焦点切换、四方向分屏与移至相邻窗格）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitDirection {
    /// 向左。
    Left,
    /// 向右。
    Right,
    /// 向上。
    Up,
    /// 向下。
    Down,
}

impl SplitDirection {
    /// 获取该方向对应的分屏主轴方向。
    pub const fn orientation(self) -> SplitOrientation {
        match self {
            Self::Left | Self::Right => SplitOrientation::Horizontal,
            Self::Up | Self::Down => SplitOrientation::Vertical,
        }
    }

    /// 判断新子节点是否应插入到目标节点之前（左或上）。
    pub const fn inserts_before(self) -> bool {
        matches!(self, Self::Left | Self::Up)
    }
}

/// 归一化后的二维矩形（坐标系为 `[0.0, 1.0] x [0.0, 1.0]`），用于空间焦点导航计算。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizedRect {
    /// 左上角 X 坐标。
    pub x: f64,
    /// 左上角 Y 坐标。
    pub y: f64,
    /// 宽度。
    pub w: f64,
    /// 高度。
    pub h: f64,
}

impl NormalizedRect {
    /// 返回矩形中心 X 坐标。
    pub fn center_x(self) -> f64 {
        self.x + self.w * 0.5
    }

    /// 返回矩形中心 Y 坐标。
    pub fn center_y(self) -> f64 {
        self.y + self.h * 0.5
    }
}

/// 标签槽位承载的内容形态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TabSlotKind {
    /// 普通业务页面（以 `ContentId` 保持同窗零重建）。
    Page(ContentId),
    /// 嵌套工作台子树（可包含独立的多标签与分屏拓扑）。
    Nested(Box<LayoutNode>),
}

/// 标签色彩组使用的 Fluent 2 语义色盘（支持浅色/深色主题自适应与自定义 RGBA 扩展）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TabGroupColor {
    /// 强调蓝（默认）。
    #[default]
    Blue,
    /// 青色。
    Teal,
    /// 绿色。
    Green,
    /// 琥珀黄。
    Yellow,
    /// 橙色。
    Orange,
    /// 红色。
    Red,
    /// 紫色。
    Purple,
    /// 粉红色。
    Pink,
    /// 中性灰。
    Gray,
    /// 宿主或用户自定义的 RGBA 颜色。
    Custom([u8; 4]),
}

impl TabGroupColor {
    /// 返回全部内置语义色盘预设（按 Edge / Fluent 2 视觉顺序排列）。
    pub const fn presets() -> [Self; 9] {
        [
            Self::Blue,
            Self::Teal,
            Self::Green,
            Self::Yellow,
            Self::Orange,
            Self::Red,
            Self::Purple,
            Self::Pink,
            Self::Gray,
        ]
    }

    /// 根据当前主题明暗模式返回对应的 RGBA 颜色值。
    pub const fn rgba(self, dark_mode: bool) -> [u8; 4] {
        match (self, dark_mode) {
            (Self::Blue, false) => [0x00, 0x67, 0xC0, 0xFF],
            (Self::Blue, true) => [0x60, 0xCD, 0xFF, 0xFF],
            (Self::Teal, false) => [0x03, 0x83, 0x87, 0xFF],
            (Self::Teal, true) => [0x4C, 0xC2, 0xC6, 0xFF],
            (Self::Green, false) => [0x0F, 0x7B, 0x0F, 0xFF],
            (Self::Green, true) => [0x6C, 0xCB, 0x5F, 0xFF],
            (Self::Yellow, false) => [0x9D, 0x5D, 0x00, 0xFF],
            (Self::Yellow, true) => [0xFC, 0xE1, 0x00, 0xFF],
            (Self::Orange, false) => [0xCA, 0x50, 0x10, 0xFF],
            (Self::Orange, true) => [0xF7, 0x8A, 0x4E, 0xFF],
            (Self::Red, false) => [0xC4, 0x2B, 0x1C, 0xFF],
            (Self::Red, true) => [0xFF, 0x99, 0xA4, 0xFF],
            (Self::Purple, false) => [0x87, 0x64, 0xB8, 0xFF],
            (Self::Purple, true) => [0xC2, 0x9F, 0xF0, 0xFF],
            (Self::Pink, false) => [0xC2, 0x39, 0xB3, 0xFF],
            (Self::Pink, true) => [0xF2, 0x86, 0xE2, 0xFF],
            (Self::Gray, false) => [0x5D, 0x5A, 0x58, 0xFF],
            (Self::Gray, true) => [0xA1, 0x9F, 0x9D, 0xFF],
            (Self::Custom(rgba), _) => rgba,
        }
    }
}

/// 同一标签栏内的轻量彩色可折叠分组（ADR-0070），与重型 `Nested` 嵌套工作台严格正交。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabColorGroup {
    /// 色彩组唯一标识。
    pub id: ColorGroupId,
    /// 分组展示标题（可为空，空时以纯色圆点胶囊展示）。
    pub title: String,
    /// 分组语义色盘或自定义颜色。
    pub color: TabGroupColor,
    /// 是否处于折叠态（允许折叠包含当前激活标签的色彩组）。
    #[serde(default)]
    pub collapsed: bool,
}

impl TabColorGroup {
    /// 创建一个展开态的标签色彩组。
    pub fn new(id: ColorGroupId, title: impl Into<String>, color: TabGroupColor) -> Self {
        Self {
            id,
            title: title.into(),
            color,
            collapsed: false,
        }
    }
}

/// 单个标签槽位。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabSlot {
    /// 槽位唯一标识。
    pub id: SlotId,
    /// 是否固定在标签栏最左侧固定区。
    pub pinned: bool,
    /// 用户自定义标题（存在时阻止嵌套工作台自动拆包）。
    pub custom_title: Option<String>,
    /// 可选所属标签色彩组标识（仅非固定槽位允许归属色彩组）。
    #[serde(default)]
    pub color_group_id: Option<ColorGroupId>,
    /// 槽位承载的实际内容或嵌套子树。
    pub kind: TabSlotKind,
}

impl TabSlot {
    /// 构造一个未固定、无自定义标题的普通页面槽位。
    pub const fn page(id: SlotId, content_id: ContentId) -> Self {
        Self {
            id,
            pinned: false,
            custom_title: None,
            color_group_id: None,
            kind: TabSlotKind::Page(content_id),
        }
    }

    /// 构造一个已固定的普通页面槽位。
    pub const fn pinned_page(id: SlotId, content_id: ContentId) -> Self {
        Self {
            id,
            pinned: true,
            custom_title: None,
            color_group_id: None,
            kind: TabSlotKind::Page(content_id),
        }
    }

    /// 构造一个嵌套工作台槽位。
    pub fn nested(id: SlotId, root: LayoutNode, custom_title: Option<String>) -> Self {
        Self {
            id,
            pinned: false,
            custom_title,
            color_group_id: None,
            kind: TabSlotKind::Nested(Box::new(root)),
        }
    }

    /// 递归收集该槽位内部包含的全部 `ContentId`。
    pub fn collect_content_ids(&self, out: &mut Vec<ContentId>) {
        self.collect_content_ids_inner(out, 0);
    }

    fn collect_content_ids_inner(&self, out: &mut Vec<ContentId>, depth: usize) {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return;
        }
        match &self.kind {
            TabSlotKind::Page(cid) => out.push(*cid),
            TabSlotKind::Nested(sub) => sub.collect_content_ids_inner(out, depth + 1),
        }
    }

    /// 递归将槽位中匹配的逻辑 `ContentId` 替换为新标识（供实时 `Ctrl` 复制提交后回填业务克隆 ID）。
    pub fn replace_content_id(&mut self, from: ContentId, to: ContentId) -> bool {
        self.replace_content_id_inner(from, to, 0)
    }

    fn replace_content_id_inner(&mut self, from: ContentId, to: ContentId, depth: usize) -> bool {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return false;
        }
        match &mut self.kind {
            TabSlotKind::Page(cid) => {
                if *cid == from {
                    *cid = to;
                    true
                } else {
                    false
                }
            }
            TabSlotKind::Nested(sub) => sub.replace_content_id_inner(from, to, depth + 1),
        }
    }

    /// 递归收集并返回该槽位内部包含的全部叶子 `ContentId` 列表。
    #[must_use]
    pub fn leaf_content_ids(&self) -> Vec<ContentId> {
        let mut out = Vec::new();
        self.collect_content_ids(&mut out);
        out
    }

    /// 判断该槽位内部包含的全部叶子页面是否均为全局单例。
    ///
    /// - 普通 `Page` 槽位直接以 `is_singleton(cid)` 判定；
    /// - `Nested` 嵌套工作台递归展开全部叶子 `ContentId`，非空且全部为单例时返回 `true`。
    pub fn is_all_singletons(&self, is_singleton: impl Fn(ContentId) -> bool) -> bool {
        let mut found_any = false;
        self.all_singletons_inner(&is_singleton, &mut found_any, 0) && found_any
    }

    fn all_singletons_inner(
        &self,
        is_singleton: &impl Fn(ContentId) -> bool,
        found_any: &mut bool,
        depth: usize,
    ) -> bool {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return false;
        }
        match &self.kind {
            TabSlotKind::Page(cid) => {
                *found_any = true;
                is_singleton(*cid)
            }
            TabSlotKind::Nested(sub) => {
                sub.all_singletons_inner(is_singleton, found_any, depth + 1)
            }
        }
    }
}

/// 标签组叶子节点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabGroupNode {
    /// 标签组节点标识。
    pub id: NodeId,
    /// 槽位列表（不变量：全部 `pinned == true` 的槽位严格位于最左侧，同色彩组槽位连续排布）。
    pub slots: Vec<TabSlot>,
    /// 当前激活槽位（非空组必须指向组内某个有效槽位）。
    pub active_slot: Option<SlotId>,
    /// 本标签栏内声明的轻量标签色彩组元数据列表。
    #[serde(default)]
    pub color_groups: Vec<TabColorGroup>,
}

impl TabGroupNode {
    /// 创建标签组，自动维护固定标签分区并默认激活首项。
    pub fn new(id: NodeId, mut slots: Vec<TabSlot>) -> Self {
        partition_pinned_slots(&mut slots);
        let active_slot = slots.first().map(|s| s.id);
        Self {
            id,
            slots,
            active_slot,
            color_groups: Vec::new(),
        }
    }

    /// 按 `ColorGroupId` 查找标签色彩组不可变引用。
    pub fn find_color_group(&self, color_group_id: ColorGroupId) -> Option<&TabColorGroup> {
        self.color_groups.iter().find(|cg| cg.id == color_group_id)
    }

    /// 按 `ColorGroupId` 查找标签色彩组可变引用。
    pub fn find_color_group_mut(
        &mut self,
        color_group_id: ColorGroupId,
    ) -> Option<&mut TabColorGroup> {
        self.color_groups
            .iter_mut()
            .find(|cg| cg.id == color_group_id)
    }

    /// 收集归属指定标签色彩组的全部槽位标识（保持标签栏顺序）。
    pub fn color_group_slot_ids(&self, color_group_id: ColorGroupId) -> Vec<SlotId> {
        self.slots
            .iter()
            .filter(|slot| slot.color_group_id == Some(color_group_id))
            .map(|slot| slot.id)
            .collect()
    }

    /// 返回当前组内固定标签数量（即普通区的起始索引）。
    pub fn pinned_count(&self) -> usize {
        self.slots.iter().take_while(|s| s.pinned).count()
    }

    /// 查找指定槽位在组内的索引。
    pub fn slot_index(&self, slot_id: SlotId) -> Option<usize> {
        self.slots.iter().position(|s| s.id == slot_id)
    }

    /// 返回当前激活槽位在组内的索引。
    pub fn active_index(&self) -> Option<usize> {
        let active = self.active_slot?;
        self.slot_index(active)
    }

    /// 按 `SlotId` 获取不可变引用。
    pub fn find_slot(&self, slot_id: SlotId) -> Option<&TabSlot> {
        self.slots.iter().find(|s| s.id == slot_id)
    }

    /// 按 `SlotId` 获取可变引用。
    pub fn find_slot_mut(&mut self, slot_id: SlotId) -> Option<&mut TabSlot> {
        self.slots.iter_mut().find(|s| s.id == slot_id)
    }

    /// 判断标签组是否为空。
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// 稳定重排槽位，使所有固定标签保持相对顺序并严格置于普通标签左侧。
    pub fn enforce_pinned_partition(&mut self) {
        partition_pinned_slots(&mut self.slots);
    }
}

/// 稳定分区：将所有 `pinned == true` 的槽位移至最左侧，保持各自原有相对顺序。
fn partition_pinned_slots(slots: &mut Vec<TabSlot>) {
    let mut seen_unpinned = false;
    let mut needs_reorder = false;
    let mut pinned_count = 0usize;
    for slot in slots.iter_mut() {
        if slot.pinned {
            // 固定标签严格不属于任何标签色彩组。
            slot.color_group_id = None;
            pinned_count += 1;
            if seen_unpinned {
                needs_reorder = true;
            }
        } else {
            seen_unpinned = true;
        }
    }
    if !needs_reorder {
        return;
    }
    let regular_count = slots.len().saturating_sub(pinned_count);
    let mut pinned = Vec::with_capacity(pinned_count);
    let mut regular = Vec::with_capacity(regular_count);
    for slot in slots.drain(..) {
        if slot.pinned {
            pinned.push(slot);
        } else {
            regular.push(slot);
        }
    }
    slots.extend(pinned);
    slots.extend(regular);
}

/// 判断槽位列表中的色彩组是否已经全部构成连续块（无任何色彩组被拆散）。
fn are_color_group_blocks_contiguous(slots: &[TabSlot]) -> bool {
    let mut closed = HashSet::new();
    let mut current: Option<ColorGroupId> = None;
    for slot in slots {
        let cg = slot.color_group_id;
        if cg != current {
            if let Some(prev) = current {
                closed.insert(prev);
            }
            if let Some(next) = cg {
                if closed.contains(&next) {
                    return false;
                }
            }
            current = cg;
        }
    }
    true
}

/// 稳定紧缩同一标签色彩组的槽位，确保每个色彩组在标签栏内构成唯一连续块。
///
/// 首次出现某色彩组时，将该组内所有剩余成员按原相对顺序紧随其后收拢；
/// 未归属任何色彩组的槽位保持原有相对位置。
fn compact_color_group_blocks(slots: &mut Vec<TabSlot>) {
    if slots.len() <= 1 || !slots.iter().any(|s| s.color_group_id.is_some()) {
        return;
    }
    if are_color_group_blocks_contiguous(slots) {
        return;
    }

    let mut owned: Vec<Option<TabSlot>> = slots.drain(..).map(Some).collect();
    let mut emitted_groups = HashSet::new();
    let len = owned.len();

    for idx in 0..len {
        let Some(slot) = owned[idx].take() else {
            continue;
        };
        let cg = slot.color_group_id;
        slots.push(slot);
        if let Some(cg_id) = cg {
            if emitted_groups.insert(cg_id) {
                for other in &mut owned[(idx + 1)..] {
                    if other
                        .as_ref()
                        .is_some_and(|s| s.color_group_id == Some(cg_id))
                    {
                        if let Some(taken_slot) = other.take() {
                            slots.push(taken_slot);
                        }
                    }
                }
            }
        }
    }
}

/// N 路分屏容器节点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitNode {
    /// 分屏节点标识。
    pub id: NodeId,
    /// 子节点排布方向。
    pub orientation: SplitOrientation,
    /// 子节点列表（归一化后长度必然 `>= 2`）。
    pub children: Vec<LayoutNode>,
    /// 各子节点所占权重（与 `children` 等长，各项为正且总和为 `1.0`）。
    pub weights: Vec<f64>,
}

impl SplitNode {
    /// 使用等分权重构造分屏节点。
    pub fn new_equal(id: NodeId, orientation: SplitOrientation, children: Vec<LayoutNode>) -> Self {
        let count = children.len();
        let weights = if count == 0 {
            Vec::new()
        } else {
            vec![1.0 / (count as f64); count]
        };
        Self {
            id,
            orientation,
            children,
            weights,
        }
    }

    /// 将 `weights` 归一化为长度等于 `children.len()` 且总和为 `1.0` 的正数向量。
    pub fn normalize_weights(&mut self) {
        normalize_weight_vec(&mut self.weights, self.children.len());
    }
}

/// 将权重向量归一化为指定长度且总和为 `1.0`。
pub(crate) fn normalize_weight_vec(weights: &mut Vec<f64>, expected_len: usize) {
    if expected_len == 0 {
        weights.clear();
        return;
    }
    let fill_equal = |buf: &mut Vec<f64>| {
        buf.clear();
        buf.resize(expected_len, 1.0 / (expected_len as f64));
    };
    let valid_shape =
        weights.len() == expected_len && weights.iter().all(|w| w.is_finite() && *w > 0.0);
    if !valid_shape {
        fill_equal(weights);
        return;
    }
    let sum: f64 = weights.iter().sum();
    if !sum.is_finite() || sum <= 0.0 {
        fill_equal(weights);
        return;
    }
    let mut norm_sum = 0.0;
    let mut all_positive_finite = true;
    for w in weights.iter_mut() {
        *w /= sum;
        if !w.is_finite() || *w <= 0.0 || *w > 1.0 {
            all_positive_finite = false;
            break;
        }
        norm_sum += *w;
    }
    if !all_positive_finite || !norm_sum.is_finite() || (norm_sum - 1.0).abs() > WEIGHT_SUM_EPSILON
    {
        fill_equal(weights);
    }
}

/// 工作区递归布局树节点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LayoutNode {
    /// 叶子标签组。
    TabGroup(TabGroupNode),
    /// N 路分屏容器。
    Split(SplitNode),
}

impl LayoutNode {
    /// 获取当前节点的 `NodeId`。
    pub const fn id(&self) -> NodeId {
        match self {
            Self::TabGroup(group) => group.id,
            Self::Split(split) => split.id,
        }
    }

    /// 递归查找指定 `NodeId` 对应的标签组（包含嵌套工作台内部）。
    pub fn find_group(&self, group_id: NodeId) -> Option<&TabGroupNode> {
        self.find_group_inner(group_id, 0)
    }

    fn find_group_inner(&self, group_id: NodeId, depth: usize) -> Option<&TabGroupNode> {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return None;
        }
        match self {
            Self::TabGroup(group) => {
                if group.id == group_id {
                    return Some(group);
                }
                for slot in &group.slots {
                    if let TabSlotKind::Nested(sub) = &slot.kind {
                        if let Some(found) = sub.find_group_inner(group_id, depth + 1) {
                            return Some(found);
                        }
                    }
                }
                None
            }
            Self::Split(split) => {
                for child in &split.children {
                    if let Some(found) = child.find_group_inner(group_id, depth + 1) {
                        return Some(found);
                    }
                }
                None
            }
        }
    }

    /// 递归查找指定 `NodeId` 对应的可变标签组引用（包含嵌套工作台内部）。
    pub fn find_group_mut(&mut self, group_id: NodeId) -> Option<&mut TabGroupNode> {
        self.find_group_mut_inner(group_id, 0)
    }

    fn find_group_mut_inner(
        &mut self,
        group_id: NodeId,
        depth: usize,
    ) -> Option<&mut TabGroupNode> {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return None;
        }
        match self {
            Self::TabGroup(group) => {
                if group.id == group_id {
                    return Some(group);
                }
                for slot in &mut group.slots {
                    if let TabSlotKind::Nested(sub) = &mut slot.kind {
                        if let Some(found) = sub.find_group_mut_inner(group_id, depth + 1) {
                            return Some(found);
                        }
                    }
                }
                None
            }
            Self::Split(split) => {
                for child in &mut split.children {
                    if let Some(found) = child.find_group_mut_inner(group_id, depth + 1) {
                        return Some(found);
                    }
                }
                None
            }
        }
    }

    /// 递归查找指定 `NodeId` 对应的分屏节点。
    pub fn find_split(&self, split_id: NodeId) -> Option<&SplitNode> {
        self.find_split_inner(split_id, 0)
    }

    fn find_split_inner(&self, split_id: NodeId, depth: usize) -> Option<&SplitNode> {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return None;
        }
        match self {
            Self::TabGroup(group) => {
                for slot in &group.slots {
                    if let TabSlotKind::Nested(sub) = &slot.kind {
                        if let Some(found) = sub.find_split_inner(split_id, depth + 1) {
                            return Some(found);
                        }
                    }
                }
                None
            }
            Self::Split(split) => {
                if split.id == split_id {
                    return Some(split);
                }
                for child in &split.children {
                    if let Some(found) = child.find_split_inner(split_id, depth + 1) {
                        return Some(found);
                    }
                }
                None
            }
        }
    }

    /// 递归查找指定 `NodeId` 对应的可变分屏节点引用。
    pub fn find_split_mut(&mut self, split_id: NodeId) -> Option<&mut SplitNode> {
        self.find_split_mut_inner(split_id, 0)
    }

    fn find_split_mut_inner(&mut self, split_id: NodeId, depth: usize) -> Option<&mut SplitNode> {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return None;
        }
        match self {
            Self::TabGroup(group) => {
                for slot in &mut group.slots {
                    if let TabSlotKind::Nested(sub) = &mut slot.kind {
                        if let Some(found) = sub.find_split_mut_inner(split_id, depth + 1) {
                            return Some(found);
                        }
                    }
                }
                None
            }
            Self::Split(split) => {
                if split.id == split_id {
                    return Some(split);
                }
                for child in &mut split.children {
                    if let Some(found) = child.find_split_mut_inner(split_id, depth + 1) {
                        return Some(found);
                    }
                }
                None
            }
        }
    }

    /// 查找指定槽位所属的标签组 `NodeId`。
    pub fn find_slot_group(&self, slot_id: SlotId) -> Option<NodeId> {
        self.find_slot_group_inner(slot_id, 0)
    }

    fn find_slot_group_inner(&self, slot_id: SlotId, depth: usize) -> Option<NodeId> {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return None;
        }
        match self {
            Self::TabGroup(group) => {
                for slot in &group.slots {
                    if slot.id == slot_id {
                        return Some(group.id);
                    }
                    if let TabSlotKind::Nested(sub) = &slot.kind {
                        if let Some(found) = sub.find_slot_group_inner(slot_id, depth + 1) {
                            return Some(found);
                        }
                    }
                }
                None
            }
            Self::Split(split) => {
                for child in &split.children {
                    if let Some(found) = child.find_slot_group_inner(slot_id, depth + 1) {
                        return Some(found);
                    }
                }
                None
            }
        }
    }

    /// 返回按深度优先顺序找到的第一个顶层标签组 `NodeId`。
    pub fn first_group_id(&self) -> Option<NodeId> {
        self.first_group_id_inner(0)
    }

    fn first_group_id_inner(&self, depth: usize) -> Option<NodeId> {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return None;
        }
        match self {
            Self::TabGroup(group) => Some(group.id),
            Self::Split(split) => split
                .children
                .iter()
                .find_map(|child| child.first_group_id_inner(depth + 1)),
        }
    }

    /// 按深度优先顺序收集全部标签组 `NodeId`（含嵌套工作台内部）。
    pub fn collect_group_ids(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        self.collect_group_ids_into(&mut out, true, 0);
        out
    }

    /// 仅收集当前层级的标签组 `NodeId`（不穿透进入 `Nested` 子树）。
    pub fn collect_top_level_group_ids(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        self.collect_group_ids_into(&mut out, false, 0);
        out
    }

    fn collect_group_ids_into(&self, out: &mut Vec<NodeId>, include_nested: bool, depth: usize) {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return;
        }
        match self {
            Self::TabGroup(group) => {
                out.push(group.id);
                if include_nested {
                    for slot in &group.slots {
                        if let TabSlotKind::Nested(sub) = &slot.kind {
                            sub.collect_group_ids_into(out, true, depth + 1);
                        }
                    }
                }
            }
            Self::Split(split) => {
                for child in &split.children {
                    child.collect_group_ids_into(out, include_nested, depth + 1);
                }
            }
        }
    }

    /// 递归收集整棵树中包含的全部 `ContentId`。
    pub fn collect_content_ids(&self) -> Vec<ContentId> {
        let mut out = Vec::new();
        self.collect_content_ids_into(&mut out);
        out
    }

    pub(crate) fn collect_content_ids_into(&self, out: &mut Vec<ContentId>) {
        self.collect_content_ids_inner(out, 0);
    }

    fn collect_content_ids_inner(&self, out: &mut Vec<ContentId>, depth: usize) {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return;
        }
        match self {
            Self::TabGroup(group) => {
                for slot in &group.slots {
                    slot.collect_content_ids_inner(out, depth + 1);
                }
            }
            Self::Split(split) => {
                for child in &split.children {
                    child.collect_content_ids_inner(out, depth + 1);
                }
            }
        }
    }

    pub(crate) fn all_singletons_inner(
        &self,
        is_singleton: &impl Fn(ContentId) -> bool,
        found_any: &mut bool,
        depth: usize,
    ) -> bool {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return false;
        }
        match self {
            Self::TabGroup(group) => group
                .slots
                .iter()
                .all(|slot| slot.all_singletons_inner(is_singleton, found_any, depth + 1)),
            Self::Split(split) => split
                .children
                .iter()
                .all(|child| child.all_singletons_inner(is_singleton, found_any, depth + 1)),
        }
    }

    /// 零分配按深度优先顺序遍历全部标签组 `NodeId`（含嵌套工作台内部）。
    pub(crate) fn for_each_group_id(&self, f: &mut impl FnMut(NodeId)) {
        self.for_each_group_id_inner(f, 0);
    }

    fn for_each_group_id_inner(&self, f: &mut impl FnMut(NodeId), depth: usize) {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return;
        }
        match self {
            Self::TabGroup(group) => {
                f(group.id);
                for slot in &group.slots {
                    if let TabSlotKind::Nested(sub) = &slot.kind {
                        sub.for_each_group_id_inner(f, depth + 1);
                    }
                }
            }
            Self::Split(split) => {
                for child in &split.children {
                    child.for_each_group_id_inner(f, depth + 1);
                }
            }
        }
    }

    /// 零分配按深度优先顺序遍历整棵树的全部叶子 `ContentId`。
    pub(crate) fn for_each_content_id(&self, f: &mut impl FnMut(ContentId)) {
        self.for_each_content_id_inner(f, 0);
    }

    fn for_each_content_id_inner(&self, f: &mut impl FnMut(ContentId), depth: usize) {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return;
        }
        match self {
            Self::TabGroup(group) => {
                for slot in &group.slots {
                    match &slot.kind {
                        TabSlotKind::Page(cid) => f(*cid),
                        TabSlotKind::Nested(sub) => sub.for_each_content_id_inner(f, depth + 1),
                    }
                }
            }
            Self::Split(split) => {
                for child in &split.children {
                    child.for_each_content_id_inner(f, depth + 1);
                }
            }
        }
    }

    /// 零分配早停检测：树中是否存在位于 `excluded_slot` 之外的任意叶子 `Page`。
    pub(crate) fn has_leaf_page_other_than(&self, excluded_slot: SlotId) -> bool {
        self.has_leaf_page_other_than_inner(excluded_slot, 0)
    }

    fn has_leaf_page_other_than_inner(&self, excluded_slot: SlotId, depth: usize) -> bool {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return false;
        }
        match self {
            Self::TabGroup(group) => group.slots.iter().any(|slot| {
                if slot.id == excluded_slot {
                    return false;
                }
                match &slot.kind {
                    TabSlotKind::Page(_) => true,
                    TabSlotKind::Nested(sub) => {
                        sub.has_leaf_page_other_than_inner(excluded_slot, depth + 1)
                    }
                }
            }),
            Self::Split(split) => split
                .children
                .iter()
                .any(|child| child.has_leaf_page_other_than_inner(excluded_slot, depth + 1)),
        }
    }

    /// 递归替换布局树中匹配 `from` 的叶子 `ContentId` 为 `to`。
    pub fn replace_content_id(&mut self, from: ContentId, to: ContentId) -> bool {
        self.replace_content_id_inner(from, to, 0)
    }

    fn replace_content_id_inner(&mut self, from: ContentId, to: ContentId, depth: usize) -> bool {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return false;
        }
        let mut replaced = false;
        match self {
            Self::TabGroup(group) => {
                for slot in &mut group.slots {
                    if slot.replace_content_id_inner(from, to, depth + 1) {
                        replaced = true;
                    }
                }
            }
            Self::Split(split) => {
                for child in &mut split.children {
                    if child.replace_content_id_inner(from, to, depth + 1) {
                        replaced = true;
                    }
                }
            }
        }
        replaced
    }

    /// 统计当前顶层工作区包含的槽位总数（不穿透进入 `Nested` 子树）。
    pub fn top_level_slot_count(&self) -> usize {
        self.top_level_slot_count_inner(0)
    }

    fn top_level_slot_count_inner(&self, depth: usize) -> usize {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return 0;
        }
        match self {
            Self::TabGroup(group) => group.slots.len(),
            Self::Split(split) => split
                .children
                .iter()
                .map(|child| child.top_level_slot_count_inner(depth + 1))
                .sum(),
        }
    }

    /// 递归统计整棵布局树（含全部 `Nested` 子树）内的 `Page` 叶子标签总数。
    pub fn total_leaf_tab_count(&self) -> usize {
        self.total_leaf_tab_count_inner(0)
    }

    fn total_leaf_tab_count_inner(&self, depth: usize) -> usize {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return 0;
        }
        match self {
            Self::TabGroup(group) => group
                .slots
                .iter()
                .map(|slot| match &slot.kind {
                    TabSlotKind::Page(_) => 1,
                    TabSlotKind::Nested(sub) => sub.total_leaf_tab_count_inner(depth + 1),
                })
                .sum(),
            Self::Split(split) => split
                .children
                .iter()
                .map(|child| child.total_leaf_tab_count_inner(depth + 1))
                .sum(),
        }
    }

    /// 检查树中是否包含指定 `NodeId`（含嵌套子树）。
    pub fn contains_node(&self, target: NodeId) -> bool {
        self.contains_node_inner(target, 0)
    }

    fn contains_node_inner(&self, target: NodeId, depth: usize) -> bool {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return false;
        }
        if self.id() == target {
            return true;
        }
        match self {
            Self::TabGroup(group) => group.slots.iter().any(|slot| match &slot.kind {
                TabSlotKind::Page(_) => false,
                TabSlotKind::Nested(sub) => sub.contains_node_inner(target, depth + 1),
            }),
            Self::Split(split) => split
                .children
                .iter()
                .any(|c| c.contains_node_inner(target, depth + 1)),
        }
    }

    /// 检查树中是否包含指定 `SlotId`（含嵌套子树）。
    pub fn contains_slot(&self, target: SlotId) -> bool {
        self.contains_slot_inner(target, 0)
    }

    fn contains_slot_inner(&self, target: SlotId, depth: usize) -> bool {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return false;
        }
        match self {
            Self::TabGroup(group) => group.slots.iter().any(|slot| {
                slot.id == target
                    || match &slot.kind {
                        TabSlotKind::Page(_) => false,
                        TabSlotKind::Nested(sub) => sub.contains_slot_inner(target, depth + 1),
                    }
            }),
            Self::Split(split) => split
                .children
                .iter()
                .any(|c| c.contains_slot_inner(target, depth + 1)),
        }
    }

    /// 查询指定标签组所处的嵌套深度（顶层为 `0`，第一层 `Nested` 内为 `1`，依此类推）。
    pub fn group_nesting_depth(&self, target_group_id: NodeId) -> Option<usize> {
        self.group_nesting_depth_inner(target_group_id, 0, 0)
    }

    fn group_nesting_depth_inner(
        &self,
        target_group_id: NodeId,
        depth: usize,
        structural_depth: usize,
    ) -> Option<usize> {
        if structural_depth > MAX_LAYOUT_TREE_DEPTH {
            return None;
        }
        match self {
            Self::TabGroup(group) => {
                if group.id == target_group_id {
                    return Some(depth);
                }
                for slot in &group.slots {
                    if let TabSlotKind::Nested(sub) = &slot.kind {
                        if let Some(d) = sub.group_nesting_depth_inner(
                            target_group_id,
                            depth + 1,
                            structural_depth + 1,
                        ) {
                            return Some(d);
                        }
                    }
                }
                None
            }
            Self::Split(split) => {
                for child in &split.children {
                    if let Some(d) = child.group_nesting_depth_inner(
                        target_group_id,
                        depth,
                        structural_depth + 1,
                    ) {
                        return Some(d);
                    }
                }
                None
            }
        }
    }

    /// 计算该子树内部的最大嵌套层级（无嵌套工作台时返回 `0`）。
    pub fn max_nesting_depth(&self) -> usize {
        self.max_nesting_depth_inner(0)
    }

    fn max_nesting_depth_inner(&self, structural_depth: usize) -> usize {
        if structural_depth > MAX_LAYOUT_TREE_DEPTH {
            return 0;
        }
        match self {
            Self::TabGroup(group) => group
                .slots
                .iter()
                .map(|slot| match &slot.kind {
                    TabSlotKind::Page(_) => 0,
                    TabSlotKind::Nested(sub) => {
                        1 + sub.max_nesting_depth_inner(structural_depth + 1)
                    }
                })
                .max()
                .unwrap_or(0),
            Self::Split(split) => split
                .children
                .iter()
                .map(|child| child.max_nesting_depth_inner(structural_depth + 1))
                .max()
                .unwrap_or(0),
        }
    }

    /// 计算顶层所有标签组在 `[0.0, 1.0] x [0.0, 1.0]` 空间中的归一化几何边界。
    pub fn top_level_group_bounds(&self) -> Vec<(NodeId, NormalizedRect)> {
        let mut out = Vec::new();
        let full = NormalizedRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        self.collect_bounds_into(full, &mut out);
        out
    }

    fn collect_bounds_into(&self, rect: NormalizedRect, out: &mut Vec<(NodeId, NormalizedRect)>) {
        self.collect_bounds_inner(rect, out, 0);
    }

    fn collect_bounds_inner(
        &self,
        rect: NormalizedRect,
        out: &mut Vec<(NodeId, NormalizedRect)>,
        depth: usize,
    ) {
        if depth > MAX_LAYOUT_TREE_DEPTH {
            return;
        }
        match self {
            Self::TabGroup(group) => {
                out.push((group.id, rect));
            }
            Self::Split(split) => {
                let count = split.children.len();
                if count == 0 {
                    return;
                }
                let valid_weights = split.weights.len() == count
                    && split.weights.iter().all(|w| w.is_finite() && *w > 0.0);
                let weight_sum = if valid_weights {
                    split.weights.iter().sum::<f64>()
                } else {
                    0.0
                };
                let use_explicit = valid_weights && weight_sum.is_finite() && weight_sum > 0.0;
                let equal_weight = 1.0 / (count as f64);

                let mut offset = 0.0;
                for (idx, child) in split.children.iter().enumerate() {
                    let weight = if use_explicit {
                        split.weights[idx] / weight_sum
                    } else {
                        equal_weight
                    };
                    let child_rect = match split.orientation {
                        SplitOrientation::Horizontal => NormalizedRect {
                            x: rect.x + rect.w * offset,
                            y: rect.y,
                            w: rect.w * weight,
                            h: rect.h,
                        },
                        SplitOrientation::Vertical => NormalizedRect {
                            x: rect.x,
                            y: rect.y + rect.h * offset,
                            w: rect.w,
                            h: rect.h * weight,
                        },
                    };
                    child.collect_bounds_inner(child_rect, out, depth + 1);
                    offset += weight;
                }
            }
        }
    }
}

/// 自底向上归一化布局树：
/// 1. 递归归一化嵌套子树并清理空 `TabGroup`；
/// 2. 当策略开启 `auto_unwrap_single_nested` 且嵌套槽位未固定、未命名、仅剩 1 个普通 `Page` 时自动拆包；
/// 3. 坍缩单子 `Split`；
/// 4. 自动展平同向子 `Split` 并按比例重新分配权重；
/// 5. 重归一化所有 `SplitNode` 权重使总和精确为 `1.0`。
pub fn normalize_tree(root: LayoutNode, policy: &WorkspacePolicy) -> Option<LayoutNode> {
    normalize_tree_inner(root, policy, 0)
}

fn normalize_tree_inner(
    root: LayoutNode,
    policy: &WorkspacePolicy,
    structural_depth: usize,
) -> Option<LayoutNode> {
    if structural_depth > MAX_LAYOUT_TREE_DEPTH {
        return None;
    }
    match root {
        LayoutNode::TabGroup(mut group) => {
            let mut normalized_slots = Vec::with_capacity(group.slots.len());
            for slot in group.slots.drain(..) {
                match slot.kind {
                    TabSlotKind::Page(_) => normalized_slots.push(slot),
                    TabSlotKind::Nested(sub) => {
                        let Some(norm_sub) =
                            normalize_tree_inner(*sub, policy, structural_depth + 1)
                        else {
                            // 嵌套子树已清空，剔除该空槽位。
                            continue;
                        };
                        let should_unwrap = policy.auto_unwrap_single_nested
                            && !slot.pinned
                            && slot.custom_title.is_none();
                        let norm_sub = if should_unwrap {
                            match try_unwrap_single_page_nested(norm_sub) {
                                Ok(unwrapped) => {
                                    // 若外层嵌套槽位原本处于激活状态，拆包后将激活指向迁移至内层页槽位。
                                    if group.active_slot == Some(slot.id) {
                                        group.active_slot = Some(unwrapped.id);
                                    }
                                    normalized_slots.push(unwrapped);
                                    continue;
                                }
                                Err(kept) => kept,
                            }
                        } else {
                            norm_sub
                        };
                        normalized_slots.push(TabSlot {
                            id: slot.id,
                            pinned: slot.pinned,
                            custom_title: slot.custom_title,
                            color_group_id: slot.color_group_id,
                            kind: TabSlotKind::Nested(Box::new(norm_sub)),
                        });
                    }
                }
            }

            partition_pinned_slots(&mut normalized_slots);
            if normalized_slots.is_empty() {
                return None;
            }

            // 快路径：无色彩组定义且无槽位引用色彩组时跳过所有 HashSet 分配与块紧缩。
            let has_slot_cg_ref = normalized_slots.iter().any(|s| s.color_group_id.is_some());
            if !group.color_groups.is_empty() || has_slot_cg_ref {
                if group.color_groups.is_empty() {
                    for slot in &mut normalized_slots {
                        slot.color_group_id = None;
                    }
                } else {
                    // 去重色彩组定义，清理悬空引用，确保同组连续块并裁剪空色彩组。
                    let mut seen_cg_defs = HashSet::with_capacity(group.color_groups.len());
                    group.color_groups.retain(|cg| seen_cg_defs.insert(cg.id));
                    for slot in &mut normalized_slots {
                        if let Some(cg_id) = slot.color_group_id {
                            if !seen_cg_defs.contains(&cg_id) {
                                slot.color_group_id = None;
                            }
                        }
                    }
                    compact_color_group_blocks(&mut normalized_slots);
                    let live_cg_ids: HashSet<ColorGroupId> = normalized_slots
                        .iter()
                        .filter_map(|slot| slot.color_group_id)
                        .collect();
                    group.color_groups.retain(|cg| live_cg_ids.contains(&cg.id));
                }
            }

            group.slots = normalized_slots;
            let active_valid = group
                .active_slot
                .is_some_and(|sid| group.slots.iter().any(|s| s.id == sid));
            if !active_valid {
                group.active_slot = group.slots.first().map(|s| s.id);
            }
            Some(LayoutNode::TabGroup(group))
        }
        LayoutNode::Split(mut split) => {
            // 先确保原始权重与子节点长度对齐，避免外部构造异常导致配对丢失。
            normalize_weight_vec(&mut split.weights, split.children.len());

            let mut flattened_children = Vec::with_capacity(split.children.len());
            let mut flattened_weights = Vec::with_capacity(split.weights.len());

            for (child, parent_weight) in split.children.into_iter().zip(split.weights) {
                let Some(norm_child) = normalize_tree_inner(child, policy, structural_depth + 1)
                else {
                    continue;
                };
                match norm_child {
                    LayoutNode::Split(mut child_split)
                        if child_split.orientation == split.orientation =>
                    {
                        // 同向子分屏自动展平，子权重按父权重比例缩放。
                        child_split.normalize_weights();
                        for (grandchild, gw) in
                            child_split.children.into_iter().zip(child_split.weights)
                        {
                            flattened_children.push(grandchild);
                            flattened_weights.push(parent_weight * gw);
                        }
                    }
                    other => {
                        flattened_children.push(other);
                        flattened_weights.push(parent_weight);
                    }
                }
            }

            if flattened_children.is_empty() {
                return None;
            }
            if flattened_children.len() == 1 {
                // 单子分屏直接坍缩为唯一子节点。
                return flattened_children.into_iter().next();
            }

            normalize_weight_vec(&mut flattened_weights, flattened_children.len());
            Some(LayoutNode::Split(SplitNode {
                id: split.id,
                orientation: split.orientation,
                children: flattened_children,
                weights: flattened_weights,
            }))
        }
    }
}

/// 当嵌套子树仅包含单个标签组且组内仅剩 1 个普通 `Page` 时，按值拆包返回该页面槽位（零克隆）。
fn try_unwrap_single_page_nested(node: LayoutNode) -> Result<TabSlot, LayoutNode> {
    match node {
        LayoutNode::TabGroup(mut inner_group)
            if inner_group.slots.len() == 1
                && matches!(inner_group.slots[0].kind, TabSlotKind::Page(_)) =>
        {
            Ok(inner_group.slots.remove(0))
        }
        other => Err(other),
    }
}

/// 校验整棵布局树的全部结构不变量：
/// - 根与所有 `TabGroup` 非空，所有 `Split` 至少 2 个子节点；
/// - `NodeId`、`SlotId`、`ContentId` 全局唯一；
/// - 权重长度与子节点数匹配、逐项有限且为正、求和等于 `1.0`；
/// - 固定标签分区严格位于最左侧，激活槽位有效；
/// - 嵌套深度不超过 `policy.max_nesting_depth`。
pub fn validate_tree(root: &LayoutNode, policy: &WorkspacePolicy) -> Result<(), WorkspaceError> {
    let _ = validate_tree_and_collect_contents(root, policy)?;
    Ok(())
}

/// 校验整棵布局树并返回校验阶段顺带收集的全部叶子 `ContentId` 集合，避免调用方重复遍历与二次分配。
pub(crate) fn validate_tree_and_collect_contents(
    root: &LayoutNode,
    policy: &WorkspacePolicy,
) -> Result<HashSet<ContentId>, WorkspaceError> {
    let mut node_ids = HashSet::new();
    let mut slot_ids = HashSet::new();
    let mut content_ids = HashSet::new();
    let mut color_group_ids = HashSet::new();
    validate_node(
        root,
        0,
        0,
        policy,
        &mut node_ids,
        &mut slot_ids,
        &mut content_ids,
        &mut color_group_ids,
    )?;
    Ok(content_ids)
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal recursive tree validator shares dedup sets across traversal"
)]
fn validate_node(
    node: &LayoutNode,
    depth: usize,
    structural_depth: usize,
    policy: &WorkspacePolicy,
    node_ids: &mut HashSet<NodeId>,
    slot_ids: &mut HashSet<SlotId>,
    content_ids: &mut HashSet<ContentId>,
    color_group_ids: &mut HashSet<ColorGroupId>,
) -> Result<(), WorkspaceError> {
    if depth > policy.max_nesting_depth {
        return Err(WorkspaceError::MaxNestingDepthExceeded {
            max_depth: policy.max_nesting_depth,
            attempted_depth: depth,
        });
    }
    if structural_depth > MAX_LAYOUT_TREE_DEPTH {
        return Err(WorkspaceError::MaxNestingDepthExceeded {
            max_depth: MAX_LAYOUT_TREE_DEPTH,
            attempted_depth: structural_depth,
        });
    }

    if !node_ids.insert(node.id()) {
        return Err(WorkspaceError::DuplicateNodeId(node.id()));
    }

    match node {
        LayoutNode::TabGroup(group) => {
            if group.slots.is_empty() {
                return Err(WorkspaceError::EmptyRoot);
            }
            // 快路径：无色彩组定义时跳过 local/closed HashSet 堆分配，悬空引用直接报错返回。
            let has_color_groups = !group.color_groups.is_empty();
            let mut local_color_groups = if has_color_groups {
                HashSet::with_capacity(group.color_groups.len())
            } else {
                HashSet::new()
            };
            for cg in &group.color_groups {
                if !color_group_ids.insert(cg.id) {
                    return Err(WorkspaceError::DuplicateColorGroupId(cg.id));
                }
                local_color_groups.insert(cg.id);
            }

            let mut seen_unpinned = false;
            let mut active_found = false;
            let mut closed_color_groups = if has_color_groups {
                HashSet::with_capacity(group.color_groups.len())
            } else {
                HashSet::new()
            };
            let mut current_color_group: Option<ColorGroupId> = None;

            for slot in &group.slots {
                if !slot_ids.insert(slot.id) {
                    return Err(WorkspaceError::DuplicateSlotId(slot.id));
                }
                if group.active_slot == Some(slot.id) {
                    active_found = true;
                }
                if slot.pinned {
                    if seen_unpinned {
                        return Err(WorkspaceError::InvalidPinnedOrder {
                            group_id: group.id,
                            slot_id: slot.id,
                        });
                    }
                    if let Some(cg_id) = slot.color_group_id {
                        return Err(WorkspaceError::PinnedSlotInColorGroup {
                            group_id: group.id,
                            slot_id: slot.id,
                            color_group_id: cg_id,
                        });
                    }
                } else {
                    seen_unpinned = true;
                }

                if let Some(cg_id) = slot.color_group_id {
                    if !has_color_groups || !local_color_groups.contains(&cg_id) {
                        return Err(WorkspaceError::ColorGroupNotFound(cg_id));
                    }
                    if closed_color_groups.contains(&cg_id) {
                        return Err(WorkspaceError::NonContiguousColorGroup {
                            group_id: group.id,
                            color_group_id: cg_id,
                        });
                    }
                }
                if has_color_groups && current_color_group != slot.color_group_id {
                    if let Some(prev_cg) = current_color_group {
                        closed_color_groups.insert(prev_cg);
                    }
                    current_color_group = slot.color_group_id;
                }

                match &slot.kind {
                    TabSlotKind::Page(cid) => {
                        if !content_ids.insert(*cid) {
                            return Err(WorkspaceError::DuplicateContentId(*cid));
                        }
                    }
                    TabSlotKind::Nested(sub) => {
                        if !policy.allow_nested_workbench {
                            return Err(WorkspaceError::NestedWorkbenchDisabled);
                        }
                        validate_node(
                            sub,
                            depth + 1,
                            structural_depth + 1,
                            policy,
                            node_ids,
                            slot_ids,
                            content_ids,
                            color_group_ids,
                        )?;
                    }
                }
            }

            if !active_found {
                return Err(WorkspaceError::InvalidActiveSlot {
                    group_id: group.id,
                    active_slot: group.active_slot,
                });
            }
            Ok(())
        }
        LayoutNode::Split(split) => {
            if split.children.len() < 2 {
                return Err(WorkspaceError::InvalidSplitChildrenCount {
                    split_id: split.id,
                    count: split.children.len(),
                });
            }
            if split.weights.len() != split.children.len() {
                return Err(WorkspaceError::WeightsLengthMismatch {
                    split_id: split.id,
                    children: split.children.len(),
                    weights: split.weights.len(),
                });
            }

            let mut sum = 0.0;
            for (index, &weight) in split.weights.iter().enumerate() {
                if !weight.is_finite() || weight <= 0.0 || weight > 1.0 {
                    return Err(WorkspaceError::InvalidWeight {
                        split_id: split.id,
                        index,
                        weight,
                    });
                }
                sum += weight;
            }
            if (sum - 1.0).abs() > WEIGHT_SUM_EPSILON {
                return Err(WorkspaceError::InvalidWeightSum {
                    split_id: split.id,
                    sum,
                });
            }

            for child in &split.children {
                validate_node(
                    child,
                    depth,
                    structural_depth + 1,
                    policy,
                    node_ids,
                    slot_ids,
                    content_ids,
                    color_group_ids,
                )?;
            }
            Ok(())
        }
    }
}

/// 当旧聚焦组被关闭或坍缩时，依据变更前的拓扑位置查找距离最近的存活兄弟标签组。
pub fn find_nearest_surviving_group(
    old_root: &LayoutNode,
    dead_group_id: NodeId,
    new_root: &LayoutNode,
) -> Option<NodeId> {
    if new_root.find_group(dead_group_id).is_some() {
        return Some(dead_group_id);
    }

    let mut split_path = Vec::new();
    if find_split_path(old_root, dead_group_id, &mut split_path) {
        // 从最近一层父分屏向外层回溯，优先检查同级前兄弟再检查后兄弟（直接借用 SplitNode，避免重复寻根）。
        for &(split, child_idx) in split_path.iter().rev() {
            let len = split.children.len();
            for dist in 1..len {
                if let Some(prev_idx) = child_idx.checked_sub(dist) {
                    if let Some(gid) =
                        first_surviving_in_subtree(&split.children[prev_idx], new_root)
                    {
                        return Some(gid);
                    }
                }
                let next_idx = child_idx + dist;
                if next_idx < len {
                    if let Some(gid) =
                        first_surviving_in_subtree(&split.children[next_idx], new_root)
                    {
                        return Some(gid);
                    }
                }
            }
        }
    }

    new_root.first_group_id()
}

/// 记录从根到目标 `TabGroup` 经过的 `(&SplitNode, child_index)` 路径。
fn find_split_path<'a>(
    node: &'a LayoutNode,
    target_group_id: NodeId,
    path: &mut Vec<(&'a SplitNode, usize)>,
) -> bool {
    find_split_path_inner(node, target_group_id, path, 0)
}

fn find_split_path_inner<'a>(
    node: &'a LayoutNode,
    target_group_id: NodeId,
    path: &mut Vec<(&'a SplitNode, usize)>,
    depth: usize,
) -> bool {
    if depth > MAX_LAYOUT_TREE_DEPTH {
        return false;
    }
    match node {
        LayoutNode::TabGroup(group) => {
            if group.id == target_group_id {
                return true;
            }
            for slot in &group.slots {
                if let TabSlotKind::Nested(sub) = &slot.kind {
                    if find_split_path_inner(sub, target_group_id, path, depth + 1) {
                        return true;
                    }
                }
            }
            false
        }
        LayoutNode::Split(split) => {
            for (idx, child) in split.children.iter().enumerate() {
                path.push((split, idx));
                if find_split_path_inner(child, target_group_id, path, depth + 1) {
                    return true;
                }
                path.pop();
            }
            false
        }
    }
}

/// 在给定旧子树中零分配深度优先返回第一个在新树中仍然存活的标签组。
fn first_surviving_in_subtree(old_subtree: &LayoutNode, new_root: &LayoutNode) -> Option<NodeId> {
    first_surviving_in_subtree_inner(old_subtree, new_root, 0)
}

fn first_surviving_in_subtree_inner(
    old_subtree: &LayoutNode,
    new_root: &LayoutNode,
    depth: usize,
) -> Option<NodeId> {
    if depth > MAX_LAYOUT_TREE_DEPTH {
        return None;
    }
    match old_subtree {
        LayoutNode::TabGroup(group) => {
            if new_root.find_group(group.id).is_some() {
                return Some(group.id);
            }
            for slot in &group.slots {
                if let TabSlotKind::Nested(sub) = &slot.kind {
                    if let Some(found) = first_surviving_in_subtree_inner(sub, new_root, depth + 1)
                    {
                        return Some(found);
                    }
                }
            }
            None
        }
        LayoutNode::Split(split) => split
            .children
            .iter()
            .find_map(|child| first_surviving_in_subtree_inner(child, new_root, depth + 1)),
    }
}

/// 递归重映射整棵布局子树内部全部 `NodeId`、`SlotId` 与 `ColorGroupId`，
/// 同时保持所有业务 `ContentId` 原封不动。
///
/// 用于跨窗迁移与跨窗停靠模拟：调用前应先用目标工作区树推进 `ids` 水位线，
/// 以保证重映射后的全部节点与槽位标识与目标工作区零冲突。
pub fn remap_subtree_ids(node: &mut LayoutNode, ids: &mut IdGenerator) {
    remap_subtree_ids_inner(node, ids, 0);
}

fn remap_subtree_ids_inner(node: &mut LayoutNode, ids: &mut IdGenerator, depth: usize) {
    if depth > MAX_LAYOUT_TREE_DEPTH {
        return;
    }
    match node {
        LayoutNode::TabGroup(group) => {
            group.id = ids.next_node_id();
            let mut color_group_map: HashMap<ColorGroupId, ColorGroupId> =
                if group.color_groups.is_empty() {
                    HashMap::new()
                } else {
                    HashMap::with_capacity(group.color_groups.len())
                };
            for cg in &mut group.color_groups {
                let new_cg_id = ids.next_color_group_id();
                color_group_map.insert(cg.id, new_cg_id);
                cg.id = new_cg_id;
            }
            let old_active = group.active_slot;
            let mut new_active = None;
            for slot in &mut group.slots {
                let old_sid = slot.id;
                let new_sid = ids.next_slot_id();
                slot.id = new_sid;
                if old_active == Some(old_sid) {
                    new_active = Some(new_sid);
                }
                if let Some(old_cg_id) = slot.color_group_id {
                    slot.color_group_id = color_group_map.get(&old_cg_id).copied();
                }
                if let TabSlotKind::Nested(sub) = &mut slot.kind {
                    remap_subtree_ids_inner(sub, ids, depth + 1);
                }
            }
            group.active_slot = new_active.or_else(|| group.slots.first().map(|s| s.id));
        }
        LayoutNode::Split(split) => {
            split.id = ids.next_node_id();
            for child in &mut split.children {
                remap_subtree_ids_inner(child, ids, depth + 1);
            }
        }
    }
}

/// 若槽位为 `TabSlotKind::Nested`，递归重映射其内部子树全部 `NodeId`、`SlotId` 与 `ColorGroupId`，
/// 保留外层 `slot.id` 与全部业务 `ContentId` 不变。
pub fn remap_slot_subtree_ids(slot: &mut TabSlot, ids: &mut IdGenerator) {
    if let TabSlotKind::Nested(sub) = &mut slot.kind {
        remap_subtree_ids(sub, ids);
    }
}

/// 重映射外层 `slot.id` 以及 `TabSlotKind::Nested` 内部全部 `NodeId`、`SlotId` 与 `ColorGroupId`，
/// 保留全部业务 `ContentId` 不变。
pub fn remap_slot_ids(slot: &mut TabSlot, ids: &mut IdGenerator) {
    slot.id = ids.next_slot_id();
    remap_slot_subtree_ids(slot, ids);
}
