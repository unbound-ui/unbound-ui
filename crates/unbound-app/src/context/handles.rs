//! lang-allow: 中文注释与文档
//! `AppContext` 紧凑域能力句柄。
//!
//! 将焦点、滚动、浮层、资产、表单/日期格式化与动效相关的读取与变更操作收拢至
//! 独立句柄，集中维护各域不变量，避免巨型 `AppContext` 表面持续膨胀。

use std::time::Duration;

use unbound_anim::MotionPolicy;
use unbound_input::{FocusId, FocusVisualPolicy, FocusVisualState, ScopeId};
use unbound_math::{Rect, Vec2};
use unbound_theme::ThemeTransitionConfig;
use unbound_widgets::{PersistKey, ScrollbarAxis};

use crate::context::AppContext;
use crate::core_types::{EdgeAutoScrollLease, ScrollCommand};
use crate::date_time::{
    CalendarDate, DateTimeFormatSettings, DateTimeFormatter, ResolvedDateTimeFormat,
    SystemDateTimeFormat,
};

/// 焦点域只读能力句柄。
pub struct FocusHandle<'a> {
    ctx: &'a AppContext,
}

impl<'a> FocusHandle<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a AppContext) -> Self {
        Self { ctx }
    }

    /// 窗口当前是否持有操作系统键盘焦点。
    #[inline]
    #[must_use]
    pub const fn is_window_focused(&self) -> bool {
        self.ctx.is_window_focused()
    }

    /// 当前聚焦节点的 [`FocusId`]（无焦点返回 `None`）。
    #[inline]
    #[must_use]
    pub const fn focused_id(&self) -> Option<FocusId> {
        self.ctx.focused_id()
    }

    /// 当前聚焦节点的原始内部键（无焦点返回 `None`）。
    #[inline]
    #[must_use]
    pub fn focused_raw(&self) -> Option<u64> {
        self.ctx.focused_raw()
    }

    /// 判断指定逻辑键节点当前是否拥有焦点。
    #[inline]
    #[must_use]
    pub fn is_focused(&self, id: impl Into<FocusId>) -> bool {
        self.ctx.is_focused(id)
    }

    /// 判断指定焦点作用域是否拥有焦点。
    #[inline]
    #[must_use]
    pub fn is_scope_focused(&self, scope_id: ScopeId) -> bool {
        self.ctx.is_scope_focused(scope_id)
    }

    /// 判断焦点是否位于指定作用域或其后代内。
    #[inline]
    #[must_use]
    pub fn is_focus_within(&self, scope_id: ScopeId) -> bool {
        self.ctx.is_focus_within(scope_id)
    }

    /// 查询当前焦点框可见性策略。
    #[inline]
    #[must_use]
    pub const fn visual_policy(&self) -> FocusVisualPolicy {
        self.ctx.focus_visual_policy()
    }

    /// 查询指定节点当前的焦点视觉态。
    #[inline]
    #[must_use]
    pub fn visual(&self, id: impl Into<FocusId>) -> FocusVisualState {
        self.ctx.focus_visual(id)
    }
}

/// 焦点域可变能力句柄。
pub struct FocusHandleMut<'a> {
    ctx: &'a mut AppContext,
}

impl<'a> FocusHandleMut<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a mut AppContext) -> Self {
        Self { ctx }
    }

    /// 更新焦点视觉策略并标记运行时同步。
    #[inline]
    pub fn set_visual_policy(&mut self, policy: FocusVisualPolicy) {
        self.ctx.set_focus_visual_policy(policy);
    }

    /// 消费待下发的焦点视觉策略变更。
    #[inline]
    pub fn take_pending_visual_policy(&mut self) -> Option<FocusVisualPolicy> {
        self.ctx.take_pending_focus_visual_policy()
    }
}

/// 滚动域只读能力句柄。
pub struct ScrollHandle<'a> {
    ctx: &'a AppContext,
}

