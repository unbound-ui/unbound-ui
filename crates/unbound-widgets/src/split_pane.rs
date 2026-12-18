//! 分割面板：由可拖拽分隔条隔开的两个区域。
//!
//! 该控件仅持有*分割关系*而非面板内容。调用方自行在 [`SplitLayout::first`] 与
//! [`SplitLayout::second`] 内布局内容；分割面板仅保证两个矩形永不重叠、
//! 分隔条可通过调整尺寸光标命中测试，且拖拽时保留最小尺寸与比例双钳制约束。
//!
//! 比例保存在状态中，几何信息保存在描述符中：移动分隔条在拖动期间仅更新临时预览比例，
//! 释放时单次提交；非拖动期间外部受控比例每帧同步，确保外部布局变更或撤销立即生效。

use core::fmt;
use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::{instance, outlined, surface};
use crate::scroll::ScrollAxis;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 分隔条的可交互厚度（逻辑像素）。
///
/// 视觉上只画 1px–2px 分隔线，其余宽度全部让给指针命中（6px–8px）：
/// 1px 的线抓不住，但也不该把分隔条画成粗条。
pub const SPLIT_HANDLE: f32 = 8.0;

/// 分隔线静态视觉厚度（逻辑像素）。
pub const SPLIT_DIVIDER: f32 = 1.0;

/// 展开态面板宽度（WinUI `SplitViewOpenPaneThemeLength = 320`）。
pub const SPLIT_OPEN_PANE: f32 = 320.0;

/// 底层 [`SplitPaneDesc`] 调用方未指定时的最小面板长度。
pub const SPLIT_MIN_PANE: f32 = 48.0;

/// 交互式 [`SplitPane`] 默认最小分割比例。
pub const SPLIT_DEFAULT_MIN_RATIO: f32 = 0.20;

/// 交互式 [`SplitPane`] 默认最大分割比例。
pub const SPLIT_DEFAULT_MAX_RATIO: f32 = 0.80;

/// 交互式 [`SplitPane`] 默认最小单栏物理/逻辑像素长度。
pub const SPLIT_DEFAULT_MIN_PANE_EXTENT: f32 = 180.0;

/// 键盘微调占分割区域的比例。
const KEY_STEP: f32 = 0.02;

/// 折叠操作作用于两个面板中的哪一个。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitSide {
    /// 第一个面板（左侧或顶部）。
    First,
    /// 第二个面板（右侧或底部）。
    Second,
}

/// 分割产生的三个矩形。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitLayout {
    /// 第一个面板。
    pub first: Rect,
    /// 可拖拽的分隔条。
    pub gutter: Rect,
    /// 第二个面板。
    pub second: Rect,
}

/// 分割面板的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SplitPaneDesc {
    /// 整个分割区域。
    pub rect: Rect,
    /// `Horizontal` 使面板左右并排，`Vertical` 使面板上下堆叠。
    ///
    /// 变体命名指代面板的排列方向，因此 `Horizontal` 产生带有左右调整光标的垂直分隔条。
    /// `Both` 会回退到 `Horizontal`。
    pub axis: ScrollAxis,
    /// 第一个面板允许的最小长度（像素）。
    pub min_first: f32,
    /// 第二个面板允许的最小长度（像素）。
    pub min_second: f32,
    /// 允许的最小分割比例（`0.0..=1.0`）。
    pub min_ratio: f32,
    /// 允许的最大分割比例（`0.0..=1.0`）。
    pub max_ratio: f32,
    /// 分隔条命中热区厚度（像素，如 `6.0..=8.0`）。
    pub handle_size: f32,
    /// 分隔细线静态视觉厚度（像素，如 `1.0..=2.0`）。
    pub divider_size: f32,
    /// 拖拽接近等分位（`0.5`）时是否启用磁吸（阈值 `handle_size * 2.0`）。
    pub snap_to_equal: bool,
    /// 水平分栏时纵向分隔条的顶部死区高度（像素，默认 `0.0`，用于避让顶部标签栏）。
    pub top_dead_zone: f32,
    /// 是否绘制贯穿全长的分隔细线（默认 `true`；WinUI `GridSplitter` 设为 `false` 仅保留中央胶囊抓手）。
    pub show_divider: bool,
    /// 抓手样式（默认三圆点；WinUI `GridSplitter` 使用单一胶囊条 `SplitGripStyle::Pill`）。
    pub grip_style: SplitGripStyle,
    /// 绘制顺序键。
    pub z: u16,
}

/// 分隔条中央抓手视觉样式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SplitGripStyle {
    /// 传统三圆点抓手（向后兼容默认）。
    #[default]
    Dots,
    /// WinUI 3 / Community Toolkit `GridSplitter` 单一圆角胶囊抓手（4×24px）。
    Pill,
}

impl SplitPaneDesc {
    /// 使用默认尺寸创建的底层分割面板描述符。
    #[must_use]
    pub fn new(rect: Rect, axis: ScrollAxis) -> Self {
        Self {
            rect,
            axis,
            min_first: SPLIT_MIN_PANE,
            min_second: SPLIT_MIN_PANE,
            min_ratio: 0.0,
            max_ratio: 1.0,
            handle_size: SPLIT_HANDLE,
            divider_size: SPLIT_DIVIDER,
            snap_to_equal: false,
            top_dead_zone: 0.0,
            show_divider: true,
            grip_style: SplitGripStyle::Dots,
            z: 400,
        }
    }

    /// 创建左右并排的分割面板。
    #[must_use]
    pub fn horizontal(rect: Rect) -> Self {
        Self::new(rect, ScrollAxis::Horizontal)
    }

    /// 创建上下堆叠的分割面板。
    #[must_use]
    pub fn vertical(rect: Rect) -> Self {
        Self::new(rect, ScrollAxis::Vertical)
    }

    /// 替换最小面板长度约束。
    #[must_use]
    pub fn with_minimums(mut self, first: f32, second: f32) -> Self {
        self.min_first = first.max(0.0);
        self.min_second = second.max(0.0);
        self
    }

    /// 替换最小/最大分割比例范围（自动钳制在 `0.0..=1.0` 且保证 `min <= max`）。
    #[must_use]
    pub fn with_ratio_bounds(mut self, min_ratio: f32, max_ratio: f32) -> Self {
        let low = min_ratio.clamp(0.0, 1.0);
        let high = max_ratio.clamp(0.0, 1.0);
        if low <= high {
            self.min_ratio = low;
            self.max_ratio = high;
        } else {
            let mid = (low + high) * 0.5;
            self.min_ratio = mid;
            self.max_ratio = mid;
        }
        self
    }

    /// 设置允许的最小分割比例。
    #[must_use]
    pub fn with_min_ratio(self, min_ratio: f32) -> Self {
        let max_r = self.max_ratio.max(min_ratio.clamp(0.0, 1.0));
        self.with_ratio_bounds(min_ratio, max_r)
    }

    /// 设置允许的最大分割比例。
    #[must_use]
    pub fn with_max_ratio(self, max_ratio: f32) -> Self {
        let min_r = self.min_ratio.min(max_ratio.clamp(0.0, 1.0));
        self.with_ratio_bounds(min_r, max_ratio)
    }

    /// 替换分隔条命中热区厚度。
    #[must_use]
    pub fn with_handle(mut self, handle: f32) -> Self {
        self.handle_size = handle.max(1.0);
        self
    }

    /// 替换分隔细线视觉厚度（钳制在 `1.0..=2.0`）。
    #[must_use]
    pub fn with_divider_size(mut self, divider: f32) -> Self {
        self.divider_size = divider.clamp(1.0, 2.0);
        self
    }

