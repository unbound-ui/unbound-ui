//! VirtualMasonry：带视口裁剪与跨滚动拉框多选的虚拟化瀑布流布局容器（ADR-0021 / `GAP-UI-007`）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_workspace::{
    DragGuardCancelReason, DragGuardPhase, DragGuardProfile, DragGuardSession,
    DragGuardVisualState, DragPayload, DragSessionArbitrator, DragTypeId, DropCommitVerdict,
    DropContext, DropResponse, DropSafetyClass, DropTarget, DropTargetId, resolve_file_drop_effect,
};

use crate::button::BUTTON_LAYER;
use crate::primitive::{outlined, surface};
use crate::{ControlState, WidgetOutput};

/// 拉框多选叠加模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum MarqueeSelectMode {
    /// 替换当前选择集。
    #[default]
    Replace,
    /// 按 Ctrl 反选命中项。
    Toggle,
    /// 按 Shift 追加命中项。
    Add,
}

/// 跨滚动橡皮筋拉框状态机（锚点与当前点统一存储在内容坐标系，确保滚屏时选区自然延伸）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VirtualMarqueeState {
    /// 当前是否处于活跃拉框中。
    pub active: bool,
    /// 按下起点（内容坐标系）。
    pub anchor_content: Vec2,
    /// 当前指针点（内容坐标系）。
    pub current_content: Vec2,
    /// 选择叠加模式。
    pub mode: MarqueeSelectMode,
}

impl VirtualMarqueeState {
    /// 在内容坐标 `anchor_content` 启动一次拉框。
    pub fn begin(&mut self, anchor_content: Vec2, mode: MarqueeSelectMode) {
        self.active = true;
        self.anchor_content = anchor_content;
        self.current_content = anchor_content;
        self.mode = mode;
    }

    /// 更新当前指针的内容坐标。
    pub fn update(&mut self, current_content: Vec2) {
        if self.active {
            self.current_content = current_content;
        }
    }

    /// 结束拉框并返回最终内容坐标选区矩形。
    pub fn finish(&mut self) -> Option<Rect> {
        if !self.active {
            return None;
        }
        let rect = self.content_rect();
        self.active = false;
        rect
    }

    /// 返回规范化（非负宽高）的内容坐标选区矩形。
    #[must_use]
    pub fn content_rect(&self) -> Option<Rect> {
        if !self.active {
            return None;
        }
        let min_x = self.anchor_content.x.min(self.current_content.x);
        let min_y = self.anchor_content.y.min(self.current_content.y);
        let max_x = self.anchor_content.x.max(self.current_content.x);
        let max_y = self.anchor_content.y.max(self.current_content.y);
        Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
    }

    /// 将内容坐标选区投影至当前视口坐标系，供绘制半透明橡皮筋使用。
    #[must_use]
    pub fn viewport_rect(&self, viewport: Rect, scroll_y: f32) -> Option<Rect> {
        let r = self.content_rect()?;
        let x0 = (viewport.origin.x + r.origin.x).clamp(viewport.origin.x, viewport.max().x);
        let y0 =
            (viewport.origin.y + r.origin.y - scroll_y).clamp(viewport.origin.y, viewport.max().y);
        let x1 = (viewport.origin.x + r.max().x).clamp(viewport.origin.x, viewport.max().x);
        let y1 =
            (viewport.origin.y + r.max().y - scroll_y).clamp(viewport.origin.y, viewport.max().y);
        let w = (x1 - x0).max(0.0);
        let h = (y1 - y0).max(0.0);
        (w > 0.0 || h > 0.0).then_some(Rect::new(x0, y0, w, h))
    }
}

/// 计算拉框拖拽接近视口上下边缘时的自动滚屏垂直偏移增量（正值向下滚，负值向上滚）。
#[must_use]
pub fn compute_edge_autoscroll(
    viewport: Rect,
    pointer: Vec2,
    edge_zone_px: f32,
    max_speed_px_per_sec: f32,
    dt: f32,
) -> f32 {
    if edge_zone_px <= 0.0 || max_speed_px_per_sec <= 0.0 || dt <= 0.0 {
        return 0.0;
    }
    let top_edge = viewport.origin.y + edge_zone_px;
    let bottom_edge = viewport.max().y - edge_zone_px;
    if pointer.y < top_edge {
        let ratio = ((top_edge - pointer.y) / edge_zone_px).clamp(0.0, 1.0);
        -ratio * max_speed_px_per_sec * dt
    } else if pointer.y > bottom_edge {
        let ratio = ((pointer.y - bottom_edge) / edge_zone_px).clamp(0.0, 1.0);
        ratio * max_speed_px_per_sec * dt
    } else {
        0.0
    }
}

