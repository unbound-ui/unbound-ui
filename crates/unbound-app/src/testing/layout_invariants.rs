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
use unbound_math::Rect;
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
}

impl Default for LayoutInvariantConfig {
    fn default() -> Self {
        Self {
            tolerance_px: 1.0,
            check_card_right_overflow: true,
            check_sibling_overlap: true,
            check_text_input_glyph_clip: true,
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
                 (checked_cards={}, checked_text_inputs={}):",
                self.violations.len(),
                self.checked_cards,
                self.checked_text_inputs,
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

    report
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
}
