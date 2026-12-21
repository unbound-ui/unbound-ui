//! lang-allow: 中文注释与文档
//! `AppContext` 的 `focus` 域方法实现。

use crate::AppContext;
use unbound_input::{FocusId, FocusVisualPolicy, FocusVisualState, ScopeId};

impl AppContext {
    /// 返回当前顶层窗口是否处于激活聚焦态。
    #[must_use]
    pub const fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    /// 设置焦点环视觉显示策略（同步更新当前上下文并入队同步至 [`FocusManager`]）。
    pub fn set_focus_visual_policy(&mut self, policy: FocusVisualPolicy) {
        self.focus_visual_policy = policy;
        self.pending_focus_visual_policy = Some(policy);
    }

    /// 读取当前焦点环视觉显示策略。
    #[must_use]
    pub const fn focus_visual_policy(&self) -> FocusVisualPolicy {
        self.focus_visual_policy
    }

    /// 取出待同步至 [`FocusManager`] 的焦点视觉策略变更。
    pub fn take_pending_focus_visual_policy(&mut self) -> Option<FocusVisualPolicy> {
        self.pending_focus_visual_policy.take()
    }

    pub(crate) fn on_scale_osd_window_focus_changed(&mut self, focused: bool) -> bool {
        let changed = self.scale_osd.on_window_focus_changed(focused);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        changed
    }

    /// 返回当前聚焦节点的 [`FocusId`]。
    #[must_use]
    pub const fn focused_id(&self) -> Option<FocusId> {
        self.focused_id
    }

    /// 返回当前聚焦节点的原始 `u64` 键。
    #[must_use]
    pub fn focused_raw(&self) -> Option<u64> {
        self.focused_id.map(FocusId::raw)
    }

    /// 判断指定节点是否为当前聚焦节点。
    #[must_use]
    pub fn is_focused(&self, id: impl Into<FocusId>) -> bool {
        self.focused_id == Some(id.into())
    }

    /// 判断指定焦点作用域自身是否为当前直接聚焦目标。
    #[must_use]
    pub fn is_scope_focused(&self, scope_id: ScopeId) -> bool {
        self.focused_id == Some(scope_id.as_focus_id())
    }

    /// 判断当前焦点是否位于指定焦点作用域（或其任意后代节点）内部。
    #[must_use]
    pub fn is_focus_within(&self, scope_id: ScopeId) -> bool {
        self.focused_id.is_some()
            && (self.focused_id == Some(scope_id.as_focus_id())
                || self.focused_scope_ancestors.contains(&scope_id))
    }

    /// 查询指定节点当前应呈现的焦点与焦点环视觉状态。
    #[must_use]
    pub fn focus_visual(&self, id: impl Into<FocusId>) -> FocusVisualState {
        let focused = self.focused_id == Some(id.into());
        let show_focus_ring = focused
            && self.window_focused
            && match self.focus_visual_policy {
                FocusVisualPolicy::Auto => self.focus_visual_active,
                FocusVisualPolicy::Always => true,
                FocusVisualPolicy::Never => false,
            };
        FocusVisualState {
            focused,
            show_focus_ring,
        }
    }

    /// 仅在当前事件未被内置控件消费时执行应用层兜底路由闭包，并返回其结果。
    ///
    /// 若事件已被控件消费（[`Self::is_widget_consumed`] 为 `true`），直接跳过兜底闭包并返回 `None`，
    /// 消除业务层重复手写 `!ctx.is_widget_consumed()` 守卫。
    #[inline]
    pub fn route_if_unconsumed<R>(&self, fallback: impl FnOnce() -> R) -> Option<R> {
        if self.is_widget_consumed() {
            None
        } else {
            Some(fallback())
        }
    }

    /// 仅在当前事件未被内置控件消费且未处于 IME 预编辑态时执行应用层兜底路由闭包。
    #[inline]
    pub fn route_if_unconsumed_non_ime<R>(&self, fallback: impl FnOnce() -> R) -> Option<R> {
        if self.is_widget_consumed() || self.ime_preedit_active() {
            None
        } else {
            Some(fallback())
        }
    }
}