/// 返回内容坐标系中与拉框矩形相交的全部条目下标。
#[must_use]
pub fn hit_items_in_marquee(item_rects: &[Rect], marquee_content: Rect) -> Vec<usize> {
    item_rects
        .iter()
        .enumerate()
        .filter_map(|(idx, r)| rects_intersect(*r, marquee_content).then_some(idx))
        .collect()
}

fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.origin.x <= b.max().x
        && a.max().x >= b.origin.x
        && a.origin.y <= b.max().y
        && a.max().y >= b.origin.y
}

/// 虚拟瀑布流网格中的单个条目。
#[derive(Clone, Debug, PartialEq)]
pub struct MasonryItem {
    pub id: u64,
    pub aspect_ratio: f32, // 宽 / 高
}

/// 虚拟瀑布流描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualMasonryDesc {
    pub rect: Rect,
    pub columns: usize,
    pub gap: f32,
    pub item_count: usize,
    pub radius: f32,
    /// 可选活跃橡皮筋选区（视口坐标系）；为 `None` 时不发射选区图元。
    pub marquee_rect: Option<Rect>,
    /// 可选显式稳定业务键（按卡片索引对齐，用于 `UiWidget` 运行时 FLIP 追踪）。
    pub item_keys: Vec<u64>,
}

impl VirtualMasonryDesc {
    #[must_use]
    pub fn new(rect: Rect, columns: usize) -> Self {
        Self {
            rect,
            columns: columns.max(1),
            gap: 12.0,
            item_count: 24,
            radius: 8.0,
            marquee_rect: None,
            item_keys: Vec::new(),
        }
    }

    /// 绑定跨帧稳定的卡片业务键，供运行时 FLIP 布局过渡消费。
    #[must_use]
    pub fn with_item_keys(mut self, item_keys: Vec<u64>) -> Self {
        self.item_keys = item_keys;
        self
    }

    #[must_use]
    pub fn columns(columns: usize) -> Self {
        Self::new(Rect::ZERO, columns)
    }

    #[must_use]
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    #[must_use]
    pub fn item_count(mut self, count: usize) -> Self {
        self.item_count = count;
        self
    }

    /// 生成虚拟瀑布流的声明式 FLIP 布局过渡快照（自动携带 `scroll_y` 抑制滚动误触，
    /// 并在橡皮筋框选期间自动抑制以保护框选冻结）。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        state: &VirtualMasonryState,
        item_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let col_count = self.columns.clamp(1, 4);
        let pad = 8.0;
        let inner_w = (self.rect.width() - pad * 2.0).max(20.0);
        let col_w = ((inner_w - self.gap * (col_count as f32 - 1.0)) / col_count as f32).max(12.0);
        let count = self.item_count.min(6);
        let rows = 6_usize.div_ceil(col_count);
        let max_cell_h =
            ((self.rect.height() - pad * 2.0 - self.gap * (rows.saturating_sub(1)) as f32)
                / rows.max(1) as f32)
                .max(8.0);
        let heights = [0.78_f32, 1.0, 0.85, 0.96, 0.72, 0.90];
        let mut col_y = [pad; 4];
        let scroll_offset = Vec2::new(0.0, state.scroll_y);

