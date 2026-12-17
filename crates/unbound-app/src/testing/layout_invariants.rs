//! 无头布局越界与文本裁剪不变量断言器（L2 跨仓回归门禁）。
//!
//! 用于在无头测试宿主（[`AppRuntime`] / [`crate::testing::HeadlessTestHarness`]）的单帧结果上
//! 确定性校验以下三类不变量：
//! 1. 所有可见子控件右边界不超过所属设置卡片内容区右边界；
//! 2. 同一父容器下的可见流式兄弟节点无非预期几何重叠；
//! 3. 所有文本输入家族（`TextInput` / `SearchBox` / `PathPicker`）字形图元均绑定非 `CLIP_NONE` 裁剪节点。

use core::fmt;

use accesskit::Role;
use unbound_abi::{NodeFlags, Position};
use unbound_gpu::data::{CLIP_NONE, GpuPrimitiveInstance, PrimType};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_world::{NodeData, NodeId, UiWorld};

use crate::{AppRuntime, Application};

/// 无头布局越界与文本裁剪不变量检查配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutInvariantConfig {
    /// 允许的子像素舍入/像素对齐容差（逻辑像素，默认 `1.0`）。
    pub tolerance_px: f32,
    /// 是否校验设置卡片内可见子控件右边界不超出卡片内容区。
    pub check_card_right_overflow: bool,
    /// 是否校验同级流式兄弟节点无非预期几何重叠。
    pub check_sibling_overlap: bool,
    /// 是否校验文本输入家族（`TextInput` / `SearchBox` / `PathPicker`）字形图元均绑定非 `CLIP_NONE` 裁剪节点。
    pub check_text_input_glyph_clip: bool,
    /// 是否校验分节间距契约（Win11 `32px`/Hero `14px`、通用格式塔接近律及双卡夹裸文本贴卡）。
    pub check_section_spacing: bool,
    /// 是否校验展开态 `Select` 下拉弹层宽度防截断且不超出视口边界。
    pub check_select_popup_bounds: bool,
}

impl Default for LayoutInvariantConfig {
    fn default() -> Self {
        Self {
            tolerance_px: 1.0,
            check_card_right_overflow: true,
            check_sibling_overlap: true,
            check_text_input_glyph_clip: true,
            check_section_spacing: true,
            check_select_popup_bounds: true,
        }
    }
}

/// 单条无头布局或文本裁剪不变量违例记录。
#[derive(Clone, Debug, PartialEq)]
pub enum LayoutViolation {
    /// 可见子控件右边界超出所属设置卡片的内容区右边界。
    CardRightEdgeOverflow {
        card_key: u64,
        child_key: u64,
        child_right: f32,
        card_content_right: f32,
        overflow_px: f32,
    },
    /// 同一父容器下两个可见流式兄弟节点发生非预期几何重叠。
    SiblingOverlap {
        parent_key: u64,
        first_key: u64,
        second_key: u64,
        overlap_x: f32,
        overlap_y: f32,
    },
    /// 文本输入家族控件内存在未绑定裁剪（`clip_idx == CLIP_NONE`）的字形图元。
    UnclippedTextInputGlyph {
        input_key: u64,
        primitive_index: usize,
        glyph_rect: Rect,
        input_rect: Rect,
    },
    /// 分节容器违反首节零多余顶距、Win11 跨节/Hero 间距契约或格式塔接近律。
    SectionSpacingViolation {
        parent_key: u64,
        section_key: u64,
        reason: String,
        actual_px: f32,
        expected_min_px: f32,
    },
    /// 双设置卡片之间直接夹带裸文本节点且上距小于等于下距（高置信“标题贴上卡”违例）。
    NakedSectionHeaderSticking {
        parent_key: u64,
        header_key: u64,
        prev_card_key: u64,
        next_card_key: u64,
        gap_above: f32,
        gap_below: f32,
    },
    /// 展开态 `Select` 下拉弹层越出当前逻辑视口边界。
    SelectPopupOutOfViewport {
        popup_key: u64,
        popup_rect: Rect,
        viewport: Vec2,
    },
    /// 展开态 `Select` 下拉弹层宽度不足以容纳最长选项文本（发生截断）。
    SelectPopupOptionTruncated {
        popup_key: u64,
        option_key: u64,
        option_label: String,
        popup_width: f32,
        required_min_width: f32,
    },
}

impl fmt::Display for LayoutViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CardRightEdgeOverflow {
                card_key,
                child_key,
                child_right,
                card_content_right,
                overflow_px,
            } => write!(
                f,
                "CardRightEdgeOverflow(card=0x{card_key:x}, child=0x{child_key:x}, \
                 child_right={child_right:.2}, card_content_right={card_content_right:.2}, \
                 overflow_px={overflow_px:.2})"
            ),
            Self::SiblingOverlap {
                parent_key,
                first_key,
                second_key,
                overlap_x,
                overlap_y,
            } => write!(
                f,
                "SiblingOverlap(parent=0x{parent_key:x}, first=0x{first_key:x}, \
                 second=0x{second_key:x}, overlap_x={overlap_x:.2}, overlap_y={overlap_y:.2})"
            ),
            Self::UnclippedTextInputGlyph {
                input_key,
                primitive_index,
                glyph_rect,
                input_rect,
            } => write!(
                f,
                "UnclippedTextInputGlyph(input=0x{input_key:x}, prim_idx={primitive_index}, \
                 glyph=({:.2},{:.2},{:.2}x{:.2}), input_rect=({:.2},{:.2},{:.2}x{:.2}))",
                glyph_rect.origin.x,
                glyph_rect.origin.y,
                glyph_rect.size.x,
                glyph_rect.size.y,
                input_rect.origin.x,
                input_rect.origin.y,
                input_rect.size.x,
                input_rect.size.y,
            ),
            Self::SectionSpacingViolation {
                parent_key,
                section_key,
                reason,
                actual_px,
                expected_min_px,
            } => write!(
                f,
                "SectionSpacingViolation(parent=0x{parent_key:x}, section=0x{section_key:x}, actual_px={actual_px:.2}, expected_min_px={expected_min_px:.2}, reason={reason})"
            ),
            Self::NakedSectionHeaderSticking {
                parent_key,
                header_key,
                prev_card_key,
                next_card_key,
                gap_above,
                gap_below,
            } => write!(
                f,
                "NakedSectionHeaderSticking(parent=0x{parent_key:x}, header=0x{header_key:x}, prev_card=0x{prev_card_key:x}, next_card=0x{next_card_key:x}, gap_above={gap_above:.2}, gap_below={gap_below:.2})"
            ),
            Self::SelectPopupOutOfViewport {
                popup_key,
                popup_rect,
                viewport,
            } => write!(
                f,
                "SelectPopupOutOfViewport(popup=0x{popup_key:x}, rect=({:.2},{:.2},{:.2}x{:.2}), viewport=({:.2}x{:.2}))",
                popup_rect.origin.x,
                popup_rect.origin.y,
                popup_rect.size.x,
                popup_rect.size.y,
                viewport.x,
                viewport.y,
            ),
            Self::SelectPopupOptionTruncated {
                popup_key,
                option_key,
                option_label,
                popup_width,
                required_min_width,
            } => write!(
                f,
                "SelectPopupOptionTruncated(popup=0x{popup_key:x}, option=0x{option_key:x}, label={option_label:?}, popup_width={popup_width:.2}, required_min_width={required_min_width:.2})"
            ),
        }
    }
}

