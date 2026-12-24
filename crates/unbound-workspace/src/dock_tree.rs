//! 稳定版本化的分屏停靠树序列化协议（[`DockTree`]）。
//!
//! 本模块为现有 [`LayoutNode`] 提供面向跨会话、跨工具与编辑器布局持久化的版本化封装：
//! - 基于 `serde` 支持 JSON / RON 等自描述格式无损往返，并开启 `#[serde(deny_unknown_fields)]`；
//! - 严格校验协议版本号、最大嵌套深度与分屏权重归一化不变量；
//! - 提供容错恢复入口 [`DockTree::into_layout_node_tolerant`]，对异常权重与超限深度执行确定性兜底修复。

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::WorkspaceError;
use crate::id::NodeId;
use crate::policy::WorkspacePolicy;
use crate::tree::{
    LayoutNode, MAX_LAYOUT_TREE_DEPTH, TabGroupNode, TabSlot, TabSlotKind, WEIGHT_SUM_EPSILON,
    normalize_tree, validate_tree,
};

/// 当前稳定分屏停靠树协议版本号。
pub const DOCK_TREE_SCHEMA_VERSION: u32 = 1;

/// 默认允许的最大停靠树递归深度（与 [`MAX_LAYOUT_TREE_DEPTH`] 对齐）。
pub const DEFAULT_DOCK_TREE_MAX_DEPTH: usize = MAX_LAYOUT_TREE_DEPTH;

const fn default_schema_version() -> u32 {
    DOCK_TREE_SCHEMA_VERSION
}

/// 停靠树容错反序列化与兜底修复配置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockTreeSanitizeConfig {
    /// 允许的最大结构深度（最小为 `1`）。
    pub max_depth: usize,
    /// 非法权重替换前的最小有效权重下限。
    pub min_weight: f64,
}

impl Default for DockTreeSanitizeConfig {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_DOCK_TREE_MAX_DEPTH,
            min_weight: 1e-4,
        }
    }
}

impl DockTreeSanitizeConfig {
    /// 构造指定最大深度的容错配置。
    #[must_use]
    pub const fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = if max_depth == 0 { 1 } else { max_depth };
        self
    }

    /// 构造指定最小有效权重下限的容错配置。
    #[must_use]
    pub fn with_min_weight(mut self, min_weight: f64) -> Self {
        if min_weight.is_finite() && min_weight > 0.0 {
            self.min_weight = min_weight;
        }
        self
    }
}

/// 停靠树容错修复统计摘要。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DockTreeRepairSummary {
    /// 重新归一化权重的分屏节点数量。
    pub normalized_splits: usize,
    /// 被替换或钳制的非法权重项数量。
    pub clamped_invalid_weights: usize,
    /// 因超过最大深度而被安全折叠的子树数量。
    pub flattened_depth_overflows: usize,
}

impl DockTreeRepairSummary {
    /// 是否未触发任何兜底修复。
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.normalized_splits == 0
            && self.clamped_invalid_weights == 0
            && self.flattened_depth_overflows == 0
    }
}

/// 停靠树协议校验错误。
#[derive(Debug, Clone, PartialEq)]
pub enum DockTreeValidationError {
    /// 协议版本号不受支持（`0` 或高于当前支持上限）。
    UnsupportedVersion {
        /// 输入载荷中的版本号。
        found: u32,
        /// 当前支持的最高版本号。
        max_supported: u32,
    },
    /// 树结构递归深度超过上限。
    MaxDepthExceeded {
        /// 触发越界时的深度。
        depth: usize,
        /// 允许的最大深度。
        max_depth: usize,
    },
    /// 分屏节点缺少子节点。
    EmptySplit {
        /// 异常分屏节点 ID。
        node_id: NodeId,
    },
    /// 分屏节点权重数组长度与子节点数量不一致。
    WeightCountMismatch {
        /// 异常分屏节点 ID。
        node_id: NodeId,
        /// 子节点数量。
        children: usize,
        /// 权重数量。
        weights: usize,
    },
    /// 分屏节点存在非有限或非正权重。
    InvalidWeight {
        /// 异常分屏节点 ID。
        node_id: NodeId,
        /// 异常权重索引。
        index: usize,
        /// 异常权重值。
        weight: f64,
    },
    /// 分屏节点权重总和偏离 `1.0` 超出容差。
    WeightsNotNormalized {
        /// 异常分屏节点 ID。
        node_id: NodeId,
        /// 实际权重总和。
        sum: f64,
    },
    /// 容错修复后仍无法形成合法工作区树。
    EmptyResultAfterSanitize,
    /// 底层工作区树不变量校验失败。
    WorkspaceInvalid(WorkspaceError),
}