        let mut items = Vec::with_capacity(count);
        for i in 0..count {
            let col = i % col_count;
            let x = pad + col as f32 * (col_w + self.gap);
            let y = col_y[col];
            let h = (max_cell_h * heights[i % heights.len()]).max(4.0);
            col_y[col] = y + h + self.gap;
            let local_rect = Rect::new(x, y, col_w, h);
            let screen_y = self.rect.origin.y + y - state.scroll_y;
            let visible = screen_y + h > self.rect.origin.y && screen_y < self.rect.max().y;
            // 严禁回退视觉下标作为 FLIP 键：缺少稳定业务键的卡片显式跳过不参与 FLIP。
            let Some(&key) = item_keys.get(i) else {
                continue;
            };
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }

        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::new(
                state.marquee.content_rect().is_some() || self.marquee_rect.is_some(),
                0,
            ),
        }
    }

    /// 使用描述符内置稳定业务键生成虚拟瀑布流的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &VirtualMasonryState,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(state, &self.item_keys)
    }

    /// 绑定当前活跃的橡皮筋选区矩形（视口坐标系）。
    #[must_use]
    pub fn with_marquee_rect(mut self, marquee_rect: Option<Rect>) -> Self {
        self.marquee_rect = marquee_rect;
        self
    }
}

/// 虚拟瀑布流状态。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VirtualMasonryState {
    pub scroll_y: f32,
    pub marquee: VirtualMarqueeState,
}

impl VirtualMasonryState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// 输出虚拟瀑布流布局的图元与命中区域。
#[must_use]
pub fn emit_virtual_masonry(
    node: u64,
    desc: &VirtualMasonryDesc,
    state: &VirtualMasonryState,
    control: ControlState,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    let z = 700u16;

    // 1. 容器背景（默认透明透出父级底板，保留图元槽位以维持 24 态恒定图元数）
    out.primitives
        .push(surface(rect, desc.radius, Token::NONE, z));

    // 2. 固定 6 个交错卡片槽位，以在帧间保持结构稳定并限制在容器边界内
    let col_count = desc.columns.clamp(1, 4);
    let pad = 8.0;
    let inner_w = (rect.width() - pad * 2.0).max(20.0);
    let col_w = ((inner_w - desc.gap * (col_count as f32 - 1.0)) / col_count as f32).max(12.0);
    let rows = 6_usize.div_ceil(col_count);
    let max_cell_h = ((rect.height() - pad * 2.0 - desc.gap * (rows.saturating_sub(1)) as f32)
        / rows.max(1) as f32)
        .max(8.0);
    let heights = [0.78_f32, 1.0, 0.85, 0.96, 0.72, 0.90];
    let mut col_y = [rect.origin.y + pad; 4];

    let mut item_rects = Vec::with_capacity(heights.len());
    for (i, &height_scale) in heights.iter().enumerate() {
        let col = i % col_count;
        let x = rect.origin.x + pad + col as f32 * (col_w + desc.gap);
        let y = col_y[col].min(rect.max().y - pad - 4.0);
        let h = (max_cell_h * height_scale).min((rect.max().y - pad - y).max(4.0));
        let item_rect = Rect::new(x, y, col_w, h);
        col_y[col] = y + h + desc.gap;
        item_rects.push(item_rect);

        out.primitives.push(surface(
            item_rect,
            4.0,
            if i % 2 == 0 {
                Token::SURFACE_RAISED
            } else {
                Token::PRIMARY_SOFT
            },
            z + 1 + i as u16,
        ));
    }

    // 3. 外边框
    out.primitives.push(outlined(
        rect,
        desc.radius,
        Token::NONE,
        if control.focused {
            Token::PRIMARY
        } else {
            Token::OUTLINE
        },
        1.0,
        0.0,
        z + 8,
    ));

    // 4. 焦点环
    if control.focus_visible && !control.disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(rect, desc.radius));
    }

    // 5. 活跃拉框橡皮筋选区（优先使用显式描述符矩形，否则自动从状态投影）
    let active_marquee = desc
        .marquee_rect
        .or_else(|| state.marquee.viewport_rect(rect, state.scroll_y));
    if let Some(marquee) = active_marquee {
        out.primitives.push(outlined(
            marquee,
            2.0,
            Token::PRIMARY_SOFT,
            Token::ACCENT,
            1.0,
            0.0,
            z + 10,
        ));
    }

    out.hit = (!control.disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [desc.radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    let mut a11y = A11yNode::new(Role::Grid, "Virtual masonry", rect)
        .disabled(control.disabled)
        .with_focusable(!control.disabled)
        .with_size_of_set(desc.item_count);
    let visible_items = desc.item_count.min(item_rects.len());
    if !control.disabled && visible_items > 0 {
        for (i, &item_rect) in item_rects.iter().take(visible_items).enumerate() {
            let item_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5300 + i as u64);
            if i == 0 {
                a11y = a11y.with_active_descendant(item_key);
            }
            out.sub_a11y.push((
                item_key,
                A11yNode::new(Role::Cell, format!("Masonry item {}", i + 1), item_rect)
                    .clickable()
                    .with_position_in_set(i + 1, desc.item_count),
            ));
        }
    }
    out.a11y = Some(a11y);
    out.focusable = !control.disabled;
    out
}