/// 单帧无头布局与文本裁剪不变量检查报告。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutInvariantReport {
    /// 检测到的全部违例条目（为空表示完全通过）。
    pub violations: Vec<LayoutViolation>,
    /// 本次参与检查的设置卡片数量。
    pub checked_cards: usize,
    /// 本次参与检查的文本输入家族控件数量。
    pub checked_text_inputs: usize,
    /// 本次参与检查的展开态 `Select` 下拉弹层数量。
    pub checked_select_popups: usize,
}

impl LayoutInvariantReport {
    /// 是否零违例通过。
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.violations.is_empty()
    }

    /// 若存在任意违例，则格式化明细并 panic。
    pub fn assert_ok(&self) {
        if !self.violations.is_empty() {
            let mut msg = format!(
                "headless layout invariant check failed with {} violation(s) \
                 (checked_cards={}, checked_text_inputs={}, checked_select_popups={}):",
                self.violations.len(),
                self.checked_cards,
                self.checked_text_inputs,
                self.checked_select_popups,
            );
            for (idx, violation) in self.violations.iter().enumerate() {
                use core::fmt::Write as _;
                let _ = write!(msg, "\n  [{}] {}", idx + 1, violation);
            }
            panic!("{msg}");
        }
    }
}

/// 判断节点是否为绝对定位或 Portal 根浮层节点。
#[inline]
fn is_absolute_or_portal(node: &NodeData) -> bool {
    node.desc.position == Position::Absolute as u8 || node.desc.has(NodeFlags::PORTAL_ROOT)
}

/// 判断节点是否为可见、非零尺寸的常规流式节点。
#[inline]
fn is_flow_visible(node: &NodeData) -> bool {
    node.is_visible()
        && !is_absolute_or_portal(node)
        && node.world_rect.size.x > 0.5
        && node.world_rect.size.y > 0.5
}

/// 判断节点是否存在隐藏或零尺寸折叠的祖先（根节点除外）。
fn has_invisible_or_collapsed_ancestor(world: &UiWorld, id: NodeId) -> bool {
    let root = world.root();
    for anc_id in world.ancestors(id).skip(1) {
        if anc_id == root {
            break;
        }
        let Some(anc) = world.get(anc_id) else {
            return true;
        };
        if !anc.is_visible() || anc.world_rect.size.x <= 0.5 || anc.world_rect.size.y <= 0.5 {
            return true;
        }
    }
    false
}

/// 获取节点确定性 `debug_meta.role_name`。
#[inline]
fn node_role_name(world: &UiWorld, id: NodeId) -> Option<&str> {
    world
        .debug_meta(id)
        .and_then(|meta| meta.role_name.as_deref())
}

/// 判断节点是否存在设置卡片容器祖先（避免穿透卡片内部误报）。
fn has_settings_card_ancestor(world: &UiWorld, id: NodeId) -> bool {
    let root = world.root();
    for anc_id in world.ancestors(id).skip(1) {
        if anc_id == root {
            break;
        }
        if let Some(anc) = world.get(anc_id) {
            if is_settings_card_container(world, anc_id, anc) {
                return true;
            }
        }
    }
    false
}

/// 判断节点是否为独立的非交互纯文本节点（不含子节点、无填充描边、非交互控件）。
fn is_standalone_text_node(world: &UiWorld, id: NodeId, node: &NodeData) -> bool {
    world.child_count(id) == 0
        && world.text(id).is_some_and(|t| !t.trim().is_empty())
        && !node.desc.has(NodeFlags::INTERACTIVE)
        && node.desc.border_width <= 0.0
        && node.desc.fill == 0
}

/// 判断节点是否为设置卡片容器（`SettingsCard` / `SettingsExpander` / 带卡片描边的容器节点）。
fn is_settings_card_container(world: &UiWorld, id: NodeId, node: &NodeData) -> bool {
    if world.child_count(id) == 0 || is_absolute_or_portal(node) {
        return false;
    }
    let has_card_meta = world.debug_meta(id).is_some_and(|meta| {
        matches!(
            meta.role_name.as_deref(),
            Some("SettingsCard" | "SettingsExpander")
        )
    });
    if has_card_meta {
        return true;
    }
    let card_border = u32::from(Token::CARD_BORDER.raw());
    let card_border_hover = u32::from(Token::CARD_BORDER_HOVER.raw());
    node.desc.border_width > 0.0
        && (node.desc.border_color == card_border || node.desc.border_color == card_border_hover)
}

/// 纯数据级校验：验证给定文本输入区域内的全部字形图元均绑定非 `CLIP_NONE` 裁剪节点。
#[must_use]
pub fn check_text_input_glyph_clips(
    input_rects: &[(u64, Rect)],
    primitives: &[GpuPrimitiveInstance],
    tolerance_px: f32,
) -> Vec<LayoutViolation> {
    let tol = tolerance_px.max(0.0);
    let mut violations = Vec::new();
    if input_rects.is_empty() {
        return violations;
    }
    for (prim_idx, prim) in primitives.iter().enumerate() {
        if !matches!(prim.prim_type(), PrimType::Glyph | PrimType::GlyphColor) {
            continue;
        }
        if prim.chunk_id != [0, 0] || prim.clip_idx != CLIP_NONE {
            continue;
        }
        let glyph_rect = Rect::new(
            prim.local_pos[0],
            prim.local_pos[1],
            prim.size[0],
            prim.size[1],
        );
        if glyph_rect.size.x <= 0.0 || glyph_rect.size.y <= 0.0 {
            continue;
        }
        for &(input_key, input_rect) in input_rects {
            if input_rect.size.x <= 0.5 || input_rect.size.y <= 0.5 {
                continue;
            }
            let overlaps_x = glyph_rect.max().x > input_rect.origin.x + tol
                && glyph_rect.origin.x < input_rect.max().x - tol;
            let overlaps_y = glyph_rect.max().y > input_rect.origin.y + tol
                && glyph_rect.origin.y < input_rect.max().y - tol;
            if overlaps_x && overlaps_y {
                violations.push(LayoutViolation::UnclippedTextInputGlyph {
                    input_key,
                    primitive_index: prim_idx,
                    glyph_rect,
                    input_rect,
                });
                break;
            }
        }
    }
    violations
}

