//! lang-allow: 中文注释与文档
//! `AppContext` 的 `assets` 域方法实现。

use crate::AppContext;
use crate::WindowCommand;
use unbound_widgets::media_transport_controls::{
    MediaProgressBarState, MediaTransportControlsDesc, MediaTransportControlsState,
};

impl AppContext {
    /// 从当前激活的剪贴板提供者读取 RGBA8 图像（`width, height, rgba`），并返回底层错误。
    pub fn try_clipboard_get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        self.clipboard
            .borrow_mut()
            .read_image_rgba()
            .map_err(|err| err.to_string())
    }

    /// 向当前激活的剪贴板提供者写入 RGBA8 图像，并返回底层错误。
    pub fn try_clipboard_set_image_rgba(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), String> {
        self.clipboard
            .borrow_mut()
            .write_image_rgba(width, height, rgba)
            .map_err(|err| err.to_string())
    }

    /// 读取指定 [`MediaProgressBarDesc`] 控件键的当前状态快照。
    #[must_use]
    pub fn media_progress_state(&self, key: u64) -> Option<MediaProgressBarState> {
        self.widget_state
            .borrow()
            .get::<MediaProgressBarState>(key)
            .cloned()
    }

    /// 设置或更新指定 [`MediaProgressBarDesc`] 控件键的状态。
    pub fn set_media_progress_state(&self, key: u64, state: MediaProgressBarState) {
        self.widget_state.borrow_mut().insert_state(key, state);
    }

    /// 读取指定 [`MediaProgressBarDesc`] 控件键当前的悬停比例信号。
    #[must_use]
    pub fn media_progress_hover_ratio(&self, key: u64) -> Option<f32> {
        self.widget_state
            .borrow()
            .get::<MediaProgressBarState>(key)
            .and_then(MediaProgressBarState::hover_ratio)
    }

    /// 读取指定 [`MediaProgressBarDesc`] 控件键当前的寻址/进度比例信号。
    #[must_use]
    pub fn media_progress_seek_ratio(&self, key: u64) -> Option<f32> {
        self.widget_state
            .borrow()
            .get::<MediaProgressBarState>(key)
            .map(MediaProgressBarState::seek_ratio)
    }

    /// 读取指定 [`MediaTransportControlsDesc`] 控件键的当前状态快照。
    #[must_use]
    pub fn media_transport_state(&self, key: u64) -> Option<MediaTransportControlsState> {
        self.widget_state
            .borrow()
            .get::<MediaTransportControlsState>(key)
            .cloned()
    }

    /// 设置或更新指定 [`MediaTransportControlsDesc`] 控件键的状态。
    pub fn set_media_transport_state(&self, key: u64, state: MediaTransportControlsState) {
        self.widget_state.borrow_mut().insert_state(key, state);
    }

    /// 读取指定 [`MediaTransportControlsDesc`] 控件键当前的进度条悬停比例信号。
    #[must_use]
    pub fn media_transport_hover_ratio(&self, key: u64) -> Option<f32> {
        self.widget_state
            .borrow()
            .get::<MediaTransportControlsState>(key)
            .and_then(MediaTransportControlsState::hover_ratio)
    }

    /// 读取指定 [`MediaTransportControlsDesc`] 控件键当前的进度条寻址比例信号。
    #[must_use]
    pub fn media_transport_seek_ratio(&self, key: u64) -> Option<f32> {
        self.widget_state
            .borrow()
            .get::<MediaTransportControlsState>(key)
            .map(MediaTransportControlsState::seek_ratio)
    }

    /// 结合当前控制条悬停/拖拽态生成空闲自动隐藏抑制条件。
    #[must_use]
    pub fn media_transport_auto_hide_suppressors(
        &self,
        key: u64,
        desc: &MediaTransportControlsDesc,
    ) -> crate::idle_auto_hide::IdleAutoHideSuppressors {
        let store = self.widget_state.borrow();
        let state = store.get::<MediaTransportControlsState>(key);
        let hovering = state.is_some_and(|st| {
            desc.hover_keep_alive && (st.is_hovered() || st.hover_ratio().is_some())
        });
        let dragging =
            state.is_some_and(|st| st.progress.is_scrubbing() || st.is_volume_scrubbing());
        crate::idle_auto_hide::IdleAutoHideSuppressors {
            hovering_chrome: hovering,
            popup_open: false,
            dragging,
            text_focused: false,
            custom_suppressed: !desc.auto_hide_enabled,
        }
    }

    /// 请求先同步启用 `DWMWA_CLOAK = TRUE` 零延迟视觉隐身并标记下次恢复前强制净帧呈像，再立即隐藏当前窗口。
    pub fn hide_window_after_immediate_cloak(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::HideAfterImmediateCloak);
    }

    /// 请求多窗协调器对指定目标窗口（含主窗、副窗与幽灵窗）执行同步 Cloak 零延迟瞬隐。
    pub fn hide_target_window_after_immediate_cloak(&mut self, target: unbound_platform::WindowId) {
        self.pending_window_commands
            .push(WindowCommand::HideTargetAfterImmediateCloak { target });
    }
}