/// 虚拟瀑布流卡片载荷防误触拖拽状态机（与 0ms 橡皮筋框选 [`VirtualMarqueeState`] 正交解耦）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VirtualMasonryDragState {
    guard: DragGuardSession,
    /// 当前拖拽悬停命中的卡片条目 ID。
    pub drop_target_item: Option<u64>,
}

impl VirtualMasonryDragState {
    /// 创建空闲态瀑布流卡片防误触拖拽状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            guard: DragGuardSession::new(),
            drop_target_item: None,
        }
    }

    /// 只读访问底层 [`DragGuardSession`]。
    #[must_use]
    pub const fn guard(&self) -> &DragGuardSession {
        &self.guard
    }

    /// 可变访问底层 [`DragGuardSession`]。
    pub fn guard_mut(&mut self) -> &mut DragGuardSession {
        &mut self.guard
    }

    /// 在卡片条目上按下指针时启动 `DataPayload` 防误触拖拽守卫。
    pub fn begin_item_drag_press(
        &mut self,
        item_id: u64,
        container_id: Option<DropTargetId>,
        pointer: Vec2,
        now_ms: u64,
        click_count: u8,
    ) -> DragGuardPhase {
        self.guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [f64::from(pointer.x), f64::from(pointer.y)],
            now_ms,
            click_count,
            Some(DropTargetId::new(item_id)),
            container_id,
        )
    }

    /// 推进卡片载荷拖拽指针并同步目标卡片悬停驻留计时。
    pub fn update_item_drag_pointer(
        &mut self,
        pointer: Vec2,
        target_item: Option<u64>,
        response: &DropResponse,
        now_ms: u64,
    ) -> DragGuardPhase {
        let phase = self
            .guard
            .on_pointer_move([f64::from(pointer.x), f64::from(pointer.y)], now_ms);
        if !self.guard.is_dragging() {
            self.drop_target_item = None;
            return phase;
        }
        self.drop_target_item = target_item;
        self.guard
            .update_hover(target_item.map(DropTargetId::new), response, now_ms);
        phase
    }

    /// 在卡片拖拽松手时经 [`DragGuardSession::evaluate_release`] 裁决提交或取消。
    pub fn evaluate_item_drop_release(
        &mut self,
        release_pos: Vec2,
        target_id: Option<DropTargetId>,
        response: &DropResponse,
        now_ms: u64,
    ) -> DropCommitVerdict {
        self.drop_target_item = None;
        self.guard.evaluate_release(
            [f64::from(release_pos.x), f64::from(release_pos.y)],
            target_id,
            response,
            now_ms,
        )
    }

    /// 原子取消瀑布流卡片载荷拖拽与可选进程级仲裁锁。
    pub fn cancel_item_drag(
        &mut self,
        arbitrator: Option<&mut DragSessionArbitrator>,
    ) -> DragGuardCancelReason {
        self.drop_target_item = None;
        if let Some(arb) = arbitrator {
            let _ = self.guard.cancel_with_arbitrator(arb);
            DragGuardCancelReason::ExplicitCancel
        } else {
            self.guard.cancel()
        }
    }

    /// 查询当前瀑布流拖拽投射给 HUD 的守卫视觉状态。
    #[must_use]
    pub fn visual_state(&self, now_ms: u64) -> Option<DragGuardVisualState> {
        self.guard.visual_state(now_ms)
    }
}

const MASONRY_ACCEPTED_TYPES: &[DragTypeId] = &[DragTypeId::Files];