/// 对无头运行时当前帧执行可配置的布局越界、兄弟重叠与文本裁剪不变量检查。
#[must_use]
pub fn check_headless_layout_invariants_with_config<A: Application>(
    rt: &AppRuntime<A>,
    config: LayoutInvariantConfig,
) -> LayoutInvariantReport {
    let tol = config.tolerance_px.max(0.0);
    let world = rt.world();
    let root = world.root();
    let mut report = LayoutInvariantReport::default();

    // 1. 检查设置卡片内可见子控件右边界不超过卡片内容区。
    if config.check_card_right_overflow {
        for card_id in world.walk(root) {
            let Some(card_node) = world.get(card_id) else {
                continue;
            };
            if !is_settings_card_container(world, card_id, card_node)
                || !is_flow_visible(card_node)
                || has_invisible_or_collapsed_ancestor(world, card_id)
            {
                continue;
            }
            report.checked_cards += 1;
            let card_content_right = card_node.world_rect.max().x
                - card_node.desc.border_width
                - card_node.desc.padding.right;

            let mut stack: Vec<NodeId> = world.children(card_id).collect();
            while let Some(child_id) = stack.pop() {
                let Some(child_node) = world.get(child_id) else {
                    continue;
                };
                if !is_flow_visible(child_node) {
                    continue;
                }
                let child_right = child_node.world_rect.max().x;
                let overflow_px = child_right - card_content_right;
                if overflow_px > tol {
                    report
                        .violations
                        .push(LayoutViolation::CardRightEdgeOverflow {
                            card_key: card_node.desc.key,
                            child_key: child_node.desc.key,
                            child_right,
                            card_content_right,
                            overflow_px,
                        });
                }
                // 遇到独立滚动视口后停止向下穿透，避免将合法滚动内容误判为越界。
                if !child_node.desc.has(NodeFlags::SCROLL_X)
                    && !child_node.desc.has(NodeFlags::SCROLL_Y)
                {
                    stack.extend(world.children(child_id));
                }
            }
        }
    }

    // 2. 检查同级可见流式兄弟节点无非预期几何重叠。
    if config.check_sibling_overlap {
        for parent_id in world.walk(root) {
            let Some(parent_node) = world.get(parent_id) else {
                continue;
            };
            if parent_id != root
                && (!is_flow_visible(parent_node)
                    || has_invisible_or_collapsed_ancestor(world, parent_id))
            {
                continue;
            }
            let flow_children: Vec<(u64, Rect, bool)> = world
                .children(parent_id)
                .filter_map(|cid| {
                    let c = world.get(cid)?;
                    if !is_flow_visible(c) {
                        return None;
                    }
                    let m = c.desc.margin;
                    let has_neg_margin =
                        m.left < 0.0 || m.right < 0.0 || m.top < 0.0 || m.bottom < 0.0;
                    Some((c.desc.key, c.world_rect, has_neg_margin))
                })
                .collect();
            for i in 0..flow_children.len() {
                for j in (i + 1)..flow_children.len() {
                    if flow_children[i].2 || flow_children[j].2 {
                        continue;
                    }
                    let a = flow_children[i].1;
                    let b = flow_children[j].1;
                    let overlap_x = a.max().x.min(b.max().x) - a.origin.x.max(b.origin.x);
                    let overlap_y = a.max().y.min(b.max().y) - a.origin.y.max(b.origin.y);
                    if overlap_x > tol && overlap_y > tol {
                        report.violations.push(LayoutViolation::SiblingOverlap {
                            parent_key: parent_node.desc.key,
                            first_key: flow_children[i].0,
                            second_key: flow_children[j].0,
                            overlap_x,
                            overlap_y,
                        });
                    }
                }
            }
        }
    }

    // 3. 检查文本输入家族（TextInput / SearchBox / PathPicker）字形图元均绑定非 CLIP_NONE 裁剪节点。
    if config.check_text_input_glyph_clip {
        let mut input_rects = Vec::new();
        for id in world.walk(root) {
            let Some(node) = world.get(id) else {
                continue;
            };
            if !node.is_visible()
                || node.world_rect.size.x <= 0.5
                || node.world_rect.size.y <= 0.5
                || has_invisible_or_collapsed_ancestor(world, id)
            {
                continue;
            }
            let is_debug_input = world.debug_meta(id).is_some_and(|meta| {
                matches!(meta.role_name.as_deref(), Some("TextInput" | "SearchBox"))
            });
            let is_a11y_input = node.desc.key != 0
                && rt.semantics().get(node.desc.key).is_some_and(|a11y| {
                    matches!(
                        a11y.role,
                        Role::TextInput | Role::SearchInput | Role::Search
                    )
                });
            if is_debug_input || is_a11y_input {
                input_rects.push((node.desc.key, node.world_rect));
            }
        }
        report.checked_text_inputs = input_rects.len();
        report.violations.extend(check_text_input_glyph_clips(
            &input_rects,
            rt.host_primitives(),
            tol,
        ));
    }

    // 4. 检查分节间距契约（首节零多余顶距、Win11 32px/Hero 14px、通用格式塔接近律与双卡夹裸文本贴卡）。
    if config.check_section_spacing {
        for parent_id in world.walk(root) {
            let Some(parent_node) = world.get(parent_id) else {
                continue;
            };
            if parent_id != root
                && (!is_flow_visible(parent_node)
                    || has_invisible_or_collapsed_ancestor(world, parent_id))
            {
                continue;
            }

            let flow_children: Vec<(NodeId, &NodeData)> = world
                .children(parent_id)
                .filter_map(|cid| {
                    let c = world.get(cid)?;
                    if !is_flow_visible(c) {
                        return None;
                    }
                    Some((cid, c))
                })
                .collect();

            if flow_children.is_empty() {
                continue;
            }

            // 4.1 首节零多余顶距检查（禁止在首个 SettingsSection / ContentSection 上附加多余 margin.top 或 padding.top）。
            let (first_id, first_node) = flow_children[0];
            if matches!(
                node_role_name(world, first_id),
                Some("SettingsSection" | "ContentSection")
            ) {
                if first_node.desc.margin.top > tol {
                    report
                        .violations
                        .push(LayoutViolation::SectionSpacingViolation {
                            parent_key: parent_node.desc.key,
                            section_key: first_node.desc.key,
                            reason: "first section must not carry spurious top margin".to_owned(),
                            actual_px: first_node.desc.margin.top,
                            expected_min_px: 0.0,
                        });
                }
                if first_node.desc.padding.top > tol {
                    report
                        .violations
                        .push(LayoutViolation::SectionSpacingViolation {
                            parent_key: parent_node.desc.key,
                            section_key: first_node.desc.key,
                            reason: "first section must not carry spurious top padding".to_owned(),
                            actual_px: first_node.desc.padding.top,
                            expected_min_px: 0.0,
                        });
                }
            }

            // 4.2 非首节跨节间距与格式塔接近律检查。
            for idx in 1..flow_children.len() {
                let (prev_id, prev_node) = flow_children[idx - 1];
                let (cur_id, cur_node) = flow_children[idx];
                if cur_node.world_rect.origin.y + tol < prev_node.world_rect.max().y {
                    continue;
                }
                let cur_role = node_role_name(world, cur_id);
                if !matches!(cur_role, Some("SettingsSection" | "ContentSection")) {
                    continue;
                }

                let is_after_update_hero =
                    node_role_name(world, prev_id) == Some("SettingsUpdateHero");
                let raw_gap = cur_node.world_rect.origin.y - prev_node.world_rect.max().y;
                let gap_above = if is_after_update_hero {
                    raw_gap + prev_node.desc.padding.bottom
                } else {
                    raw_gap
                };

                let mut reported_for_section = false;
                if cur_role == Some("SettingsSection") {
                    let expected_min = if is_after_update_hero {
                        unbound_theme::typography::geometry::SETTINGS_UPDATE_HERO_BOTTOM_GAP
                    } else {
                        unbound_theme::typography::geometry::SETTINGS_SECTION_GAP
                    };
                    if gap_above + tol < expected_min {
                        report.violations.push(LayoutViolation::SectionSpacingViolation {
                            parent_key: parent_node.desc.key,
                            section_key: cur_node.desc.key,
                            reason: if is_after_update_hero {
                                "SettingsSection below SettingsUpdateHero violates 14px bottom gap contract"
                                    .to_owned()
                            } else {
                                "SettingsSection violates Win11 32px section gap contract"
                                    .to_owned()
                            },
                            actual_px: gap_above,
                            expected_min_px: expected_min,
                        });
                        reported_for_section = true;
                    }
                }

                if !reported_for_section {
                    let sec_children: Vec<(NodeId, &NodeData)> = world
                        .children(cur_id)
                        .filter_map(|cid| {
                            let c = world.get(cid)?;
                            is_flow_visible(c).then_some((cid, c))
                        })
                        .collect();
                    if let Some(h_idx) = sec_children
                        .iter()
                        .position(|&(cid, _)| node_role_name(world, cid) == Some("SectionHeader"))
                    {
                        if let Some(&(_, body_node)) = sec_children.get(h_idx + 1) {
                            let header_node = sec_children[h_idx].1;
                            let header_to_body_gap = (body_node.world_rect.origin.y
                                - header_node.world_rect.max().y)
                                .max(0.0);
                            let min_ratio_gap = header_to_body_gap * 1.5;
                            if gap_above + tol < min_ratio_gap
                                || gap_above <= header_to_body_gap + tol
                            {
                                report.violations.push(LayoutViolation::SectionSpacingViolation {
                                    parent_key: parent_node.desc.key,
                                    section_key: cur_node.desc.key,
                                    reason: format!(
                                        "section violates Gestalt proximity (gap_above={gap_above:.2}px vs header_to_body_gap={header_to_body_gap:.2}px)"
                                    ),
                                    actual_px: gap_above,
                                    expected_min_px: min_ratio_gap,
                                });
                            }
                        }
                    }
                }
            }

            // 4.3 高置信兜底：同父列内双设置卡之间夹带裸文本且 gap_above <= gap_below + tol（绝不穿透卡片内部）。
            if parent_id == root
                || (!is_settings_card_container(world, parent_id, parent_node)
                    && !has_settings_card_ancestor(world, parent_id))
            {
                for idx in 1..flow_children.len().saturating_sub(1) {
                    let (prev_id, prev_node) = flow_children[idx - 1];
                    let (cur_id, cur_node) = flow_children[idx];
                    let (next_id, next_node) = flow_children[idx + 1];
                    if cur_node.world_rect.origin.y + tol < prev_node.world_rect.max().y
                        || next_node.world_rect.origin.y + tol < cur_node.world_rect.max().y
                    {
                        continue;
                    }
                    if is_settings_card_container(world, prev_id, prev_node)
                        && is_settings_card_container(world, next_id, next_node)
                        && is_standalone_text_node(world, cur_id, cur_node)
                    {
                        let gap_above = cur_node.world_rect.origin.y - prev_node.world_rect.max().y;
                        let gap_below = next_node.world_rect.origin.y - cur_node.world_rect.max().y;
                        if gap_above <= gap_below + tol {
                            report
                                .violations
                                .push(LayoutViolation::NakedSectionHeaderSticking {
                                    parent_key: parent_node.desc.key,
                                    header_key: cur_node.desc.key,
                                    prev_card_key: prev_node.desc.key,
                                    next_card_key: next_node.desc.key,
                                    gap_above,
                                    gap_below,
                                });
                        }
                    }
                }
            }
        }
    }

    // 5. 检查展开态 `Select` 下拉弹层宽度防截断且不超视口边界。
    if config.check_select_popup_bounds {
        let viewport = rt.ctx.viewport;
        let font_scale = if rt.ctx.font_scale.is_finite() && rt.ctx.font_scale > 0.0 {
            rt.ctx.font_scale
        } else {
            1.0
        };
        let max_viewport_w =
            (viewport.x - 2.0 * unbound_widgets::select::SELECT_POPUP_MARGIN).max(0.0);
        let horizontal_inset = (unbound_widgets::select::SELECT_HIGHLIGHT_INSET_X
            + unbound_widgets::select::SELECT_TEXT_INSET)
            * 2.0;

        for popup_id in world.walk(root) {
            let Some(popup_node) = world.get(popup_id) else {
                continue;
            };
            if !popup_node.is_visible()
                || !popup_node.desc.has(NodeFlags::PORTAL_ROOT)
                || popup_node.world_rect.size.x <= 0.5
                || popup_node.world_rect.size.y <= 0.5
            {
                continue;
            }
            let popup_key = popup_node.desc.key;
            let is_listbox = popup_key != 0
                && rt
                    .semantics()
                    .get(popup_key)
                    .is_some_and(|a11y| a11y.role == Role::ListBox);
            let tracked = rt
                .active_select_popups
                .iter()
                .find(|entry| entry.popup_key == popup_key);
            if !is_listbox && tracked.is_none() {
                continue;
            }

            report.checked_select_popups += 1;
            let popup_rect = popup_node.world_rect;

            if viewport.x > 0.5
                && viewport.y > 0.5
                && (popup_rect.origin.x < -tol
                    || popup_rect.origin.y < -tol
                    || popup_rect.max().x > viewport.x + tol
                    || popup_rect.max().y > viewport.y + tol)
            {
                report
                    .violations
                    .push(LayoutViolation::SelectPopupOutOfViewport {
                        popup_key,
                        popup_rect,
                        viewport,
                    });
            }

            // 收集弹层内全部可见选项（用于定位最长选项键与文案，或在合成测试中估算最小宽度）。
            let mut longest_option: Option<(u64, String, f32)> = None;
            let mut stack: Vec<NodeId> = world.children(popup_id).collect();
            while let Some(cid) = stack.pop() {
                let Some(cnode) = world.get(cid) else {
                    continue;
                };
                if !cnode.is_visible() {
                    continue;
                }
                if cnode.desc.key != 0
                    && let Some(a11y) = rt.semantics().get(cnode.desc.key)
                    && a11y.role == Role::ListBoxOption
                    && !a11y.label.trim().is_empty()
                {
                    let est_w = estimate_select_option_text_width(&a11y.label, 14.0 * font_scale);
                    if longest_option
                        .as_ref()
                        .is_none_or(|(_, _, prev_w)| est_w > *prev_w)
                    {
                        longest_option = Some((cnode.desc.key, a11y.label.clone(), est_w));
                    }
                }
                stack.extend(world.children(cid));
            }

            if let Some(entry) = tracked {
                let required = if max_viewport_w > 0.0 {
                    entry.required_min_width.min(max_viewport_w)
                } else {
                    entry.required_min_width
                };
                if popup_rect.width() + tol < required {
                    let (option_key, option_label) =
                        longest_option.map_or((popup_key, String::new()), |(k, l, _)| (k, l));
                    report
                        .violations
                        .push(LayoutViolation::SelectPopupOptionTruncated {
                            popup_key,
                            option_key,
                            option_label,
                            popup_width: popup_rect.width(),
                            required_min_width: required,
                        });
                }
            } else if let Some((option_key, option_label, est_text_w)) = longest_option {
                let raw_required = est_text_w.ceil() + horizontal_inset;
                let required = if max_viewport_w > 0.0 {
                    raw_required.min(max_viewport_w)
                } else {
                    raw_required
                };
                if popup_rect.width() + tol < required {
                    report
                        .violations
                        .push(LayoutViolation::SelectPopupOptionTruncated {
                            popup_key,
                            option_key,
                            option_label,
                            popup_width: popup_rect.width(),
                            required_min_width: required,
                        });
                }
            }
        }
    }

    report
}