impl<'a> ScrollHandle<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a AppContext) -> Self {
        Self { ctx }
    }

    /// 读取指定滚动容器的当前偏移量。
    #[inline]
    #[must_use]
    pub fn offset(&self, area_id: u64) -> Vec2 {
        self.ctx.scroll_offset(area_id)
    }

    /// 读取指定滚动容器的最大可滚动偏移量。
    #[inline]
    #[must_use]
    pub fn max_offset(&self, area_id: u64) -> Vec2 {
        self.ctx.scroll_max_offset(area_id)
    }

    /// 指定容器的滚动条是否处于悬停态。
    #[inline]
    #[must_use]
    pub fn is_scrollbar_hovered(&self, key: u64) -> bool {
        self.ctx.is_scrollbar_hovered(key)
    }

    /// 指定容器的滚动条是否正在被拖拽。
    #[inline]
    #[must_use]
    pub fn is_scrollbar_dragging(&self, key: u64) -> bool {
        self.ctx.is_scrollbar_dragging(key)
    }

    /// 当前是否有任意滚动条正在被拖拽。
    #[inline]
    #[must_use]
    pub fn is_any_scrollbar_dragging(&self) -> bool {
        self.ctx.is_any_scrollbar_dragging()
    }

    /// 获取指定滚动条轨道矩形。
    #[inline]
    #[must_use]
    pub fn track_rect(&self, key: u64, axis: ScrollbarAxis) -> Option<Rect> {
        self.ctx.scrollbar_track_rect(key, axis)
    }

    /// 获取指定滚动条滑块矩形。
    #[inline]
    #[must_use]
    pub fn thumb_rect(&self, key: u64, axis: ScrollbarAxis) -> Option<Rect> {
        self.ctx.scrollbar_thumb_rect(key, axis)
    }

    /// 获取当前边缘自动滚动租约。
    #[inline]
    #[must_use]
    pub const fn edge_autoscroll(&self) -> Option<EdgeAutoScrollLease> {
        self.ctx.edge_autoscroll()
    }

    /// 设置滚动偏移并同步脏状态（只读借用经内部队列提交）。
    #[inline]
    pub fn set_offset(&self, key: u64, offset: Vec2) {
        self.ctx.set_scroll_offset(key, offset);
    }
}

/// 滚动域可变能力句柄。
pub struct ScrollHandleMut<'a> {
    ctx: &'a mut AppContext,
}

impl<'a> ScrollHandleMut<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a mut AppContext) -> Self {
        Self { ctx }
    }

    /// 立即滚动到目标偏移。
    #[inline]
    pub fn scroll_to(&mut self, area_id: u64, offset: Vec2) {
        self.ctx.scroll_to(area_id, offset);
    }

    /// 平滑滚动到目标偏移。
    #[inline]
    pub fn scroll_to_smooth(&mut self, area_id: u64, offset: Vec2) {
        self.ctx.scroll_to_smooth(area_id, offset);
    }

    /// 按增量相对滚动。
    #[inline]
    pub fn scroll_by(&mut self, area_id: u64, delta: Vec2) {
        self.ctx.scroll_by(area_id, delta);
    }

    /// 将指定目标矩形滚动至可见区域。
    #[inline]
    pub fn scroll_into_view(&mut self, area_id: u64, target: Rect) {
        self.ctx.scroll_into_view(area_id, target);
    }

    /// 重置指定容器的滚动偏移至顶部。
    #[inline]
    pub fn reset(&mut self, area_id: u64) {
        self.ctx.reset_scroll(area_id);
    }

    /// 标记指定滚动容器内容已就绪（用于延迟滚动目标落位）。
    #[inline]
    pub fn mark_content_ready(&mut self, key: impl Into<PersistKey>) {
        self.ctx.mark_scroll_content_ready(key);
    }

    /// 覆写待执行的延迟滚动目标偏移。
    #[inline]
    pub fn override_pending_target(&mut self, key: impl Into<PersistKey>, offset: Vec2) {
        self.ctx.override_pending_scroll_target(key, offset);
    }

    /// 设置边缘自动滚动租约。
    #[inline]
    pub fn set_edge_autoscroll(&mut self, lease: Option<EdgeAutoScrollLease>) {
        self.ctx.set_edge_autoscroll(lease);
    }

    /// 清除边缘自动滚动租约。
    #[inline]
    pub fn clear_edge_autoscroll(&mut self) {
        self.ctx.clear_edge_autoscroll();
    }

    /// 取出待执行的滚动命令队列。
    #[inline]
    pub(crate) fn drain_commands(&mut self) -> Vec<ScrollCommand> {
        std::mem::take(&mut self.ctx.scroll_commands)
    }
}

/// 浮层域只读能力句柄。
pub struct OverlayHandle<'a> {
    ctx: &'a AppContext,
}

impl<'a> OverlayHandle<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a AppContext) -> Self {
        Self { ctx }
    }

    /// 判断节点键是否位于任一活动浮层内。
    #[inline]
    #[must_use]
    pub fn is_node_in_overlay(&self, node: u64) -> bool {
        self.ctx.is_node_in_overlay(node)
    }

    /// 判断屏幕坐标是否命中任一活动浮层。
    #[inline]
    #[must_use]
    pub fn is_point_in_overlay(&self, pos: Vec2) -> bool {
        self.ctx.is_point_in_overlay(pos)
    }
}