impl fmt::Display for DockTreeValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion {
                found,
                max_supported,
            } => write!(
                f,
                "unsupported dock tree schema version {found} (max supported: {max_supported})"
            ),
            Self::MaxDepthExceeded { depth, max_depth } => {
                write!(f, "dock tree depth {depth} exceeds max depth {max_depth}")
            }
            Self::EmptySplit { node_id } => {
                write!(f, "split node {node_id:?} has no children")
            }
            Self::WeightCountMismatch {
                node_id,
                children,
                weights,
            } => write!(
                f,
                "split node {node_id:?} has {children} children but {weights} weights"
            ),
            Self::InvalidWeight {
                node_id,
                index,
                weight,
            } => write!(
                f,
                "split node {node_id:?} has invalid weight {weight} at index {index}"
            ),
            Self::WeightsNotNormalized { node_id, sum } => {
                write!(
                    f,
                    "split node {node_id:?} weights sum to {sum}, expected 1.0"
                )
            }
            Self::EmptyResultAfterSanitize => {
                write!(f, "dock tree became empty after sanitization")
            }
            Self::WorkspaceInvalid(err) => write!(f, "workspace tree invalid: {err}"),
        }
    }
}

impl std::error::Error for DockTreeValidationError {}

impl From<WorkspaceError> for DockTreeValidationError {
    fn from(value: WorkspaceError) -> Self {
        Self::WorkspaceInvalid(value)
    }
}

/// 稳定版本化的分屏停靠树序列化协议信封。
///
/// 通过标准 `serde` 派生支持 JSON 与 RON 无损往返，禁止未知字段以保障协议演进可控。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockTree {
    /// 协议版本号（默认 [`DOCK_TREE_SCHEMA_VERSION`]）。
    #[serde(default = "default_schema_version")]
    pub version: u32,
    /// 停靠布局树根节点。
    pub root: LayoutNode,
}

impl DockTree {
    /// 使用当前协议版本号封装一棵 [`LayoutNode`]。
    #[must_use]
    pub const fn new(root: LayoutNode) -> Self {
        Self {
            version: DOCK_TREE_SCHEMA_VERSION,
            root,
        }
    }

    /// 校验并封装一棵 [`LayoutNode`] 为版本化 [`DockTree`]。
    pub fn from_layout_node(
        root: LayoutNode,
        max_depth: usize,
    ) -> Result<Self, DockTreeValidationError> {
        let tree = Self::new(root);
        tree.validate(max_depth)?;
        Ok(tree)
    }

    /// 按指定最大深度执行严格协议与拓扑不变量校验。
    pub fn validate(&self, max_depth: usize) -> Result<(), DockTreeValidationError> {
        self.validate_with_policy(max_depth, &WorkspacePolicy::default())
    }

    /// 按指定最大深度与工作区策略执行严格校验。
    pub fn validate_with_policy(
        &self,
        max_depth: usize,
        policy: &WorkspacePolicy,
    ) -> Result<(), DockTreeValidationError> {
        if self.version == 0 || self.version > DOCK_TREE_SCHEMA_VERSION {
            return Err(DockTreeValidationError::UnsupportedVersion {
                found: self.version,
                max_supported: DOCK_TREE_SCHEMA_VERSION,
            });
        }
        let effective_max_depth = max_depth.max(1);
        validate_node_structure(&self.root, 0, effective_max_depth)?;
        validate_tree(&self.root, policy)?;
        Ok(())
    }

    /// 严格校验并拆包为 [`LayoutNode`]。
    pub fn into_layout_node_strict(
        self,
        max_depth: usize,
    ) -> Result<LayoutNode, DockTreeValidationError> {
        self.validate(max_depth)?;
        Ok(self.root)
    }

    /// 容错拆包为合法 [`LayoutNode`]，自动对非法权重与超限深度执行确定性兜底修复。
    pub fn into_layout_node_tolerant(
        self,
        config: DockTreeSanitizeConfig,
    ) -> Result<(LayoutNode, DockTreeRepairSummary), DockTreeValidationError> {
        self.into_layout_node_tolerant_with_policy(config, &WorkspacePolicy::default())
    }