    /// 开启或关闭等分位磁吸（阈值 `handle_size * 2.0`）。
    #[must_use]
    pub fn with_snap_to_equal(mut self, enabled: bool) -> Self {
        self.snap_to_equal = enabled;
        self
    }

    /// 设置水平分栏纵向分隔条的顶部死区高度（像素）。
    #[must_use]
    pub fn with_top_dead_zone(mut self, top_dead_zone: f32) -> Self {
        self.top_dead_zone = top_dead_zone.max(0.0);
        self
    }

    /// 设置是否绘制贯穿全长的分隔细线。
    #[must_use]
    pub fn with_divider(mut self, show: bool) -> Self {
        self.show_divider = show;
        self
    }

    /// 设置分隔条中央抓手样式。
    #[must_use]
    pub fn with_grip_style(mut self, style: SplitGripStyle) -> Self {
        self.grip_style = style;
        self
    }

    /// 面板是否按从左到右排列。
    #[must_use]
    pub fn is_horizontal(&self) -> bool {
        !matches!(self.axis, ScrollAxis::Vertical)
    }

    /// 该分割面板使用的分隔条光标。
    #[must_use]
    pub fn cursor(&self) -> CursorKind {
        if self.is_horizontal() {
            CursorKind::ResizeEastWest
        } else {
            CursorKind::ResizeNorthSouth
        }
    }

    /// 等分磁吸像素阈值（`handle_size * 2.0`）。
    #[must_use]
    pub fn snap_threshold_px(&self) -> f32 {
        self.handle_size * 2.0
    }

    /// 扣除顶部死区后的有效可交互分隔条矩形（仅对水平分栏的纵向分隔条裁切顶部）。
    #[must_use]
    pub fn interactive_gutter(&self, gutter: Rect) -> Rect {
        if !self.is_horizontal() {
            return gutter;
        }
        let dead = self.top_dead_zone.max(0.0).min(gutter.size.y);
        Rect::new(
            gutter.origin.x,
            gutter.origin.y + dead,
            gutter.size.x,
            (gutter.size.y - dead).max(0.0),
        )
    }

    /// 扣除分隔条后可用于面板的总长度（`pair_extent`）。
    #[must_use]
    pub fn split_length(&self) -> f32 {
        let total = if self.is_horizontal() {
            self.rect.size.x
        } else {
            self.rect.size.y
        };
        (total - self.handle_size).max(0.0)
    }

    /// 比例范围与最小像素双重钳制后允许的有效比例区间。
    ///
    /// 当 `min_first + min_second > pair_extent`（含 `2.0 * min_pane_extent > pair_extent`）时，
    /// 最小像素约束自动退化为 `pair_extent / 2.0`，使两侧面板保持等分而非越界。
    #[must_use]
    pub fn ratio_bounds(&self) -> (f32, f32) {
        let r_low = self.min_ratio.clamp(0.0, 1.0);
        let r_high = self.max_ratio.clamp(0.0, 1.0);
        let length = self.split_length();
        if length <= 0.0 {
            return if r_low > r_high {
                let mid = (r_low + r_high) * 0.5;
                (mid, mid)
            } else {
                (r_low, r_high)
            };
        }
        let min_first = self.min_first.max(0.0);
        let min_second = self.min_second.max(0.0);
        let (eff_first, eff_second) = if min_first + min_second > length {
            let half = length * 0.5;
            (half, half)
        } else {
            (min_first, min_second)
        };
        let px_low = (eff_first / length).clamp(0.0, 1.0);
        let px_high = (1.0 - eff_second / length).clamp(0.0, 1.0);
        let low = px_low.max(r_low);
        let high = px_high.min(r_high);
        if low > high {
            let mid = ((low + high) * 0.5).clamp(0.0, 1.0);
            (mid, mid)
        } else {
            (low, high)
        }
    }

    /// 将比例夹紧到合法范围内。
    #[must_use]
    pub fn clamp_ratio(&self, ratio: f32) -> f32 {
        let (low, high) = self.ratio_bounds();
        ratio.clamp(low, high)
    }

    /// 将指针位置转换为沿分割轴的比例（直接按起点偏移换算）。
    #[must_use]
    pub fn ratio_at(&self, pointer: Vec2) -> f32 {
        let length = self.split_length();
        if length <= 0.0 {
            return 0.0;
        }
        let offset = if self.is_horizontal() {
            pointer.x - self.rect.origin.x
        } else {
            pointer.y - self.rect.origin.y
        };
        self.clamp_ratio(offset / length)
    }

    /// 将指针位置按分隔条中心对称换算为目标比例，并应用双钳制与等分磁吸。
    ///
    /// 返回 `(最终比例, 是否触发等分磁吸)`。
    #[must_use]
    pub fn resolve_drag_ratio(&self, pointer: Vec2) -> (f32, bool) {
        let length = self.split_length();
        if length <= 0.0 {
            return (self.clamp_ratio(0.5), false);
        }
        let center_offset = if self.is_horizontal() {
            pointer.x - self.rect.origin.x - self.handle_size * 0.5
        } else {
            pointer.y - self.rect.origin.y - self.handle_size * 0.5
        };
        let clamped = self.clamp_ratio(center_offset / length);
        if self.snap_to_equal {
            let equal_ratio = self.clamp_ratio(0.5);
            let dist_px = (clamped - equal_ratio).abs() * length;
            if dist_px <= self.snap_threshold_px() {
                return (equal_ratio, true);
            }
        }
        (clamped, false)
    }
}

/// 分割面板的实时状态。
#[derive(Clone, Debug, PartialEq)]
pub struct SplitPaneState {
    /// 第一个面板已提交（或外部受控同步）的分割比例（`0.0..=1.0`）。
    pub ratio: f32,
    /// 拖拽过程中的临时预览比例（松手提交后清空）。
    pub preview_ratio: Option<f32>,
    /// 分隔条当前是否正在被拖拽。
    pub dragging: bool,
    /// 拖拽过程中当前是否处于等分磁吸状态。
    pub snapped: bool,
    /// 被折叠为零的面板（若有）。
    pub collapsed: Option<SplitSide>,
    drag_origin: Option<f32>,
}

impl Default for SplitPaneState {
    fn default() -> Self {
        Self::new(0.5)
    }
}

impl SplitPaneState {
    /// 创建指定比例的分割状态。
    #[must_use]
    pub fn new(ratio: f32) -> Self {
        Self {
            ratio: ratio.clamp(0.0, 1.0),
            preview_ratio: None,
            dragging: false,
            snapped: false,
            collapsed: None,
            drag_origin: None,
        }
    }

    /// 非拖动状态时同步外部传入的受控比例；拖动期间忽略外部覆盖以保护实时预览。
    pub fn sync_controlled_ratio(&mut self, desc: &SplitPaneDesc, controlled_ratio: f32) {
        if self.dragging {
            return;
        }
        self.ratio = desc.clamp_ratio(controlled_ratio);
        self.preview_ratio = None;
        self.snapped = false;
    }

    /// 经夹紧、预览与折叠处理后，面板当前实际使用的比例。
    #[must_use]
    pub fn effective_ratio(&self, desc: &SplitPaneDesc) -> f32 {
        if self.dragging {
            return desc.clamp_ratio(self.preview_ratio.unwrap_or(self.ratio));
        }
        match self.collapsed {
            Some(SplitSide::First) => 0.0,
            Some(SplitSide::Second) => 1.0,
            None => desc.clamp_ratio(self.ratio),
        }
    }