/// 资产与媒体域能力句柄。
pub struct AssetsHandle<'a> {
    ctx: &'a AppContext,
}

impl<'a> AssetsHandle<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a AppContext) -> Self {
        Self { ctx }
    }

    /// 尝试从系统剪贴板读取 RGBA 图像数据。
    #[inline]
    pub fn try_clipboard_get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        self.ctx.try_clipboard_get_image_rgba()
    }
}

/// 表单与日期时间格式化域能力句柄（为后续双向代际同步预留正交接缝）。
pub struct FormHandle<'a> {
    ctx: &'a AppContext,
}

impl<'a> FormHandle<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a AppContext) -> Self {
        Self { ctx }
    }

    /// 当前日期时间格式化设置。
    #[inline]
    #[must_use]
    pub const fn date_time_format_settings(&self) -> DateTimeFormatSettings {
        self.ctx.date_time_format_settings()
    }

    /// 当前解析后的有效日期时间格式。
    #[inline]
    #[must_use]
    pub const fn resolved_date_time_format(&self) -> &ResolvedDateTimeFormat {
        self.ctx.resolved_date_time_format()
    }

    /// 当前系统日期时间格式探测快照。
    #[inline]
    #[must_use]
    pub const fn system_date_time_format(&self) -> &SystemDateTimeFormat {
        self.ctx.system_date_time_format()
    }

    /// 构造基于当前上下文的日期时间格式化器。
    #[inline]
    #[must_use]
    pub fn date_time_formatter(&self) -> DateTimeFormatter {
        self.ctx.date_time_formatter()
    }

    /// 格式化日期。
    #[inline]
    #[must_use]
    pub fn format_date(&self, date: CalendarDate) -> String {
        self.ctx.format_date(date)
    }
}

/// 动效域只读能力句柄。
pub struct MotionHandle<'a> {
    ctx: &'a AppContext,
}

impl<'a> MotionHandle<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a AppContext) -> Self {
        Self { ctx }
    }

    /// 当前生效的动效策略。
    #[inline]
    #[must_use]
    pub const fn policy(&self) -> MotionPolicy {
        self.ctx.motion_policy()
    }

    /// 当前是否启用减弱动效模式。
    #[inline]
    #[must_use]
    pub const fn reduced_motion(&self) -> bool {
        self.ctx.reduced_motion()
    }

    /// 当前帧是否请求了下一帧动画驱动。
    #[inline]
    #[must_use]
    pub fn is_animation_requested(&self) -> bool {
        self.ctx.is_animation_requested()
    }

    /// 请求下一帧动画调度。
    #[inline]
    pub fn request_frame(&self) {
        self.ctx.request_animation_frame();
    }

    /// 消费下一帧动画请求标志。
    #[inline]
    pub fn take_animation_requested(&self) -> bool {
        self.ctx.take_animation_requested()
    }
}

/// 动效域可变能力句柄。
pub struct MotionHandleMut<'a> {
    ctx: &'a mut AppContext,
}

impl<'a> MotionHandleMut<'a> {
    #[inline]
    pub(crate) fn new(ctx: &'a mut AppContext) -> Self {
        Self { ctx }
    }

    /// 更新动效策略。
    #[inline]
    pub fn set_policy(&mut self, policy: MotionPolicy) {
        self.ctx.set_motion_policy(policy);
    }

    /// 开关减弱动效模式。
    #[inline]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.ctx.set_reduced_motion(reduced);
    }

    /// 设置全局动效速度倍率。
    #[inline]
    pub fn set_speed_scale(&mut self, scale: f32) {
        self.ctx.set_motion_speed_scale(scale);
    }

    /// 更新主题过渡动画配置。
    #[inline]
    pub fn set_theme_transition(&mut self, config: ThemeTransitionConfig) {
        self.ctx.set_theme_transition(config);
    }

    /// 以毫秒数设置主题过渡时长。
    #[inline]
    pub fn set_theme_transition_millis(&mut self, ms: u32) {
        self.ctx.set_theme_transition_millis(ms);
    }

    /// 转换时长为饱和毫秒整数。
    #[inline]
    pub(crate) fn duration_ms(duration: Duration) -> u64 {
        crate::context::millis(duration)
    }
}
