use crate::AppContext;
use crate::WindowCommand;
use unbound_widgets::media_transport_controls::{
    MediaProgressBarState, MediaTransportControlsDesc, MediaTransportControlsState,
};

impl AppContext {
    pub fn try_clipboard_get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        self.clipboard
            .borrow_mut()
            .read_image_rgba()
            .map_err(|err| err.to_string())
    }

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

    #[must_use]
    pub fn media_progress_state(&self, key: u64) -> Option<MediaProgressBarState> {
        self.widget_state
            .borrow()
            .get::<MediaProgressBarState>(key)
            .cloned()
    }

    pub fn set_media_progress_state(&self, key: u64, state: MediaProgressBarState) {
        self.widget_state.borrow_mut().insert_state(key, state);
    }

    #[must_use]
    pub fn media_progress_hover_ratio(&self, key: u64) -> Option<f32> {
        self.widget_state
            .borrow()
            .get::<MediaProgressBarState>(key)
            .and_then(MediaProgressBarState::hover_ratio)
    }

    #[must_use]
    pub fn media_progress_seek_ratio(&self, key: u64) -> Option<f32> {
        self.widget_state
            .borrow()
            .get::<MediaProgressBarState>(key)
            .map(MediaProgressBarState::seek_ratio)
    }

    #[must_use]
    pub fn media_transport_state(&self, key: u64) -> Option<MediaTransportControlsState> {
        self.widget_state
            .borrow()
            .get::<MediaTransportControlsState>(key)
            .cloned()
    }

    pub fn set_media_transport_state(&self, key: u64, state: MediaTransportControlsState) {
        self.widget_state.borrow_mut().insert_state(key, state);
    }

    #[must_use]
    pub fn media_transport_hover_ratio(&self, key: u64) -> Option<f32> {
        self.widget_state
            .borrow()
            .get::<MediaTransportControlsState>(key)
            .and_then(MediaTransportControlsState::hover_ratio)
    }

    #[must_use]
    pub fn media_transport_seek_ratio(&self, key: u64) -> Option<f32> {
        self.widget_state
            .borrow()
            .get::<MediaTransportControlsState>(key)
            .map(MediaTransportControlsState::seek_ratio)
    }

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

    pub fn hide_window_after_immediate_cloak(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::HideAfterImmediateCloak);
    }

    pub fn hide_target_window_after_immediate_cloak(&mut self, target: unbound_platform::WindowId) {
        self.pending_window_commands
            .push(WindowCommand::HideTargetAfterImmediateCloak { target });
    }
}