    /// 使用自定义 [`WorkspacePolicy`] 执行容错拆包与兜底修复。
    pub fn into_layout_node_tolerant_with_policy(
        self,
        config: DockTreeSanitizeConfig,
        policy: &WorkspacePolicy,
    ) -> Result<(LayoutNode, DockTreeRepairSummary), DockTreeValidationError> {
        if self.version == 0 || self.version > DOCK_TREE_SCHEMA_VERSION {
            return Err(DockTreeValidationError::UnsupportedVersion {
                found: self.version,
                max_supported: DOCK_TREE_SCHEMA_VERSION,
            });
        }
        let max_depth = config.max_depth.max(1);
        let mut summary = DockTreeRepairSummary::default();
        let sanitized = sanitize_node(self.root, 0, max_depth, config.min_weight, &mut summary);
        let normalized = normalize_tree(sanitized, policy)
            .ok_or(DockTreeValidationError::EmptyResultAfterSanitize)?;
        validate_node_structure(&normalized, 0, max_depth)?;
        validate_tree(&normalized, policy)?;
        Ok((normalized, summary))
    }

    /// 递归判断两棵 [`LayoutNode`] 是否拓扑等价（结构、方向、权重容差、槽位顺序与激活槽位一致）。
    #[must_use]
    pub fn topology_equivalent(a: &LayoutNode, b: &LayoutNode, weight_epsilon: f64) -> bool {
        topology_equivalent_inner(a, b, weight_epsilon.max(0.0), 0)
    }
}

fn validate_node_structure(
    node: &LayoutNode,
    depth: usize,
    max_depth: usize,
) -> Result<(), DockTreeValidationError> {
    if depth > max_depth {
        return Err(DockTreeValidationError::MaxDepthExceeded { depth, max_depth });
    }
    match node {
        LayoutNode::TabGroup(group) => {
            for slot in &group.slots {
                if let TabSlotKind::Nested(sub) = &slot.kind {
                    validate_node_structure(sub, depth + 1, max_depth)?;
                }
            }
            Ok(())
        }
        LayoutNode::Split(split) => {
            if split.children.is_empty() {
                return Err(DockTreeValidationError::EmptySplit { node_id: split.id });
            }
            if split.weights.len() != split.children.len() {
                return Err(DockTreeValidationError::WeightCountMismatch {
                    node_id: split.id,
                    children: split.children.len(),
                    weights: split.weights.len(),
                });
            }
            let mut sum = 0.0;
            for (index, &weight) in split.weights.iter().enumerate() {
                if !weight.is_finite() || weight <= 0.0 {
                    return Err(DockTreeValidationError::InvalidWeight {
                        node_id: split.id,
                        index,
                        weight,
                    });
                }
                sum += weight;
            }
            if !sum.is_finite() || (sum - 1.0).abs() > WEIGHT_SUM_EPSILON {
                return Err(DockTreeValidationError::WeightsNotNormalized {
                    node_id: split.id,
                    sum,
                });
            }
            for child in &split.children {
                validate_node_structure(child, depth + 1, max_depth)?;
            }
            Ok(())
        }
    }
}

fn sanitize_node(
    node: LayoutNode,
    depth: usize,
    max_depth: usize,
    min_weight: f64,
    summary: &mut DockTreeRepairSummary,
) -> LayoutNode {
    if depth >= max_depth {
        return flatten_overflow_subtree(node, summary);
    }

    match node {
        LayoutNode::TabGroup(mut group) => {
            for slot in &mut group.slots {
                if let TabSlotKind::Nested(sub) = &mut slot.kind {
                    if depth + 1 >= max_depth {
                        let owned = std::mem::replace(
                            sub.as_mut(),
                            LayoutNode::TabGroup(TabGroupNode::new(group.id, Vec::new())),
                        );
                        *sub.as_mut() = flatten_overflow_subtree(owned, summary);
                    } else {
                        let owned = std::mem::replace(
                            sub.as_mut(),
                            LayoutNode::TabGroup(TabGroupNode::new(group.id, Vec::new())),
                        );
                        *sub.as_mut() =
                            sanitize_node(owned, depth + 1, max_depth, min_weight, summary);
                    }
                }
            }
            LayoutNode::TabGroup(group)
        }
        LayoutNode::Split(mut split) => {
            let child_count = split.children.len();
            if child_count == 0 {
                return LayoutNode::TabGroup(TabGroupNode::new(split.id, Vec::new()));
            }
            let repaired_weights = sanitize_weights(
                &split.weights,
                child_count,
                min_weight,
                &mut summary.clamped_invalid_weights,
                &mut summary.normalized_splits,
            );
            split.weights = repaired_weights;
            split.children = split
                .children
                .into_iter()
                .map(|child| sanitize_node(child, depth + 1, max_depth, min_weight, summary))
                .collect();
            LayoutNode::Split(split)
        }
    }
}