    /// 该状态对应的三个矩形。
    #[must_use]
    pub fn layout(&self, desc: &SplitPaneDesc) -> SplitLayout {
        let length = desc.split_length();
        let first_len = length * self.effective_ratio(desc);
        let handle = desc.handle_size;
        if desc.is_horizontal() {
            let x = desc.rect.origin.x;
            let y = desc.rect.origin.y;
            let h = desc.rect.size.y;
            SplitLayout {
                first: Rect::new(x, y, first_len, h),
                gutter: Rect::new(x + first_len, y, handle, h),
                second: Rect::new(x + first_len + handle, y, (length - first_len).max(0.0), h),
            }
        } else {
            let x = desc.rect.origin.x;
            let y = desc.rect.origin.y;
            let w = desc.rect.size.x;
            SplitLayout {
                first: Rect::new(x, y, w, first_len),
                gutter: Rect::new(x, y + first_len, w, handle),
                second: Rect::new(x, y + first_len + handle, w, (length - first_len).max(0.0)),
            }
        }
    }

    /// 在按下时捕获指针并初始化预览比例。
    pub fn begin_drag(&mut self, desc: &SplitPaneDesc, pointer: Vec2) {
        self.dragging = true;
        self.snapped = false;
        self.drag_origin = Some(if desc.is_horizontal() {
            pointer.x
        } else {
            pointer.y
        });
        // 拖拽已折叠的分割面板意味着将其展开：拒绝移动的分隔条会让用户以为坏掉了，而非“已锁定”。
        self.collapsed = None;
        self.preview_ratio = Some(desc.clamp_ratio(self.ratio));
    }

    /// 拖动过程中仅更新临时预览比例（实时渲染跟随，不覆写已提交的 `ratio`）。
    pub fn drag_to_preview(&mut self, desc: &SplitPaneDesc, pointer: Vec2) {
        if !self.dragging {
            return;
        }
        let (next, snapped) = desc.resolve_drag_ratio(pointer);
        self.preview_ratio = Some(next);
        self.snapped = snapped;
    }

    /// 根据指针位置直接更新比例（保留底层兼容接口）。
    ///
    /// 比例直接跟随指针而非累加增量，因此丢帧或合并移动事件绝不会让分隔条落后于光标。
    pub fn drag_to(&mut self, desc: &SplitPaneDesc, pointer: Vec2) {
        if !self.dragging {
            return;
        }
        let next = desc.ratio_at(pointer);
        self.ratio = next;
        self.preview_ratio = Some(next);
        self.snapped = false;
    }

    /// 结束拖拽并提交预览比例；若预览值相对拖拽前发生变化则返回单次提交的新比例。
    pub fn commit_drag(&mut self, desc: &SplitPaneDesc) -> Option<f32> {
        if !self.dragging {
            return None;
        }
        let before = desc.clamp_ratio(self.ratio);
        let committed = desc.clamp_ratio(self.preview_ratio.unwrap_or(self.ratio));
        self.ratio = committed;
        self.preview_ratio = None;
        self.dragging = false;
        self.snapped = false;
        self.drag_origin = None;
        ((committed - before).abs() > 1e-5).then_some(committed)
    }

    /// 释放指针（提交已有预览比例并清理拖拽状态）。
    pub fn end_drag(&mut self) {
        if let Some(preview) = self.preview_ratio.take() {
            self.ratio = preview.clamp(0.0, 1.0);
        }
        self.dragging = false;
        self.snapped = false;
        self.drag_origin = None;
    }

    /// 一键复位至等分比例（`0.5`，按当前约束钳制），返回复位后的比例。
    pub fn reset_to_equal(&mut self, desc: &SplitPaneDesc) -> f32 {
        let target = desc.clamp_ratio(0.5);
        self.ratio = target;
        self.preview_ratio = None;
        self.dragging = false;
        self.snapped = false;
        self.collapsed = None;
        self.drag_origin = None;
        target
    }

    /// 折叠指定侧；若已折叠则展开。
    pub fn toggle_collapsed(&mut self, side: SplitSide) {
        self.collapsed = if self.collapsed == Some(side) {
            None
        } else {
            Some(side)
        };
        self.dragging = false;
        self.preview_ratio = None;
        self.snapped = false;
        self.drag_origin = None;
    }

    /// 展开两个面板。
    pub fn expand(&mut self) {
        self.collapsed = None;
    }

    /// 按指定像素数微调比例。
    pub fn nudge(&mut self, desc: &SplitPaneDesc, pixels: f32) {
        let length = desc.split_length();
        if length <= 0.0 {
            return;
        }
        self.collapsed = None;
        self.preview_ratio = None;
        self.snapped = false;
        self.ratio = desc.clamp_ratio(self.ratio + pixels / length);
    }

    /// 单次方向键按压产生的比例变化量。
    #[must_use]
    pub fn key_step() -> f32 {
        KEY_STEP
    }

    /// 按下时记录的指针偏移（若正在拖拽）。
    #[must_use]
    pub fn drag_origin(&self) -> Option<f32> {
        self.drag_origin
    }
}

/// 聚焦后的分割面板可识别的按键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitKey {
    /// 将分隔条向起始侧移动。
    Back,
    /// 将分隔条向末尾侧移动。
    Forward,
    /// 折叠第二个面板。
    Collapse,
    /// 恢复已折叠的面板。
    Expand,
}

/// 将单次按键归约为状态更新。
///
/// 返回状态是否发生变化，供调用方更新脏标记。
pub fn reduce_split_key(desc: &SplitPaneDesc, state: &mut SplitPaneState, key: SplitKey) -> bool {
    match key {
        SplitKey::Back => {
            let before = (state.ratio, state.collapsed);
            state.nudge(desc, -desc.split_length() * KEY_STEP);
            before != (state.ratio, state.collapsed)
        }
        SplitKey::Forward => {
            let before = (state.ratio, state.collapsed);
            state.nudge(desc, desc.split_length() * KEY_STEP);
            before != (state.ratio, state.collapsed)
        }
        SplitKey::Collapse => {
            if state.collapsed == Some(SplitSide::Second) {
                false
            } else {
                state.toggle_collapsed(SplitSide::Second);
                true
            }
        }
        SplitKey::Expand => {
            if state.collapsed.is_some() {
                state.expand();
                true
            } else {
                false
            }
        }
    }
}

/// 分割面板绘制所用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitPaneTokens {
    /// 分隔条轨道。
    pub track: Token,
    /// 悬停、拖拽或磁吸时的分隔条轨道。
    pub track_active: Token,
    /// 抓手把手。
    pub grip: Token,
    /// 悬停或拖拽时的抓手把手。
    pub grip_active: Token,
    /// 键盘焦点环。
    pub focus_ring: Token,
}

impl SplitPaneTokens {
    /// 标准配色集。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            // 空闲态是一条极细分隔线，使用语义令牌 `DIVIDER`。
            track: Token::DIVIDER,
            // 悬停、拖动或磁吸时升为强调色 `PRIMARY`。
            track_active: Token::PRIMARY,
            grip: Token::OUTLINE,
            grip_active: Token::PRIMARY,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

/// 输出分隔条：轨道、抓手与调整尺寸命中区域。
///
/// 本函数不绘制两个面板；调用方自行在 [`SplitLayout::first`] 与 [`SplitLayout::second`] 内绘制内容。
#[must_use]
pub fn emit_split_pane(
    node: u64,
    desc: &SplitPaneDesc,
    state: &SplitPaneState,
    control: ControlState,
    tokens: SplitPaneTokens,
) -> WidgetOutput {
    draw_split_pane_with_gutter(node, desc, state, control, tokens, None)
}

/// 输出分隔条：轨道、抓手与调整尺寸命中区域，可选传入布局求解后的真实分隔条矩形。
#[must_use]
pub fn emit_split_pane_with_gutter(
    node: u64,
    desc: &SplitPaneDesc,
    state: &SplitPaneState,
    control: ControlState,
    tokens: SplitPaneTokens,
    gutter_override: Option<Rect>,
) -> WidgetOutput {
    draw_split_pane_with_gutter(node, desc, state, control, tokens, gutter_override)
}

/// 输出分隔条内部实现。
#[must_use]
fn draw_split_pane_with_gutter(
    node: u64,
    desc: &SplitPaneDesc,
    state: &SplitPaneState,
    control: ControlState,
    tokens: SplitPaneTokens,
    gutter_override: Option<Rect>,
) -> WidgetOutput {
    let mut layout = state.layout(desc);
    if let Some(gutter) = gutter_override.filter(|g| g.width() > 0.0 && g.height() > 0.0) {
        layout.gutter = gutter;
    }
    let interactive_gutter = desc.interactive_gutter(layout.gutter);
    let disabled = control.disabled;
    let active = matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed)
        || state.dragging
        || state.snapped;