/// 虚拟瀑布流卡片/画廊容器标准 [`DropTarget`] 协商适配器。
#[derive(Clone, Debug, PartialEq)]
pub struct MasonryDropTarget {
    /// 目标卡片或容器稳定标识。
    pub target_id: DropTargetId,
    /// 目标展示名称（英文）。
    pub label: String,
    /// 高亮矩形。
    pub highlight_rect: Option<Rect>,
    /// 落点安全分级（默认 [`DropSafetyClass::Mutating`]）。
    pub safety: DropSafetyClass,
    /// 是否只读禁止投放。
    pub read_only: bool,
}

impl MasonryDropTarget {
    /// 创建瀑布流投放目标（默认 [`DropSafetyClass::Mutating`]）。
    #[must_use]
    pub fn new(target_id: DropTargetId, label: impl Into<String>) -> Self {
        Self {
            target_id,
            label: label.into(),
            highlight_rect: None,
            safety: DropSafetyClass::Mutating,
            read_only: false,
        }
    }
}

impl DropTarget for MasonryDropTarget {
    fn accepted_types(&self) -> &[DragTypeId] {
        MASONRY_ACCEPTED_TYPES
    }

    fn negotiate(&self, payload: &DragPayload, ctx: &DropContext) -> DropResponse {
        if payload.files().is_none_or(<[std::path::PathBuf]>::is_empty) {
            return DropResponse::Ignore;
        }
        if self.read_only {
            return DropResponse::Reject {
                reason: "Target gallery is read-only".to_owned(),
            };
        }
        let effect = resolve_file_drop_effect(ctx.modifiers, ctx.same_volume);
        DropResponse::Accept {
            effect,
            target_label: self.label.clone(),
            highlight_rect: self
                .highlight_rect
                .map(|r| [r.origin.x, r.origin.y, r.size.x, r.size.y]),
            safety: self.safety,
        }
    }
}

impl crate::skeleton::SkeletonDerivable for VirtualMasonryDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let gap = if self.gap.is_finite() {
            self.gap.max(0.0)
        } else {
            12.0
        };
        let requested_cols = self.columns.max(1);
        let columns = if viewport.width.is_finite() && viewport.width > 0.0 {
            let max_fit = (((viewport.width + gap) / (24.0 + gap)).floor() as usize).max(1);
            requested_cols.min(max_fit)
        } else {
            requested_cols
        };
        let card_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(168.0);
        crate::skeleton::SkeletonPreset::CardGrid {
            columns,
            count: viewport.estimated_rows.unwrap_or(0),
            card_height,
            gap,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marquee_tracks_content_coordinates_across_scroll() {
        let mut marquee = VirtualMarqueeState::default();
        marquee.begin(Vec2::new(10.0, 20.0), MarqueeSelectMode::Replace);
        marquee.update(Vec2::new(200.0, 620.0));
        let rect = marquee.content_rect().expect("active marquee rect");
        assert_eq!(rect, Rect::new(10.0, 20.0, 190.0, 600.0));

        let items = [
            Rect::new(0.0, 0.0, 50.0, 50.0),
            Rect::new(250.0, 100.0, 40.0, 40.0),
            Rect::new(100.0, 500.0, 80.0, 80.0),
        ];
        assert_eq!(hit_items_in_marquee(&items, rect), vec![0, 2]);
        assert_eq!(marquee.finish(), Some(rect));
        assert!(!marquee.active);
    }

    #[test]
    fn edge_autoscroll_is_zero_inside_safe_zone_and_signed_at_edges() {
        let vp = Rect::new(0.0, 0.0, 800.0, 600.0);
        assert_eq!(
            compute_edge_autoscroll(vp, Vec2::new(400.0, 300.0), 36.0, 600.0, 0.1),
            0.0
        );
        let up = compute_edge_autoscroll(vp, Vec2::new(400.0, 18.0), 36.0, 600.0, 0.1);
        assert!((up - (-30.0)).abs() < 1e-4);
        let down = compute_edge_autoscroll(vp, Vec2::new(400.0, 591.0), 36.0, 600.0, 0.1);
        assert!((down - 45.0).abs() < 1e-4);
    }
}