fn sanitize_weights(
    raw: &[f64],
    expected_len: usize,
    min_weight: f64,
    clamped_invalid_weights: &mut usize,
    normalized_splits: &mut usize,
) -> Vec<f64> {
    if expected_len == 0 {
        return Vec::new();
    }

    let mut adjusted = Vec::with_capacity(expected_len);
    let mut needs_normalize = raw.len() != expected_len;
    if raw.len() != expected_len {
        *clamped_invalid_weights += raw.len().abs_diff(expected_len);
    }

    let fallback = (1.0 / expected_len as f64).max(min_weight);
    for idx in 0..expected_len {
        match raw.get(idx).copied() {
            Some(w) if w.is_finite() && w > 0.0 => adjusted.push(w),
            Some(_) => {
                *clamped_invalid_weights += 1;
                needs_normalize = true;
                adjusted.push(fallback);
            }
            None => {
                needs_normalize = true;
                adjusted.push(fallback);
            }
        }
    }

    let sum: f64 = adjusted.iter().sum();
    if !sum.is_finite() || sum <= 0.0 {
        *normalized_splits += 1;
        return vec![1.0 / expected_len as f64; expected_len];
    }

    if needs_normalize || (sum - 1.0).abs() > WEIGHT_SUM_EPSILON {
        *normalized_splits += 1;
        let mut normalized: Vec<f64> = adjusted.into_iter().map(|w| w / sum).collect();
        if let Some((last, prefix)) = normalized.split_last_mut() {
            let prefix_sum: f64 = prefix.iter().sum();
            let remainder = 1.0 - prefix_sum;
            if remainder.is_finite() && remainder > 0.0 {
                *last = remainder;
            }
        }
        return normalized;
    }

    adjusted
}

fn flatten_overflow_subtree(node: LayoutNode, summary: &mut DockTreeRepairSummary) -> LayoutNode {
    // 叶子节点本身无嵌套子树时无需折叠。
    if let LayoutNode::TabGroup(ref group) = node {
        let has_nested = group
            .slots
            .iter()
            .any(|slot| matches!(slot.kind, TabSlotKind::Nested(_)));
        if !has_nested {
            return node;
        }
    }

    summary.flattened_depth_overflows += 1;
    let group_id = first_node_id(&node);
    let mut flat_slots = Vec::new();
    collect_leaf_page_slots(node, &mut flat_slots, 0);
    LayoutNode::TabGroup(TabGroupNode::new(group_id, flat_slots))
}

fn first_node_id(node: &LayoutNode) -> NodeId {
    match node {
        LayoutNode::TabGroup(group) => group.id,
        LayoutNode::Split(split) => split.children.first().map_or(split.id, first_node_id),
    }
}

fn collect_leaf_page_slots(node: LayoutNode, out: &mut Vec<TabSlot>, guard_depth: usize) {
    if guard_depth > MAX_LAYOUT_TREE_DEPTH.saturating_mul(4) {
        return;
    }
    match node {
        LayoutNode::TabGroup(group) => {
            for slot in group.slots {
                match slot.kind {
                    TabSlotKind::Page(_) => out.push(slot),
                    TabSlotKind::Nested(sub) => {
                        collect_leaf_page_slots(*sub, out, guard_depth + 1);
                    }
                }
            }
        }
        LayoutNode::Split(split) => {
            for child in split.children {
                collect_leaf_page_slots(child, out, guard_depth + 1);
            }
        }
    }
}

