//! lang-allow: 中文注释与文档
//! `ViewBuilder` 紧凑域能力句柄。
//!
//! 保留最高频核心构树原语（`container`、`row`、`column`、`text`、`button`、`spacer` 等）
//! 直挂 `ViewBuilder`，同时将焦点、滚动、表单与动效域能力收敛至独立紧凑句柄。

use unbound_input::ScopeId;
use unbound_math::{Rect, Vec2};
use unbound_widgets::ScrollbarAxis;

use crate::core_types::KeyDiscriminator;
use crate::view_builder::ViewBuilder;

/// 视图构建期焦点域能力句柄。
pub struct ViewFocusHandle<'r, 'a> {
    vb: &'r mut ViewBuilder<'a>,
}

impl<'r, 'a> ViewFocusHandle<'r, 'a> {
    #[inline]
    pub(crate) fn new(vb: &'r mut ViewBuilder<'a>) -> Self {
        Self { vb }
    }

    /// 窗口当前是否持有键盘焦点。
    #[inline]
    #[must_use]
    pub const fn window_focused(&self) -> bool {
        self.vb.window_focused()
    }

    /// 声明一个地标焦点作用域（参与 `F6` / `Shift+F6` 循环）。
    #[inline]
    pub fn landmark_scope(&mut self, id: ScopeId, build: impl FnOnce(&mut ViewBuilder<'a>)) {
        self.vb.landmark_scope(id, build);
    }

    /// 将焦点作用域绑定到局部快捷键上下文。
    #[inline]
    pub fn bind_shortcut_context(&mut self, scope: ScopeId, context: impl Into<String>) {
        self.vb.bind_scope_shortcut_context(scope, context);
    }
}

/// 视图构建期滚动域能力句柄。
pub struct ViewScrollHandle<'r, 'a> {
    vb: &'r mut ViewBuilder<'a>,
}

impl<'r, 'a> ViewScrollHandle<'r, 'a> {
    #[inline]
    pub(crate) fn new(vb: &'r mut ViewBuilder<'a>) -> Self {
        Self { vb }
    }

    /// 读取指定滚动容器的当前偏移量。
    #[inline]
    #[must_use]
    pub fn offset(&self, area_id: u64) -> Vec2 {
        self.vb.scroll_offset(area_id)
    }

    /// 读取指定滚动容器的最大偏移量。
    #[inline]
    #[must_use]
    pub fn max_offset(&self, area_id: u64) -> Vec2 {
        self.vb.scroll_max_offset(area_id)
    }

    /// 指定容器的滚动条是否正在拖拽。
    #[inline]
    #[must_use]
    pub fn is_dragging(&self, key: u64) -> bool {
        self.vb.is_scrollbar_dragging(key)
    }

    /// 指定容器的滚动条是否悬停。
    #[inline]
    #[must_use]
    pub fn is_hovered(&self, key: u64) -> bool {
        self.vb.is_scrollbar_hovered(key)
    }

    /// 获取指定滚动条轨道矩形。
    #[inline]
    #[must_use]
    pub fn track_rect(&self, key: u64, axis: ScrollbarAxis) -> Option<Rect> {
        self.vb.scrollbar_track_rect(key, axis)
    }

    /// 获取指定滚动条滑块矩形。
    #[inline]
    #[must_use]
    pub fn thumb_rect(&self, key: u64, axis: ScrollbarAxis) -> Option<Rect> {
        self.vb.scrollbar_thumb_rect(key, axis)
    }
}

/// 视图构建期表单域能力句柄（为后续双向代际同步预留正交入口）。
pub struct ViewFormHandle<'r, 'a> {
    vb: &'r mut ViewBuilder<'a>,
}

impl<'r, 'a> ViewFormHandle<'r, 'a> {
    #[inline]
    pub(crate) fn new(vb: &'r mut ViewBuilder<'a>) -> Self {
        Self { vb }
    }

    /// 为指定文本框键绑定状态写回闭包。
    #[inline]
    pub fn bind_text<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        setter: impl FnMut(&mut S, &str) + 'static,
    ) {
        self.vb.bind_text(key, setter);
    }

    /// 为指定文本框键绑定提交写回闭包（`on_commit`）。
    #[inline]
    pub fn bind_text_commit<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        on_commit: impl FnMut(&mut S, &str) + 'static,
    ) {
        self.vb.bind_text_commit(key, on_commit);
    }
}

/// 视图构建期动效域能力句柄。
pub struct ViewMotionHandle<'r, 'a> {
    vb: &'r mut ViewBuilder<'a>,
}

impl<'r, 'a> ViewMotionHandle<'r, 'a> {
    #[inline]
    pub(crate) fn new(vb: &'r mut ViewBuilder<'a>) -> Self {
        Self { vb }
    }

    /// 当前是否处于布局过渡作用域内。
    #[inline]
    #[must_use]
    pub fn is_in_layout_transition(&self) -> bool {
        self.vb.is_in_layout_transition()
    }

    /// 指定动态面板是否正在过渡动画中。
    #[inline]
    #[must_use]
    pub fn is_pane_transitioning(&self, key: u64) -> bool {
        self.vb.is_pane_transitioning(key)
    }
}