/// 为合成 `Role::ListBoxOption` 节点提供保守的文本最小宽度估算（逻辑像素）。
fn estimate_select_option_text_width(label: &str, font_size: f32) -> f32 {
    label
        .chars()
        .map(|ch| {
            if ch.is_ascii_whitespace() {
                font_size * 0.28
            } else if ch.is_ascii() {
                font_size * 0.52
            } else {
                font_size * 0.95
            }
        })
        .sum()
}

/// 使用默认配置检查无头运行时当前帧的布局与文本裁剪不变量。
#[must_use]
pub fn check_headless_layout_invariants<A: Application>(
    rt: &AppRuntime<A>,
) -> LayoutInvariantReport {
    check_headless_layout_invariants_with_config(rt, LayoutInvariantConfig::default())
}

/// 使用默认配置断言无头运行时当前帧满足全部布局与文本裁剪不变量。
pub fn assert_headless_layout_invariants<A: Application>(rt: &AppRuntime<A>) {
    check_headless_layout_invariants(rt).assert_ok();
}

/// 使用指定配置断言无头运行时当前帧满足布局与文本裁剪不变量。
pub fn assert_headless_layout_invariants_with_config<A: Application>(
    rt: &AppRuntime<A>,
    config: LayoutInvariantConfig,
) {
    check_headless_layout_invariants_with_config(rt, config).assert_ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::HeadlessTestHarness;
    use crate::{AppContext, AppEvent, DirtyFlags, EventOutcome, ViewBuilder};
    use unbound_abi::{Dim, RawNodeDesc};
    use unbound_gpu::data::BlendMode;
    use unbound_icons::FluentIcon;
    use unbound_widgets::{ButtonDesc, SearchBoxDesc, SettingsIconSlot};

    fn synthetic_glyph_prim(rect: Rect, clip_idx: u32) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [rect.origin.x, rect.origin.y],
            size: [rect.size.x, rect.size.y],
            clip_idx,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Glyph,
                BlendMode::Normal,
                0,
            ),
            ..GpuPrimitiveInstance::default()
        }
    }

    #[test]
    fn layout_invariants_pass_for_valid_settings_cards_and_clipped_glyphs() {
        struct ValidSettingsApp;
        impl Application for ValidSettingsApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_page(1, |page| {
                    page.section(2, "Storage", |sec| {
                        sec.card(
                            10,
                            SettingsIconSlot::fluent(FluentIcon::Folder),
                            "Cache directory",
                            "Local cache path",
                            |r, k| {
                                r.button(crate::mix_key(k, 1), ButtonDesc::label("Open"));
                            },
                        );
                        sec.full_width_card_with_action(
                            20,
                            SettingsIconSlot::fluent(FluentIcon::Drive),
                            "Library folder",
                            "Select root directory",
                            |r, k| {
                                r.button(crate::mix_key(k, 1), ButtonDesc::label("Probe"));
                            },
                            |slot, k| {
                                slot.button(crate::mix_key(k, 2), ButtonDesc::label("Browse..."));
                            },
                        );
                    });
                });
            }
        }

        let mut harness = HeadlessTestHarness::new(ValidSettingsApp, 640, 480);
        let _ = harness.step_frame(0.0);
        let report = harness.check_layout_invariants();
        assert!(
            report.is_ok(),
            "unexpected violations: {:?}",
            report.violations
        );
        assert!(report.checked_cards >= 2);

        // 正例：已绑定局部裁剪节点（clip_idx != CLIP_NONE）的文本输入字形通过校验。
        let input_rect = Rect::new(40.0, 100.0, 260.0, 32.0);
        let clipped = [synthetic_glyph_prim(Rect::new(48.0, 108.0, 8.0, 14.0), 1)];
        let glyph_violations = check_text_input_glyph_clips(&[(99, input_rect)], &clipped, 1.0);
        assert!(glyph_violations.is_empty());
    }

    #[test]
    fn layout_invariants_detect_card_right_edge_overflow() {
        struct OverflowCardApp;
        impl Application for OverflowCardApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_card(100, |card| {
                    card.custom_row(101, |row| {
                        // 故意塞入超宽固定节点，模拟右侧越界回归。
                        let mut wide = RawNodeDesc::container()
                            .width(Dim::px(900.0))
                            .height(Dim::px(32.0));
                        wide.flex_shrink = 0.0;
                        row.container(102, wide, |_| {});
                    });
                });
            }
        }

        let mut harness = HeadlessTestHarness::new(OverflowCardApp, 480, 300);
        let _ = harness.step_frame(0.0);
        let report = harness.check_layout_invariants();
        assert!(
            report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::CardRightEdgeOverflow {
                    card_key: 100,
                    child_key: 102,
                    overflow_px,
                    ..
                } if *overflow_px > 100.0
            )),
            "expected CardRightEdgeOverflow for 900px child in 480px card, got: {:?}",
            report.violations
        );
    }

    #[test]
    fn layout_invariants_detect_sibling_overlap() {
        struct OverlapRowApp;
        impl Application for OverlapRowApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                // 使用两个带子内容溢出的并排固定列制造流式兄弟重叠。
                let mut row_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::px(200.0))
                    .height(Dim::px(40.0));
                row_desc.flex_shrink = 0.0;
                ui.container(200, row_desc, |row| {
                    let mut left = RawNodeDesc::container()
                        .width(Dim::px(150.0))
                        .height(Dim::px(40.0));
                    left.flex_shrink = 0.0;
                    row.container(201, left, |_| {});
                    let mut right = RawNodeDesc::container()
                        .width(Dim::px(150.0))
                        .height(Dim::px(40.0));
                    right.flex_shrink = 0.0;
                    row.container(202, right, |_| {});
                });
            }
        }

        let mut harness = HeadlessTestHarness::new(OverlapRowApp, 480, 300);
        let _ = harness.step_frame(0.0);
        // 通过运行时直接验证兄弟节点重叠检测能力：在常规流式布局中若人为写入重叠矩形应被立即拦截。
        let node_a = harness.runtime().world().find_key(201).expect("left node");
        let node_b = harness.runtime().world().find_key(202).expect("right node");
        let rect_a = harness.runtime().world().node(node_a).world_rect;
        let rect_b = harness.runtime().world().node(node_b).world_rect;

        let rt = harness.runtime_mut();
        rt.world.node_mut(node_b).world_rect = Rect::new(
            rect_a.origin.x + 20.0,
            rect_a.origin.y,
            rect_b.size.x,
            rect_b.size.y,
        );
        let report = check_headless_layout_invariants(rt);
        assert!(
            report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::SiblingOverlap {
                    parent_key: 200,
                    first_key: 201,
                    second_key: 202,
                    ..
                }
            )),
            "expected SiblingOverlap violation, got: {:?}",
            report.violations
        );
    }

    #[test]
    fn layout_invariants_detect_unclipped_text_input_glyph() {
        let input_rect = Rect::new(40.0, 100.0, 260.0, 32.0);
        let unclipped = [synthetic_glyph_prim(
            Rect::new(48.0, 108.0, 8.0, 14.0),
            CLIP_NONE,
        )];
        let violations = check_text_input_glyph_clips(&[(300, input_rect)], &unclipped, 1.0);
        assert_eq!(violations.len(), 1);
        assert!(matches!(
            violations[0],
            LayoutViolation::UnclippedTextInputGlyph {
                input_key: 300,
                primitive_index: 0,
                ..
            }
        ));
    }

    #[test]
    fn layout_invariants_allow_empty_search_box_with_shortcut_badge() {
        struct ShortcutSearchBoxApp;
        impl Application for ShortcutSearchBoxApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let desc = SearchBoxDesc::new(Rect::new(0.0, 0.0, 280.0, 32.0))
                    .with_shortcut_badge(Some("Ctrl+K".to_owned()));
                ui.search_box(400, desc);
            }
        }

        let mut harness = HeadlessTestHarness::new(ShortcutSearchBoxApp, 480, 120);
        let _ = harness.step_frame(0.0);
        harness.assert_layout_invariants();
    }

    #[test]
    fn section_spacing_invariants_pass_for_all_four_section_densities() {
        use crate::SectionDensity;

        struct DensityApp {
            density: SectionDensity,
        }
        impl Application for DensityApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.section_stack(500, self.density, |stack| {
                    stack.section(501, "General", |sec| {
                        sec.text_muted(502, "Item A", 12.0);
                        sec.text_muted(503, "Item B", 12.0);
                    });
                    stack.section_with_header(
                        510,
                        "Advanced",
                        |hdr| {
                            hdr.text_muted(511, "2", 12.0);
                        },
                        |sec| {
                            sec.text_muted(512, "Item C", 12.0);
                        },
                    );
                });
            }
        }

        for density in [
            SectionDensity::Compact,
            SectionDensity::Balanced,
            SectionDensity::Spacious,
            SectionDensity::Settings,
        ] {
            let mut harness = HeadlessTestHarness::new(DensityApp { density }, 640, 480);
            let _ = harness.step_frame(0.0);
            let report = harness.check_layout_invariants();
            assert!(
                report.is_ok(),
                "{density:?} must pass section spacing invariants, got: {:?}",
                report.violations
            );
        }
    }

    #[test]
    fn section_spacing_invariants_detect_first_section_top_margin_pollution() {
        use crate::SectionDensity;

        struct PollutedFirstSectionApp;
        impl Application for PollutedFirstSectionApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.section_stack(600, SectionDensity::Balanced, |stack| {
                    stack.section(601, "First", |sec| {
                        sec.text_muted(602, "Row", 12.0);
                    });
                });
            }
        }

        let mut harness = HeadlessTestHarness::new(PollutedFirstSectionApp, 640, 480);
        let _ = harness.step_frame(0.0);
        let sec_id = harness
            .runtime()
            .world()
            .find_key(601)
            .expect("first section node");
        harness.runtime_mut().world.node_mut(sec_id).desc.margin.top = 12.0;
        let report = check_headless_layout_invariants(harness.runtime());
        assert!(
            report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::SectionSpacingViolation {
                    section_key: 601,
                    ..
                }
            )),
            "expected SectionSpacingViolation for polluted first section margin, got: {:?}",
            report.violations
        );
    }

    #[test]
    fn section_spacing_invariants_enforce_win11_32px_and_update_hero_14px() {
        use crate::SettingsUpdateHero;
        use unbound_widgets::WidgetIcon;

        struct TightSettingsSectionApp;
        impl Application for TightSettingsSectionApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                // 故意在 gap=8.0 列中放入两个 SettingsSection，违反 32px 契约。
                ui.col_stretch(700, 8.0, |col| {
                    col.settings_section(701, "First", |sec| {
                        sec.card(
                            702,
                            SettingsIconSlot::ExplicitlyIconless,
                            "A",
                            "",
                            |_, _| {},
                        );
                    });
                    col.settings_section(703, "Second", |sec| {
                        sec.card(
                            704,
                            SettingsIconSlot::ExplicitlyIconless,
                            "B",
                            "",
                            |_, _| {},
                        );
                    });
                });
            }
        }

        let mut harness = HeadlessTestHarness::new(TightSettingsSectionApp, 800, 600);
        let _ = harness.step_frame(0.0);
        let report = harness.check_layout_invariants();
        assert!(
            report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::SectionSpacingViolation {
                    section_key: 703,
                    expected_min_px,
                    ..
                } if (*expected_min_px - 32.0).abs() < 0.1
            )),
            "expected 32px SettingsSection violation, got: {:?}",
            report.violations
        );

        struct HeroSectionApp {
            bottom_gap: f32,
        }
        impl Application for HeroSectionApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.col_stretch(750, 0.0, |col| {
                    let hero = SettingsUpdateHero::new(
                        SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Sync)),
                        "Up to date",
                        "Checked just now",
                        752,
                        "Check",
                    )
                    .with_bottom_gap(self.bottom_gap);
                    col.settings_update_hero(751, hero);
                    col.settings_section(753, "More options", |sec| {
                        sec.card(
                            754,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Option",
                            "",
                            |_, _| {},
                        );
                    });
                });
            }
        }

        // 正例：14px Hero 底距通过校验。
        let mut ok_harness =
            HeadlessTestHarness::new(HeroSectionApp { bottom_gap: 14.0 }, 800, 600);
        let _ = ok_harness.step_frame(0.0);
        let ok_report = ok_harness.check_layout_invariants();
        assert!(
            ok_report.is_ok(),
            "14px Hero bottom gap must pass, got: {:?}",
            ok_report.violations
        );

        // 反例：6px Hero 底距被拦截。
        let mut bad_harness =
            HeadlessTestHarness::new(HeroSectionApp { bottom_gap: 6.0 }, 800, 600);
        let _ = bad_harness.step_frame(0.0);
        let bad_report = bad_harness.check_layout_invariants();
        assert!(
            bad_report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::SectionSpacingViolation {
                    section_key: 753,
                    expected_min_px,
                    ..
                } if (*expected_min_px - 14.0).abs() < 0.1
            )),
            "expected 14px Hero bottom gap violation, got: {:?}",
            bad_report.violations
        );
    }

    #[test]
    fn section_spacing_invariants_detect_gestalt_ratio_violation_on_content_section() {
        struct BadGestaltApp;
        impl Application for BadGestaltApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                // 故意用 8px 外列包裹两个自带 8px header_gap 的 ContentSection（gap_above == header_to_body_gap）。
                ui.col_stretch(800, 8.0, |col| {
                    for (idx, title) in ["Group A", "Group B"].iter().enumerate() {
                        let sk = 810 + idx as u64 * 10;
                        let node = col.col_stretch(sk, 8.0, |sec| {
                            let hdr = sec.text_primary(sk + 1, *title, 14.0, 600);
                            sec.world.set_debug_meta_if_absent(
                                hdr,
                                crate::NodeDebugMeta::new("SectionHeader")
                                    .with_role_name("SectionHeader"),
                            );
                            sec.text_muted(sk + 2, "Detail line", 12.0);
                        });
                        col.world.set_debug_meta_if_absent(
                            node,
                            crate::NodeDebugMeta::new("ContentSection")
                                .with_role_name("ContentSection"),
                        );
                    }
                });
            }
        }

        let mut harness = HeadlessTestHarness::new(BadGestaltApp, 640, 480);
        let _ = harness.step_frame(0.0);
        let report = harness.check_layout_invariants();
        assert!(
            report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::SectionSpacingViolation {
                    section_key: 820,
                    ..
                }
            )),
            "expected Gestalt SectionSpacingViolation on second ContentSection, got: {:?}",
            report.violations
        );
    }

    #[test]
    fn section_spacing_invariants_detect_naked_header_between_cards_without_card_false_positives() {
        struct NakedHeaderApp;
        impl Application for NakedHeaderApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                // 等距列内双 SettingsCard 之间夹裸文本：gap_above == gap_below == 8px，应触发 NakedSectionHeaderSticking。
                ui.col_stretch(900, 8.0, |col| {
                    col.settings_card(901, |card| {
                        card.row(902, "Card 1", "Inside card text", |_, _| {});
                    });
                    col.text_primary(903, "Naked Header", 14.0, 600);
                    col.settings_card(904, |card| {
                        card.row(905, "Card 2", "Inside card text", |_, _| {});
                    });
                });
            }
        }

        let mut bad_harness = HeadlessTestHarness::new(NakedHeaderApp, 640, 480);
        let _ = bad_harness.step_frame(0.0);
        let bad_report = bad_harness.check_layout_invariants();
        assert!(
            bad_report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::NakedSectionHeaderSticking {
                    parent_key: 900,
                    header_key: 903,
                    prev_card_key: 901,
                    next_card_key: 904,
                    ..
                }
            )),
            "expected NakedSectionHeaderSticking for naked text between cards, got: {:?}",
            bad_report.violations
        );

        // 反证零误报：卡片内部包含多段文本与嵌套卡片样式绝不触发 NakedSectionHeaderSticking。
        struct InsideCardTextApp;
        impl Application for InsideCardTextApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_card(950, |card| {
                    card.custom_row(951, |row| {
                        row.col_stretch(952, 4.0, |inner| {
                            inner.settings_card(953, |c| {
                                c.row(954, "Inner A", "", |_, _| {});
                            });
                            inner.text_primary(955, "Inner label", 12.0, 400);
                            inner.settings_card(956, |c| {
                                c.row(957, "Inner B", "", |_, _| {});
                            });
                        });
                    });
                });
            }
        }

        let mut safe_harness = HeadlessTestHarness::new(InsideCardTextApp, 640, 480);
        let _ = safe_harness.step_frame(0.0);
        let safe_report = safe_harness.check_layout_invariants();
        assert!(
            !safe_report
                .violations
                .iter()
                .any(|v| matches!(v, LayoutViolation::NakedSectionHeaderSticking { .. })),
            "must not penetrate inside SettingsCard for NakedSectionHeaderSticking, got: {:?}",
            safe_report.violations
        );
    }

    #[test]
    fn select_popup_invariants_pass_for_narrow_trigger_with_long_option() {
        use unbound_widgets::SelectDesc;

        const SELECT_KEY: u64 = 0x5E1E_0001;
        struct OpenSelectApp;
        impl Application for OpenSelectApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut layout = RawNodeDesc::container().width(Dim::px(56.0));
                layout.flex_shrink = 0.0;
                let desc = SelectDesc::new(
                    Rect::ZERO,
                    vec![
                        "Export Commented Template from Built-in Preset".to_owned(),
                        "Short".to_owned(),
                    ],
                );
                ui.add_with_layout(SELECT_KEY, layout, desc);
            }
        }

        let mut rt = AppRuntime::new(OpenSelectApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);
        let trigger = rt
            .widget_rect(SELECT_KEY)
            .expect("narrow select trigger rect");
        let center = Vec2::new(
            trigger.origin.x + trigger.width() * 0.5,
            trigger.origin.y + trigger.height() * 0.5,
        );
        let _ = rt.dispatch(AppEvent::PointerDown {
            pos: center,
            button: unbound_input::PointerButton::Left,
            target: Some(SELECT_KEY),
            click_count: 1,
        });
        let _ = rt.frame(0.016);
        let report = check_headless_layout_invariants(&rt);
        assert!(
            report.checked_select_popups >= 1,
            "expected at least one checked open select popup"
        );
        assert!(
            report.is_ok(),
            "expected adaptive open select popup to pass invariants, got: {:?}",
            report.violations
        );
    }

    #[test]
    fn select_popup_invariants_detect_truncated_and_out_of_viewport_popups() {
        use crate::SemanticIntent;

        const TRUNCATED_POPUP_KEY: u64 = 0x5E1E_1001;
        const TRUNCATED_OPT_KEY: u64 = 0x5E1E_1002;
        const OVERFLOW_POPUP_KEY: u64 = 0x5E1E_2001;
        const OVERFLOW_OPT_KEY: u64 = 0x5E1E_2002;

        struct BadSelectPopupsApp;
        impl Application for BadSelectPopupsApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                // 反例 1：宽仅 72px 的下拉弹层塞入长文案选项，应触发 SelectPopupOptionTruncated。
                let narrow_popup = RawNodeDesc::container()
                    .column()
                    .absolute()
                    .bounds(24.0, 40.0, 72.0, 36.0)
                    .portal_root()
                    .flags(NodeFlags::INTERACTIVE | NodeFlags::CLIP);
                ui.container_semantic(
                    TRUNCATED_POPUP_KEY,
                    narrow_popup,
                    SemanticIntent::new(Role::ListBox, "Narrow options"),
                    |popup| {
                        let opt_desc = RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(32.0));
                        popup.container_semantic(
                            TRUNCATED_OPT_KEY,
                            opt_desc,
                            SemanticIntent::new(
                                Role::ListBoxOption,
                                "Export Commented Template from Built-in Preset",
                            ),
                            |_| {},
                        );
                    },
                );

                // 反例 2：下拉弹层右边界越出 400px 视口，应触发 SelectPopupOutOfViewport。
                let oob_popup = RawNodeDesc::container()
                    .column()
                    .absolute()
                    .bounds(320.0, 100.0, 180.0, 36.0)
                    .portal_root()
                    .flags(NodeFlags::INTERACTIVE | NodeFlags::CLIP);
                ui.container_semantic(
                    OVERFLOW_POPUP_KEY,
                    oob_popup,
                    SemanticIntent::new(Role::ListBox, "Overflow options"),
                    |popup| {
                        let opt_desc = RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(32.0));
                        popup.container_semantic(
                            OVERFLOW_OPT_KEY,
                            opt_desc,
                            SemanticIntent::new(Role::ListBoxOption, "OK"),
                            |_| {},
                        );
                    },
                );
            }
        }

        let mut harness = HeadlessTestHarness::new(BadSelectPopupsApp, 400, 300);
        let _ = harness.step_frame(0.0);
        let report = harness.check_layout_invariants();
        assert_eq!(report.checked_select_popups, 2);
        assert!(
            report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::SelectPopupOptionTruncated {
                    popup_key: TRUNCATED_POPUP_KEY,
                    option_key: TRUNCATED_OPT_KEY,
                    ..
                }
            )),
            "expected SelectPopupOptionTruncated violation, got: {:?}",
            report.violations
        );
        assert!(
            report.violations.iter().any(|v| matches!(
                v,
                LayoutViolation::SelectPopupOutOfViewport {
                    popup_key: OVERFLOW_POPUP_KEY,
                    ..
                }
            )),
            "expected SelectPopupOutOfViewport violation, got: {:?}",
            report.violations
        );
    }
}