fn topology_equivalent_inner(
    a: &LayoutNode,
    b: &LayoutNode,
    weight_epsilon: f64,
    depth: usize,
) -> bool {
    if depth > MAX_LAYOUT_TREE_DEPTH {
        return false;
    }
    match (a, b) {
        (LayoutNode::TabGroup(ga), LayoutNode::TabGroup(gb)) => {
            if ga.id != gb.id
                || ga.active_slot != gb.active_slot
                || ga.color_groups != gb.color_groups
                || ga.slots.len() != gb.slots.len()
            {
                return false;
            }
            ga.slots
                .iter()
                .zip(gb.slots.iter())
                .all(|(sa, sb)| slot_equivalent(sa, sb, weight_epsilon, depth))
        }
        (LayoutNode::Split(sa), LayoutNode::Split(sb)) => {
            if sa.id != sb.id
                || sa.orientation != sb.orientation
                || sa.children.len() != sb.children.len()
                || sa.weights.len() != sb.weights.len()
            {
                return false;
            }
            let weights_ok = sa
                .weights
                .iter()
                .zip(sb.weights.iter())
                .all(|(wa, wb)| (wa - wb).abs() <= weight_epsilon);
            if !weights_ok {
                return false;
            }
            sa.children
                .iter()
                .zip(sb.children.iter())
                .all(|(ca, cb)| topology_equivalent_inner(ca, cb, weight_epsilon, depth + 1))
        }
        _ => false,
    }
}