    let track = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if active {
        tokens.track_active
    } else {
        tokens.track
    };
    let grip_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if active {
        tokens.grip_active
    } else {
        tokens.grip
    };

    let mut primitives = Vec::with_capacity(5);
    // 静态绘制 1px–2px 视觉细线；悬停/拖拽高亮至 2px，磁吸态高亮至 3px 主题色。
    let base_divider = desc.divider_size.clamp(1.0, 2.0).min(desc.handle_size);
    let divider_thickness = if disabled {
        base_divider
    } else if state.dragging && state.snapped {
        3.0_f32.min(desc.handle_size).max(base_divider)
    } else if active {
        base_divider.max(2.0).min(desc.handle_size)
    } else {
        base_divider
    };
    let divider = if desc.is_horizontal() {
        Rect::new(
            interactive_gutter.origin.x + (interactive_gutter.size.x - divider_thickness) * 0.5,
            interactive_gutter.origin.y,
            divider_thickness,
            interactive_gutter.size.y,
        )
    } else {
        Rect::new(
            interactive_gutter.origin.x,
            interactive_gutter.origin.y + (interactive_gutter.size.y - divider_thickness) * 0.5,
            interactive_gutter.size.x,
            divider_thickness,
        )
    };
    if desc.show_divider && divider.width() > 0.0 && divider.height() > 0.0 {
        primitives.push(surface(divider, 0.0, track, desc.z));
    }

    let (cx, cy) = (
        interactive_gutter.origin.x + interactive_gutter.size.x * 0.5,
        interactive_gutter.origin.y + interactive_gutter.size.y * 0.5,
    );
    match desc.grip_style {
        SplitGripStyle::Pill => {
            let (pw, ph) = if desc.is_horizontal() {
                (4.0, 24.0_f32.min(interactive_gutter.size.y))
            } else {
                (24.0_f32.min(interactive_gutter.size.x), 4.0)
            };
            if pw > 0.0 && ph > 0.0 {
                let pill_r = Rect::new(cx - pw * 0.5, cy - ph * 0.5, pw, ph);
                primitives.push(surface(pill_r, 2.0, grip_color, desc.z));
            }
        }
        SplitGripStyle::Dots => {
            // 沿分隔条的三个圆点无需字形即可提供拖拽视觉提示。
            let dot = (desc.handle_size * 0.22).clamp(1.0, 2.5);
            for offset in [-1.0f32, 0.0, 1.0] {
                let centre = if desc.is_horizontal() {
                    Vec2::new(cx, cy + offset * dot * 3.0)
                } else {
                    Vec2::new(cx + offset * dot * 3.0, cy)
                };
                if desc.is_horizontal() && interactive_gutter.size.y < dot * 9.0 {
                    continue;
                }
                if !desc.is_horizontal() && interactive_gutter.size.x < dot * 9.0 {
                    continue;
                }
                primitives.push(dot_primitive(centre, dot, grip_color, desc.z));
            }
        }
    }