fn slot_equivalent(a: &TabSlot, b: &TabSlot, weight_epsilon: f64, depth: usize) -> bool {
    if a.id != b.id
        || a.pinned != b.pinned
        || a.custom_title != b.custom_title
        || a.color_group_id != b.color_group_id
    {
        return false;
    }
    match (&a.kind, &b.kind) {
        (TabSlotKind::Page(ca), TabSlotKind::Page(cb)) => ca == cb,
        (TabSlotKind::Nested(na), TabSlotKind::Nested(nb)) => {
            topology_equivalent_inner(na, nb, weight_epsilon, depth + 1)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::{ColorGroupId, ContentId, SlotId};
    use crate::tree::{SplitNode, SplitOrientation, TabColorGroup, TabGroupColor};

    fn make_split(
        id: NodeId,
        orientation: SplitOrientation,
        children: Vec<LayoutNode>,
        weights: Vec<f64>,
    ) -> SplitNode {
        SplitNode {
            id,
            orientation,
            children,
            weights,
        }
    }

    fn sample_complex_layout_node() -> LayoutNode {
        let mut left_group = TabGroupNode::new(
            NodeId(1),
            vec![
                TabSlot::pinned_page(SlotId(10), ContentId(100)),
                TabSlot::page(SlotId(11), ContentId(101)),
            ],
        );
        left_group.color_groups.push(TabColorGroup::new(
            ColorGroupId(1),
            "Scene",
            TabGroupColor::Blue,
        ));
        left_group.slots[1].color_group_id = Some(ColorGroupId(1));

        let nested_inner = LayoutNode::Split(make_split(
            NodeId(20),
            SplitOrientation::Horizontal,
            vec![
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId(21),
                    vec![TabSlot::page(SlotId(210), ContentId(201))],
                )),
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId(22),
                    vec![TabSlot::page(SlotId(220), ContentId(202))],
                )),
            ],
            vec![0.4, 0.6],
        ));

        let center_top = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(2),
            vec![
                TabSlot::page(SlotId(12), ContentId(102)),
                TabSlot::nested(SlotId(13), nested_inner, Some("Viewport Pair".to_owned())),
            ],
        ));

        let center_bottom = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(3),
            vec![TabSlot::page(SlotId(14), ContentId(103))],
        ));

        let center_split = LayoutNode::Split(make_split(
            NodeId(4),
            SplitOrientation::Vertical,
            vec![center_top, center_bottom],
            vec![0.72, 0.28],
        ));

        let right_inspector = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(5),
            vec![TabSlot::page(SlotId(15), ContentId(104))],
        ));

        LayoutNode::Split(make_split(
            NodeId(6),
            SplitOrientation::Horizontal,
            vec![
                LayoutNode::TabGroup(left_group),
                center_split,
                right_inspector,
            ],
            vec![0.2, 0.55, 0.25],
        ))
    }

    #[test]
    fn dock_tree_round_trip_preserves_complex_nested_topology() {
        let root = sample_complex_layout_node();
        let dock_tree =
            DockTree::from_layout_node(root.clone(), DEFAULT_DOCK_TREE_MAX_DEPTH).expect("valid");

        let json = serde_json::to_string_pretty(&dock_tree).expect("serialize dock tree");
        let decoded: DockTree = serde_json::from_str(&json).expect("deserialize dock tree");

        assert_eq!(decoded.version, DOCK_TREE_SCHEMA_VERSION);
        let restored = decoded
            .into_layout_node_strict(DEFAULT_DOCK_TREE_MAX_DEPTH)
            .expect("strict decode valid");
        assert!(DockTree::topology_equivalent(
            &root,
            &restored,
            WEIGHT_SUM_EPSILON
        ));
    }

    #[test]
    fn dock_tree_rejects_invalid_weights_strictly_and_normalizes_tolerantly() {
        let malformed = LayoutNode::Split(SplitNode {
            id: NodeId(100),
            orientation: SplitOrientation::Horizontal,
            children: vec![
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId(101),
                    vec![TabSlot::page(SlotId(1), ContentId(1))],
                )),
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId(102),
                    vec![TabSlot::page(SlotId(2), ContentId(2))],
                )),
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId(103),
                    vec![TabSlot::page(SlotId(3), ContentId(3))],
                )),
            ],
            weights: vec![-2.0, 0.0, 3.0],
        });

        let dock = DockTree::new(malformed);
        let err = dock
            .validate(DEFAULT_DOCK_TREE_MAX_DEPTH)
            .expect_err("negative weight must fail strict validation");
        assert!(matches!(
            err,
            DockTreeValidationError::InvalidWeight { index: 0, .. }
        ));

        let (repaired, summary) = dock
            .into_layout_node_tolerant(DockTreeSanitizeConfig::default())
            .expect("tolerant recovery must succeed");
        assert_eq!(summary.normalized_splits, 1);
        assert_eq!(summary.clamped_invalid_weights, 2);
        assert_eq!(summary.flattened_depth_overflows, 0);

        let LayoutNode::Split(split) = repaired else {
            panic!("expected split root after repair");
        };
        assert_eq!(split.weights.len(), 3);
        assert!(split.weights.iter().all(|w| w.is_finite() && *w > 0.0));
        let sum: f64 = split.weights.iter().sum();
        assert!((sum - 1.0).abs() <= WEIGHT_SUM_EPSILON);
    }

    #[test]
    fn dock_tree_rejects_excessive_depth_strictly_and_flattens_tolerantly() {
        // 构造深度为 5 的嵌套分屏树（超过 max_depth = 2）。
        let mut node = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(1),
            vec![TabSlot::page(SlotId(1), ContentId(1))],
        ));
        for level in 0..5u64 {
            let orientation = if level % 2 == 0 {
                SplitOrientation::Horizontal
            } else {
                SplitOrientation::Vertical
            };
            let sibling = LayoutNode::TabGroup(TabGroupNode::new(
                NodeId(10 + level),
                vec![TabSlot::page(SlotId(10 + level), ContentId(10 + level))],
            ));
            node = LayoutNode::Split(make_split(
                NodeId(100 + level),
                orientation,
                vec![node, sibling],
                vec![0.5, 0.5],
            ));
        }

        let dock = DockTree::new(node);
        let err = dock
            .validate(2)
            .expect_err("deep tree must exceed max_depth = 2");
        assert!(matches!(
            err,
            DockTreeValidationError::MaxDepthExceeded { max_depth: 2, .. }
        ));

        let (repaired, summary) = dock
            .into_layout_node_tolerant(DockTreeSanitizeConfig::default().with_max_depth(2))
            .expect("tolerant depth cap must recover valid tree");
        assert!(summary.flattened_depth_overflows >= 1);

        // 修复后的树在 max_depth = 2 下必须通过严格校验，且保留全部 6 个叶子页面内容。
        DockTree::from_layout_node(repaired.clone(), 2).expect("repaired tree passes strict check");
        let content_ids = repaired.collect_content_ids();
        assert_eq!(content_ids.len(), 6);
    }

    #[test]
    fn dock_tree_rejects_unsupported_version_and_unknown_fields() {
        let root = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(1),
            vec![TabSlot::page(SlotId(1), ContentId(1))],
        ));
        let mut dock = DockTree::new(root);
        dock.version = DOCK_TREE_SCHEMA_VERSION + 1;
        assert!(matches!(
            dock.validate(DEFAULT_DOCK_TREE_MAX_DEPTH),
            Err(DockTreeValidationError::UnsupportedVersion { .. })
        ));

        let raw_unknown = r#"{"version":1,"root":{"TabGroup":{"id":1,"slots":[],"active_slot":null}},"extra_field":true}"#;
        let parsed: Result<DockTree, _> = serde_json::from_str(raw_unknown);
        assert!(parsed.is_err(), "unknown fields must be rejected");
    }
}