    // 焦点环始终输出；聚焦仅改变其不透明度。
    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(interactive_gutter, 2.0));

    let hit = (!disabled && interactive_gutter.width() > 0.0 && interactive_gutter.height() > 0.0)
        .then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), interactive_gutter)
                .with_cursor(desc.cursor())
        });
    let percent = (state.effective_ratio(desc) * 100.0).round();
    let mut a11y = A11yNode::new(Role::Splitter, "Split pane divider", interactive_gutter)
        .clickable()
        .disabled(disabled)
        .with_numeric_value(f64::from(percent))
        .with_numeric_range(0.0, 100.0, Some(5.0));
    if !disabled {
        a11y.actions.insert(A11yAction::Increment);
        a11y.actions.insert(A11yAction::Decrement);
    }
    a11y.value = format!("{percent:.0}%");

    let mut out = WidgetOutput {
        primitives,
        payloads: Vec::<GpuPayload>::new(),
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

/// 小型圆形抓手圆点。
fn dot_primitive(centre: Vec2, radius: f32, color: Token, z: u16) -> GpuPrimitiveInstance {
    let dot = Rect::new(
        centre.x - radius,
        centre.y - radius,
        radius * 2.0,
        radius * 2.0,
    );
    let mut primitive = instance(
        dot,
        [radius; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        z,
    );
    primitive.border_token_or_tex = Token::NONE.raw() as u32;
    primitive
}

/// 若调用方希望由分割面板绘制背景，则输出两个面板的底色。
#[must_use]
pub fn emit_split_pane_panes(
    desc: &SplitPaneDesc,
    state: &SplitPaneState,
    fill: Token,
    surface_token: Token,
) -> WidgetOutput {
    let layout = state.layout(desc);
    let mut primitives = Vec::with_capacity(2);
    if layout.first.size.x > 0.0 && layout.first.size.y > 0.0 {
        primitives.push(outlined(
            layout.first,
            0.0,
            fill,
            surface_token,
            1.0,
            0.0,
            desc.z,
        ));
    }
    if layout.second.size.x > 0.0 && layout.second.size.y > 0.0 {
        primitives.push(outlined(
            layout.second,
            0.0,
            fill,
            surface_token,
            1.0,
            0.0,
            desc.z,
        ));
    }
    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

/// 开箱即用的受控可交互分割面板组件。
///
/// 封装 [`SplitPaneDesc`]、受控比例、双钳制（默认 `[0.20, 0.80]` + `180px` 最小单栏）、
/// 等分磁吸、双击复位、顶部死区与预览/提交分离回调：
/// - 静态绘制 `1px–2px` 细线，悬停/拖拽/磁吸高亮 `2px–3px` 主题色，命中热区 `6px–8px`；
/// - 拖动过程中仅更新临时预览比例并触发 `on_ratio_change`，松手时单次触发 `on_ratio_commit`；
/// - 双击分隔条默认一键复位 `0.5` 并触发单次提交；配置 `on_handle_double_click` 后改由自定义回调接管并跳过默认均分复位。
#[derive(Clone)]
pub struct SplitPane {
    /// 底层分割面板几何与约束描述符。
    pub desc: SplitPaneDesc,
    /// 受控分割比例（`0.0..=1.0`，非拖动期间每帧同步至 [`SplitPaneState`]）。
    pub initial_ratio: f32,
    /// 配色令牌。
    pub tokens: SplitPaneTokens,
    /// 是否同时绘制两侧面板默认底色与边框（无自绘背景宿主时可开启）。
    pub paint_panes: bool,
    /// 面板背景填充令牌（`paint_panes == true` 时生效）。
    pub pane_fill: Token,
    /// 面板边框令牌（`paint_panes == true` 时生效）。
    pub pane_border: Token,
    /// 可选的外部布局分隔条矩形（缺省时由 `desc.rect` 与当前比例推算）。
    pub gutter_rect: Option<Rect>,
    /// 是否允许聚焦后通过方向键微调分隔条比例（默认 `true`）。
    pub keyboard_resize: bool,
    /// 实时预览比例变更回调（拖拽预览、双击复位与键盘微调时调用）。
    on_ratio_change: Option<Arc<dyn Fn(f32) + Send + Sync>>,
    /// 单次提交回调（拖拽松手、双击复位与键盘微调时触发）。
    on_ratio_commit: Option<Arc<dyn Fn(f32) + Send + Sync>>,
    /// 分隔条开始拖拽回调（左键按下命中分隔条并进入拖拽态时触发，适合用于过渡动画抢占吸附）。
    on_drag_start: Option<Arc<dyn Fn() + Send + Sync>>,
    /// 可选分隔条双击自定义回调（默认 `None` 时双击复位至 `0.5`；设置后触发该回调并跳过默认均分复位）。
    on_handle_double_click: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl fmt::Debug for SplitPane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SplitPane")
            .field("desc", &self.desc)
            .field("initial_ratio", &self.initial_ratio)
            .field("tokens", &self.tokens)
            .field("paint_panes", &self.paint_panes)
            .field("keyboard_resize", &self.keyboard_resize)
            .field("has_on_ratio_change", &self.on_ratio_change.is_some())
            .field("has_on_ratio_commit", &self.on_ratio_commit.is_some())
            .field("has_on_drag_start", &self.on_drag_start.is_some())
            .field(
                "has_on_handle_double_click",
                &self.on_handle_double_click.is_some(),
            )
            .finish()
    }
}

impl SplitPane {
    /// 创建指定轴向的受控交互式分割面板。
    ///
    /// 默认启用 `[0.20, 0.80]` 比例钳制、`180.0` 最小面板像素与等分磁吸。
    #[must_use]
    pub fn new(axis: ScrollAxis) -> Self {
        let desc = SplitPaneDesc::new(Rect::ZERO, axis)
            .with_ratio_bounds(SPLIT_DEFAULT_MIN_RATIO, SPLIT_DEFAULT_MAX_RATIO)
            .with_minimums(SPLIT_DEFAULT_MIN_PANE_EXTENT, SPLIT_DEFAULT_MIN_PANE_EXTENT)
            .with_snap_to_equal(true);
        Self {
            desc,
            initial_ratio: 0.5,
            tokens: SplitPaneTokens::standard(),
            paint_panes: false,
            pane_fill: Token::SURFACE_RAISED,
            pane_border: Token::DIVIDER,
            gutter_rect: None,
            keyboard_resize: true,
            on_ratio_change: None,
            on_ratio_commit: None,
            on_drag_start: None,
            on_handle_double_click: None,
        }
    }

    /// 显式指定布局求解后的分隔条矩形，使渲染与命中热区对齐真实布局槽位。
    #[must_use]
    pub fn with_gutter_rect(mut self, gutter: Rect) -> Self {
        self.gutter_rect = Some(gutter);
        self
    }

    /// 创建左右并排的交互式分割面板（垂直分隔条，水平缩放光标）。
    #[must_use]
    pub fn horizontal() -> Self {
        Self::new(ScrollAxis::Horizontal)
    }

    /// 创建上下堆叠的交互式分割面板（水平分隔条，垂直缩放光标）。
    #[must_use]
    pub fn vertical() -> Self {
        Self::new(ScrollAxis::Vertical)
    }

    /// 创建带显式初始矩形的交互式分割面板。
    #[must_use]
    pub fn with_rect(rect: Rect, axis: ScrollAxis) -> Self {
        let mut pane = Self::new(axis);
        pane.desc.rect = rect;
        pane
    }

    /// 设置受控分割比例（`0.0..=1.0`）。
    #[must_use]
    pub fn with_ratio(mut self, ratio: f32) -> Self {
        self.initial_ratio = ratio.clamp(0.0, 1.0);
        self
    }

    /// 设置最小/最大比例钳制范围（`0.0..=1.0`）。
    #[must_use]
    pub fn with_ratio_bounds(mut self, min_ratio: f32, max_ratio: f32) -> Self {
        self.desc = self.desc.with_ratio_bounds(min_ratio, max_ratio);
        self
    }

    /// 设置最小分割比例。
    #[must_use]
    pub fn with_min_ratio(mut self, min_ratio: f32) -> Self {
        self.desc = self.desc.with_min_ratio(min_ratio);
        self
    }

    /// 设置最大分割比例。
    #[must_use]
    pub fn with_max_ratio(mut self, max_ratio: f32) -> Self {
        self.desc = self.desc.with_max_ratio(max_ratio);
        self
    }

    /// 设置两侧面板允许的最小像素长度。
    #[must_use]
    pub fn with_minimums(mut self, first: f32, second: f32) -> Self {
        self.desc = self.desc.with_minimums(first, second);
        self
    }

    /// 设置分隔热区厚度（逻辑像素，建议 `6.0..=8.0`）。
    #[must_use]
    pub fn with_handle_size(mut self, handle_size: f32) -> Self {
        self.desc = self.desc.with_handle(handle_size);
        self
    }

    /// 设置分隔视觉细线厚度（逻辑像素，`1.0..=2.0`）。
    #[must_use]
    pub fn with_divider_size(mut self, divider_size: f32) -> Self {
        self.desc = self.desc.with_divider_size(divider_size);
        self
    }

    /// 开启或关闭等分位磁吸（阈值 `handle_size * 2.0`）。
    #[must_use]
    pub fn with_snap_to_equal(mut self, enabled: bool) -> Self {
        self.desc = self.desc.with_snap_to_equal(enabled);
        self
    }

    /// 设置水平分栏纵向分隔条的顶部死区高度（像素，默认 `0.0`）。
    #[must_use]
    pub fn with_top_dead_zone(mut self, top_dead_zone: f32) -> Self {
        self.desc = self.desc.with_top_dead_zone(top_dead_zone);
        self
    }

    /// 替换配色令牌。
    #[must_use]
    pub fn with_tokens(mut self, tokens: SplitPaneTokens) -> Self {
        self.tokens = tokens;
        self
    }

    /// 开启并配置两侧面板的默认背景填充与边框令牌。
    #[must_use]
    pub fn with_panes_background(mut self, fill: Token, border: Token) -> Self {
        self.paint_panes = true;
        self.pane_fill = fill;
        self.pane_border = border;
        self
    }

    /// 设置绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.desc.z = z;
        self
    }

    /// 开启或关闭键盘方向键调宽（默认 `true`；关闭后方向键不会被分隔条消费）。
    #[must_use]
    pub fn with_keyboard_resize(mut self, enabled: bool) -> Self {
        self.keyboard_resize = enabled;
        self
    }

    /// 注册比例预览/变更回调（在拖拽预览、双击复位或键盘微调导致有效比例变更时调用）。
    #[must_use]
    pub fn on_ratio_change(mut self, cb: impl Fn(f32) + Send + Sync + 'static) -> Self {
        self.on_ratio_change = Some(Arc::new(cb));
        self
    }

    /// 注册单次提交回调（拖拽松手、双击复位或键盘微调完成时触发，适合写回外部受控状态或撤销栈）。
    #[must_use]
    pub fn on_ratio_commit(mut self, cb: impl Fn(f32) + Send + Sync + 'static) -> Self {
        self.on_ratio_commit = Some(Arc::new(cb));
        self
    }

    /// 注册分隔条拖拽启动回调（按下分隔条并进入拖拽态时触发，适合用于可折叠面板过渡动画抢占吸附）。
    #[must_use]
    pub fn on_drag_start(mut self, cb: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_drag_start = Some(Arc::new(cb));
        self
    }

    /// 注册分隔条双击自定义回调（默认 `None` 时双击复位至 `0.5`；设置后双击分隔条触发该回调并跳过默认均分复位）。
    #[must_use]
    pub fn on_handle_double_click(mut self, cb: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_handle_double_click = Some(Arc::new(cb));
        self
    }

    /// 计算给定状态在目标矩形下的三段布局。
    #[must_use]
    pub fn layout_in(&self, state: &SplitPaneState, rect: Rect) -> SplitLayout {
        let mut desc = self.desc.clone();
        desc.rect = rect;
        state.layout(&desc)
    }

    /// 触发实时预览变更回调。
    fn notify_if_changed(&self, prev_ratio: f32, new_ratio: f32) {
        if (new_ratio - prev_ratio).abs() > 1e-5 {
            if let Some(cb) = &self.on_ratio_change {
                cb(new_ratio);
            }
        }
    }

    /// 触发单次提交回调。
    fn notify_commit(&self, committed_ratio: f32) {
        if let Some(cb) = &self.on_ratio_commit {
            cb(committed_ratio);
        }
    }
}

impl UiWidget for SplitPane {
    type State = SplitPaneState;

    fn initial_state(&self) -> Self::State {
        SplitPaneState::new(self.desc.clamp_ratio(self.initial_ratio))
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            self.desc.rect.width().max(240.0),
            self.desc.rect.height().max(160.0),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.desc.clone();
            desc.rect = rect;
            let prev_ratio = state.effective_ratio(&desc);
            let prev_dragging = state.dragging;
            let prev_collapsed = state.collapsed;
            let prev_snapped = state.snapped;
            let mut committed: Option<f32> = None;
            let mut custom_double_clicked = false;

            match event {
                WidgetInputEvent::PointerDown {
                    pos, click_count, ..
                } => {
                    // 优先采用显式覆写的分隔条槽位（如可折叠分栏过渡期紧贴外层槽位边缘的动态分隔条），
                    // 否则直接以当前帧布局容器 `rect` 与当前生效比例计算分隔条位置。
                    let base_gutter = self
                        .gutter_rect
                        .unwrap_or_else(|| state.layout(&desc).gutter);
                    let hit_gutter = desc.interactive_gutter(base_gutter);
                    if hit_gutter.contains_point(*pos) {
                        if *click_count >= 2 {
                            if let Some(cb) = &self.on_handle_double_click {
                                state.end_drag();
                                cb();
                                custom_double_clicked = true;
                            } else {
                                let reset_ratio = state.reset_to_equal(&desc);
                                if (reset_ratio - prev_ratio).abs() > 1e-5 {
                                    committed = Some(reset_ratio);
                                }
                            }
                        } else {
                            state.begin_drag(&desc, *pos);
                            if !prev_dragging
                                && state.dragging
                                && let Some(cb) = &self.on_drag_start
                            {
                                cb();
                            }
                        }
                    }
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if state.dragging {
                        state.drag_to_preview(&desc, *pos);
                    }
                }
                WidgetInputEvent::PointerUp { .. } => {
                    if state.dragging {
                        committed = state.commit_drag(&desc);
                    }
                }
                WidgetInputEvent::Command { id, .. } if self.keyboard_resize => {
                    use unbound_input::commands::builtin_commands as bc;
                    let split_key = match (desc.is_horizontal(), id.as_str()) {
                        (true, bc::NAV_LEFT) => Some(SplitKey::Back),
                        (true, bc::NAV_RIGHT) => Some(SplitKey::Forward),
                        (false, bc::NAV_UP) => Some(SplitKey::Back),
                        (false, bc::NAV_DOWN) => Some(SplitKey::Forward),
                        _ => None,
                    };
                    if let Some(k) = split_key {
                        if reduce_split_key(&desc, state, k) {
                            committed = Some(state.effective_ratio(&desc));
                        }
                    }
                }
                _ => {}
            }

            let new_ratio = state.effective_ratio(&desc);
            self.notify_if_changed(prev_ratio, new_ratio);
            if let Some(ratio) = committed {
                self.notify_commit(ratio);
            }
            (new_ratio - prev_ratio).abs() > 1e-5
                || state.dragging != prev_dragging
                || state.collapsed != prev_collapsed
                || state.snapped != prev_snapped
                || committed.is_some()
                || custom_double_clicked
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.desc.clone();
        desc.rect = rect;
        let mut out =
            draw_split_pane_with_gutter(node, &desc, state, control, self.tokens, self.gutter_rect);
        if self.paint_panes {
            let panes = emit_split_pane_panes(&desc, state, self.pane_fill, self.pane_border);
            let mut merged = Vec::with_capacity(panes.primitives.len() + out.primitives.len());
            merged.extend(panes.primitives);
            merged.extend(out.primitives);
            out.primitives = merged;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> SplitPaneDesc {
        SplitPaneDesc::horizontal(Rect::new(0.0, 0.0, 500.0, 300.0))
    }

    #[test]
    fn the_gutter_separates_two_disjoint_panes() {
        let desc = desc();
        let layout = SplitPaneState::new(0.5).layout(&desc);
        assert_eq!(layout.first.origin.x, 0.0);
        assert_eq!(layout.first.size.x, 246.0);
        assert_eq!(layout.gutter.origin.x, 246.0);
        assert_eq!(layout.gutter.size.x, 8.0);
        assert_eq!(layout.second.origin.x, 254.0);
        assert_eq!(layout.second.size.x, 246.0);
    }

    #[test]
    fn a_vertical_split_stacks_along_y() {
        let desc = SplitPaneDesc::vertical(Rect::new(0.0, 0.0, 300.0, 500.0));
        let layout = SplitPaneState::new(0.25).layout(&desc);
        assert_eq!(layout.first.size.y, 123.0);
        assert_eq!(layout.gutter.origin.y, 123.0);
        assert_eq!(layout.gutter.size.y, 8.0);
        assert_eq!(layout.second.origin.y, 131.0);
        assert_eq!(layout.second.size.y, 369.0);
    }

    #[test]
    fn the_minimum_sizes_clamp_the_ratio() {
        let desc = desc().with_minimums(100.0, 100.0);
        let mut state = SplitPaneState::new(0.5);
        assert_eq!(state.effective_ratio(&desc), 0.5);

        state.drag_to(&desc, Vec2::new(0.0, 0.0));
        assert_eq!(state.effective_ratio(&desc), 0.5, "drag_to needs a begin");

        state.begin_drag(&desc, Vec2::new(250.0, 150.0));
        state.drag_to(&desc, Vec2::new(0.0, 150.0));
        assert!((state.effective_ratio(&desc) - 100.0 / 492.0).abs() < 1e-4);

        state.drag_to(&desc, Vec2::new(500.0, 150.0));
        assert!((state.effective_ratio(&desc) - (1.0 - 100.0 / 492.0)).abs() < 1e-4);
    }

    #[test]
    fn dragging_follows_the_pointer_and_ends_on_release() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        state.begin_drag(&desc, Vec2::new(246.0, 150.0));
        assert!(state.dragging);
        state.drag_to(&desc, Vec2::new(123.0, 150.0));
        assert!((state.ratio - 0.25).abs() < 1e-4);
        assert!((state.layout(&desc).first.size.x - 123.0).abs() < 1e-4);
        state.end_drag();
        assert!(!state.dragging);
        state.drag_to(&desc, Vec2::new(400.0, 150.0));
        assert!((state.ratio - 0.25).abs() < 1e-4, "released drag is inert");
    }

    #[test]
    fn double_click_collapses_and_restores_the_second_pane() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        state.toggle_collapsed(SplitSide::Second);
        assert_eq!(state.collapsed, Some(SplitSide::Second));
        let layout = state.layout(&desc);
        assert_eq!(layout.second.size.x, 0.0);
        assert_eq!(layout.first.size.x, 492.0);
        assert_eq!(layout.gutter.origin.x, 492.0);

        state.toggle_collapsed(SplitSide::Second);
        assert_eq!(state.collapsed, None);
        assert!((state.layout(&desc).first.size.x - 246.0).abs() < 1e-4);
    }

    #[test]
    fn collapsing_the_first_pane_moves_the_gutter_to_the_origin() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        state.toggle_collapsed(SplitSide::First);
        let layout = state.layout(&desc);
        assert_eq!(layout.first.size.x, 0.0);
        assert_eq!(layout.gutter.origin.x, 0.0);
        assert_eq!(layout.second.origin.x, 8.0);
        assert_eq!(layout.second.size.x, 492.0);
    }

    #[test]
    fn dragging_a_collapsed_split_expands_it() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        state.toggle_collapsed(SplitSide::Second);
        state.begin_drag(&desc, Vec2::new(492.0, 150.0));
        assert_eq!(state.collapsed, None);
        assert!(state.dragging);
    }

    #[test]
    fn the_gutter_is_pickable_with_the_resize_cursor() {
        let desc = desc();
        let tokens = SplitPaneTokens::standard();
        let output = emit_split_pane(
            7,
            &desc,
            &SplitPaneState::new(0.5),
            ControlState::default(),
            tokens,
        );
        let hit = output.hit.expect("the gutter is always pickable");
        assert_eq!(hit.node, 7);
        assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));
        assert!(output.focusable);
        let a11y = output.a11y.expect("a splitter is reachable");
        assert_eq!(a11y.role, Role::Splitter);
        assert_eq!(a11y.value, "50%");
    }

    #[test]
    fn a_vertical_split_uses_the_north_south_cursor() {
        let desc = SplitPaneDesc::vertical(Rect::new(0.0, 0.0, 200.0, 400.0));
        let output = emit_split_pane(
            1,
            &desc,
            &SplitPaneState::new(0.5),
            ControlState::default(),
            SplitPaneTokens::standard(),
        );
        assert_eq!(
            output.hit.expect("pickable").cursor,
            Some(CursorKind::ResizeNorthSouth)
        );
    }

    #[test]
    fn a_hovered_gutter_paints_the_active_tokens() {
        let desc = desc();
        let tokens = SplitPaneTokens::standard();
        let output = emit_split_pane(
            1,
            &desc,
            &SplitPaneState::new(0.5),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.track_active.raw() as u32
        );
    }

    #[test]
    fn a_disabled_split_is_not_pickable() {
        let desc = desc();
        let output = emit_split_pane(
            1,
            &desc,
            &SplitPaneState::new(0.5),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            SplitPaneTokens::standard(),
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }

    #[test]
    fn arrow_keys_nudge_and_saturate_at_the_minimums() {
        let desc = desc().with_minimums(50.0, 50.0);
        let mut state = SplitPaneState::new(0.5);
        assert!(reduce_split_key(&desc, &mut state, SplitKey::Forward));
        assert!((state.ratio - 0.52).abs() < 1e-4);
        for _ in 0..200 {
            reduce_split_key(&desc, &mut state, SplitKey::Forward);
        }
        assert!((state.effective_ratio(&desc) - (1.0 - 50.0 / 492.0)).abs() < 1e-4);
    }

    #[test]
    fn collapse_and_expand_keys_are_idempotent() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        assert!(reduce_split_key(&desc, &mut state, SplitKey::Collapse));
        assert!(!reduce_split_key(&desc, &mut state, SplitKey::Collapse));
        assert!(reduce_split_key(&desc, &mut state, SplitKey::Expand));
        assert!(!reduce_split_key(&desc, &mut state, SplitKey::Expand));
        state.expand();
        assert!(!reduce_split_key(&desc, &mut state, SplitKey::Expand));
    }

    #[test]
    fn impossible_minimums_collapse_to_the_midpoint() {
        let desc =
            SplitPaneDesc::horizontal(Rect::new(0.0, 0.0, 100.0, 50.0)).with_minimums(200.0, 200.0);
        let (low, high) = desc.ratio_bounds();
        assert_eq!(low, high);
        assert_eq!(desc.clamp_ratio(0.1), 0.5);
    }

    #[test]
    fn split_pane_widget_drags_clamps_and_fires_preview_and_commit_callbacks() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let preview_calls = Arc::new(AtomicU32::new(0));
        let commit_calls = Arc::new(AtomicU32::new(0));
        let last_preview = Arc::new(std::sync::Mutex::new(0.0_f32));
        let last_commit = Arc::new(std::sync::Mutex::new(0.0_f32));
        let preview_calls_c = Arc::clone(&preview_calls);
        let commit_calls_c = Arc::clone(&commit_calls);
        let last_preview_c = Arc::clone(&last_preview);
        let last_commit_c = Arc::clone(&last_commit);

        let rect = Rect::new(0.0, 0.0, 1000.0, 200.0);
        let widget = SplitPane::with_rect(rect, ScrollAxis::Horizontal)
            .with_ratio(0.5)
            .with_ratio_bounds(0.2, 0.8)
            .with_handle_size(8.0)
            .with_divider_size(2.0)
            .on_ratio_change(move |r| {
                preview_calls_c.fetch_add(1, Ordering::Relaxed);
                *last_preview_c.lock().expect("lock") = r;
            })
            .on_ratio_commit(move |r| {
                commit_calls_c.fetch_add(1, Ordering::Relaxed);
                *last_commit_c.lock().expect("lock") = r;
            });

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut state = widget.initial_state();
        let out = widget.emit_laid_out(1, rect, ControlState::default(), &state, &mut text_ctx);
        let hit = out.hit.expect("split pane gutter hit");
        assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));

        // 悬停高亮应发射 Active 态色标。
        let hover_ctrl = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        let hover_out = widget.emit_laid_out(1, rect, hover_ctrl, &state, &mut text_ctx);
        assert_eq!(
            hover_out.primitives[0].fill_token_or_uv,
            SplitPaneTokens::standard().track_active.raw() as u32
        );

        // 拖拽至最右侧：预览比例被 max_ratio=0.8 钳制，松手前不触发 commit。
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(500.0, 100.0),
                click_count: 1,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(state.dragging);
        let changed = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag {
                pos: Vec2::new(980.0, 100.0),
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(changed);
        assert!((state.effective_ratio(&widget.desc) - 0.8).abs() < 1e-3);
        assert!(
            (state.ratio - 0.5).abs() < 1e-3,
            "committed ratio stays unchanged during drag"
        );
        assert!(preview_calls.load(Ordering::Relaxed) >= 1);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 0);
        assert!((*last_preview.lock().expect("lock") - 0.8).abs() < 1e-3);

        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(980.0, 100.0),
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(!state.dragging);
        assert!((state.ratio - 0.8).abs() < 1e-3);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 1);
        assert!((*last_commit.lock().expect("lock") - 0.8).abs() < 1e-3);
    }

    #[test]
    fn split_pane_snap_double_click_reset_and_top_dead_zone() {
        let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
        let widget = SplitPane::with_rect(rect, ScrollAxis::Horizontal)
            .with_ratio(0.35)
            .with_handle_size(6.0)
            .with_top_dead_zone(40.0);
        let mut state = widget.initial_state();
        let gutter_x = state.layout(&widget.desc).gutter.center().x;

        // 点击顶部死区（y=20 < 40）不得进入拖拽。
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 20.0),
                click_count: 1,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(!state.dragging);

        // 点击有效热区并拖至距离中线 8px 处（阈值 6*2=12px），应磁吸至 0.5。
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 200.0),
                click_count: 1,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(state.dragging);
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag {
                pos: Vec2::new(508.0, 200.0),
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(state.snapped);
        assert!((state.effective_ratio(&widget.desc) - 0.5).abs() < 1e-4);

        // 拖至 700px 并松手，再双击分隔条复位 0.5。
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag {
                pos: Vec2::new(700.0, 200.0),
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(!state.snapped);
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(700.0, 200.0),
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(state.ratio > 0.65);

        let new_gutter_x = state.layout(&widget.desc).gutter.center().x;
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(new_gutter_x, 200.0),
                click_count: 2,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).consumed;
        assert!(!state.dragging);
        assert!((state.ratio - 0.5).abs() < 1e-4);
    }

    #[test]
    fn emit_laid_out_aligns_divider_with_outer_rect_and_optional_gutter() {
        let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
        let widget = SplitPane::horizontal().with_ratio(0.5);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let state = widget.initial_state();
        let out = widget.emit_laid_out(1, rect, ControlState::default(), &state, &mut text_ctx);
        let divider = out.primitives[0];
        let divider_center_x = divider.local_pos[0] + divider.size[0] * 0.5;
        assert!((divider_center_x - 400.0).abs() < 1e-3);
        assert!((out.hit.expect("hit").bounds.center().x - 400.0).abs() < 1e-3);

        let override_gutter = Rect::new(350.0, 0.0, 8.0, 600.0);
        let overridden = widget.with_gutter_rect(override_gutter).emit_laid_out(
            1,
            rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        let overridden_div = overridden.primitives[0];
        let overridden_center_x = overridden_div.local_pos[0] + overridden_div.size[0] * 0.5;
        assert!((overridden_center_x - 354.0).abs() < 1e-3);
        assert!((overridden.hit.expect("hit").bounds.center().x - 354.0).abs() < 1e-3);
    }

    #[test]
    fn keyboard_resize_guard_blocks_arrow_keys_when_disabled() {
        let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
        let cmd = WidgetInputEvent::Command {
            id: unbound_input::commands::CommandId::new(
                unbound_input::commands::builtin_commands::NAV_RIGHT,
            ),
            phase: unbound_input::TriggerPhase::Press,
        };

        let enabled = SplitPane::horizontal().with_ratio(0.5);
        assert!(enabled.keyboard_resize);
        let mut enabled_state = enabled.initial_state();
        assert!(enabled.reduce(&mut enabled_state, rect, &cmd, &crate::WidgetReduceCtx::default()).consumed);
        assert!(enabled_state.ratio > 0.5);

        let disabled = SplitPane::horizontal()
            .with_ratio(0.5)
            .with_keyboard_resize(false);
        assert!(!disabled.keyboard_resize);
        let mut disabled_state = disabled.initial_state();
        assert!(!disabled.reduce(&mut disabled_state, rect, &cmd, &crate::WidgetReduceCtx::default()).consumed);
        assert!((disabled_state.ratio - 0.5).abs() < 1e-6);
    }

    #[test]
    fn on_handle_double_click_overrides_default_reset_while_preserving_drag_and_keyboard() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);

        // 1. 未配置自定义回调时，默认行为保持不变：双击复位至 0.5 并触发比例变更与提交回调。
        let default_changes = Arc::new(AtomicU32::new(0));
        let default_commits = Arc::new(AtomicU32::new(0));
        let default_changes_c = Arc::clone(&default_changes);
        let default_commits_c = Arc::clone(&default_commits);
        let default_widget = SplitPane::with_rect(rect, ScrollAxis::Horizontal)
            .with_ratio(0.35)
            .with_handle_size(6.0)
            .on_ratio_change(move |_| {
                default_changes_c.fetch_add(1, Ordering::Relaxed);
            })
            .on_ratio_commit(move |_| {
                default_commits_c.fetch_add(1, Ordering::Relaxed);
            });
        assert!(default_widget.on_handle_double_click.is_none());
        let mut default_state = default_widget.initial_state();
        let default_gutter_x = default_state.layout(&default_widget.desc).gutter.center().x;
        let default_outcome = default_widget.reduce(
            &mut default_state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(default_gutter_x, 200.0),
                click_count: 2,
                shift: false,
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(default_outcome.consumed);
        assert!((default_state.ratio - 0.5).abs() < 1e-4);
        assert_eq!(default_changes.load(Ordering::Relaxed), 1);
        assert_eq!(default_commits.load(Ordering::Relaxed), 1);

        // 2. 配置自定义双击回调后：双击分隔条仅触发自定义回调并跳过均分复位。
        let double_click_calls = Arc::new(AtomicU32::new(0));
        let change_calls = Arc::new(AtomicU32::new(0));
        let commit_calls = Arc::new(AtomicU32::new(0));
        let double_click_calls_c = Arc::clone(&double_click_calls);
        let change_calls_c = Arc::clone(&change_calls);
        let commit_calls_c = Arc::clone(&commit_calls);

        let widget = SplitPane::with_rect(rect, ScrollAxis::Horizontal)
            .with_ratio(0.35)
            .with_handle_size(6.0)
            .with_top_dead_zone(40.0)
            .on_ratio_change(move |_| {
                change_calls_c.fetch_add(1, Ordering::Relaxed);
            })
            .on_ratio_commit(move |_| {
                commit_calls_c.fetch_add(1, Ordering::Relaxed);
            })
            .on_handle_double_click(move || {
                double_click_calls_c.fetch_add(1, Ordering::Relaxed);
            });
        let mut state = widget.initial_state();
        let gutter_x = state.layout(&widget.desc).gutter.center().x;

        // 顶部死区内的双击不触发自定义回调。
        let dead_zone_outcome = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 20.0),
                click_count: 2,
                shift: false,
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(!dead_zone_outcome.consumed);
        assert_eq!(double_click_calls.load(Ordering::Relaxed), 0);

        // 有效热区双击触发自定义回调、消费事件，且不进入拖拽、不复位至 0.5、不误触发比例回调。
        let dbl_outcome = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 200.0),
                click_count: 2,
                shift: false,
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(dbl_outcome.consumed);
        assert!(!state.dragging);
        assert!((state.ratio - 0.35).abs() < 1e-4);
        assert_eq!(double_click_calls.load(Ordering::Relaxed), 1);
        assert_eq!(change_calls.load(Ordering::Relaxed), 0);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 0);

        // 3. 单击拖拽仍保持原有预览与松手提交行为，不触发双击回调。
        let down_outcome = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 200.0),
                click_count: 1,
                shift: false,
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(down_outcome.consumed);
        assert!(state.dragging);
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag {
                pos: Vec2::new(620.0, 200.0),
            },
            &crate::WidgetReduceCtx::default(),
        );
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(620.0, 200.0),
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(!state.dragging);
        assert!(state.ratio > 0.60);
        assert_eq!(double_click_calls.load(Ordering::Relaxed), 1);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 1);

        // 4. 键盘方向键微调仍保持原有行为，不触发双击回调。
        let ratio_before_key = state.ratio;
        let cmd = WidgetInputEvent::Command {
            id: unbound_input::commands::CommandId::new(
                unbound_input::commands::builtin_commands::NAV_RIGHT,
            ),
            phase: unbound_input::TriggerPhase::Press,
        };
        let key_outcome = widget.reduce(&mut state, rect, &cmd, &crate::WidgetReduceCtx::default());
        assert!(key_outcome.consumed);
        assert!(state.ratio > ratio_before_key);
        assert_eq!(double_click_calls.load(Ordering::Relaxed), 1);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 2);
    }
}
