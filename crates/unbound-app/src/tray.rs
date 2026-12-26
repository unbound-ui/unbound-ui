use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

pub use unbound_platform::{
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, TrayCustomMenuRequest, TrayMenuAnchor, TrayMenuClaimState,
    TrayMenuDispatchKind, TrayMenuPresentationPolicy, TrayMenuRequestId,
};
use unbound_platform::{
    TrayActivationPolicy, TrayBackend, TrayConfig, TrayEvent, TrayHandle, TrayIconSource, TrayId,
    TrayMenuDiff, TrayMenuId, TrayMenuModel, TrayNotificationSeverity, TrayStatus, TrayThemeMode,
    TrayWaker, default_tray_backend,
};
use unbound_theme::ThemeKind;

pub use crate::tray_menu_host::{
    TrayCustomMenuHost, TrayCustomMenuPresentResult, TrayMappedMenu, TrayMenuPresentationOutcome,
    TrayMenuRenderFrame, build_tray_menu_tree, compute_tray_menu_popup_rect,
    resolve_tray_surface_context, resolve_tray_theme_kind,
};

#[must_use]
pub const fn tray_theme_mode_from_kind(kind: ThemeKind) -> TrayThemeMode {
    match kind {
        ThemeKind::Dark => TrayThemeMode::Dark,
        ThemeKind::Light => TrayThemeMode::Light,
        ThemeKind::HighContrast => TrayThemeMode::HighContrast,
    }
}

pub struct ManagedTrayHost {
    backend: Arc<dyn TrayBackend>,
    waker: Option<TrayWaker>,
    handles: BTreeMap<TrayId, TrayHandle>,
    last_presentation_outcome: Cell<Option<TrayMenuPresentationOutcome>>,
}

impl core::fmt::Debug for ManagedTrayHost {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ManagedTrayHost")
            .field("backend", &self.backend.name())
            .field("active_count", &self.handles.len())
            .field(
                "last_presentation_outcome",
                &self.last_presentation_outcome.get(),
            )
            .finish()
    }
}

impl Default for ManagedTrayHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ManagedTrayHost {
    #[must_use]
    pub fn new() -> Self {
        Self::with_backend(default_tray_backend())
    }

    #[must_use]
    pub fn with_backend(backend: Arc<dyn TrayBackend>) -> Self {
        Self {
            backend,
            waker: None,
            handles: BTreeMap::new(),
            last_presentation_outcome: Cell::new(None),
        }
    }

    pub fn set_backend(&mut self, backend: Arc<dyn TrayBackend>) {
        self.handles.clear();
        self.last_presentation_outcome.set(None);
        backend.set_waker(self.waker.clone());
        self.backend = backend;
    }

    pub fn set_waker(&mut self, waker: Option<TrayWaker>) {
        self.waker = waker.clone();
        self.backend.set_waker(waker);
    }

    pub fn mount(&mut self, config: TrayConfig) -> Result<TrayId, String> {
        let handle = TrayHandle::create(Arc::clone(&self.backend), config)?;
        let id = handle.id();
        self.handles.insert(id, handle);
        Ok(id)
    }

    pub fn unmount(&mut self, id: TrayId) -> bool {
        self.handles.remove(&id).is_some()
    }

    pub fn unmount_all(&mut self) {
        self.handles.clear();
    }

    pub fn set_tooltip(&self, id: TrayId, tooltip: impl Into<String>) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_tooltip(tooltip))
    }

    pub fn set_icon(&self, id: TrayId, icon: TrayIconSource) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_icon(icon))
    }

    pub fn set_status(&self, id: TrayId, status: TrayStatus) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_status(status))
    }

    pub fn set_visible(&self, id: TrayId, visible: bool) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_visible(visible))
    }

    pub fn set_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        self.handles.get(&id)?.set_menu(menu)
    }

    pub fn set_rescue_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        self.handles.get(&id)?.set_rescue_menu(menu)
    }

    pub fn set_activation_policy(&self, id: TrayId, policy: TrayActivationPolicy) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_activation_policy(policy))
    }

    pub fn set_theme(&self, id: TrayId, theme: TrayThemeMode) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_theme(theme))
    }

    pub fn set_menu_presentation_policy(
        &self,
        id: TrayId,
        policy: TrayMenuPresentationPolicy,
    ) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_menu_presentation_policy(policy))
    }

    pub fn set_custom_menu_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_custom_menu_timeout_ms(timeout_ms))
    }

    #[must_use]
    pub fn supports_custom_menu(&self) -> bool {
        self.backend.supports_custom_menu()
    }

    #[must_use]
    pub fn drain_custom_menu_requests(&self) -> Vec<TrayCustomMenuRequest> {
        self.backend.drain_custom_menu_requests()
    }

    pub fn claim_custom_menu(&self, id: TrayId, request_id: TrayMenuRequestId) -> bool {
        self.backend.claim_custom_menu(id, request_id)
    }

    pub fn reject_custom_menu(&self, id: TrayId, request_id: TrayMenuRequestId) -> bool {
        self.backend.reject_custom_menu(id, request_id)
    }

    pub fn dispatch_custom_menu_command(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        self.backend.dispatch_custom_menu_command(id, menu_id)
    }

    #[must_use]
    pub fn last_presentation_outcome(&self) -> Option<TrayMenuPresentationOutcome> {
        self.last_presentation_outcome.get()
    }

    pub fn record_presentation_outcome(&self, outcome: TrayMenuPresentationOutcome) {
        self.last_presentation_outcome.set(Some(outcome));
    }

    pub fn register_rescue_callback(
        &self,
        id: TrayId,
        menu_id: TrayMenuId,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.register_rescue_callback(menu_id, callback))
    }

    pub fn unregister_rescue_callback(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.unregister_rescue_callback(menu_id))
    }

    pub fn show_notification(
        &self,
        id: TrayId,
        title: &str,
        body: &str,
        severity: TrayNotificationSeverity,
    ) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.show_notification(title, body, severity))
    }

    pub fn set_heartbeat_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_heartbeat_timeout_ms(timeout_ms))
    }

    pub fn set_heartbeat_stalled_override(&self, id: TrayId, stalled: Option<bool>) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_heartbeat_stalled_override(stalled))
    }

    #[must_use]
    pub fn is_heartbeat_stalled(&self, id: TrayId) -> bool {
        self.handles
            .get(&id)
            .is_some_and(TrayHandle::is_heartbeat_stalled)
    }

    pub fn report_heartbeats(&self) {
        for handle in self.handles.values() {
            let _ = handle.report_heartbeat();
        }
    }

    pub fn sync_theme(&self, kind: ThemeKind) {
        let mode = tray_theme_mode_from_kind(kind);
        for handle in self.handles.values() {
            let _ = handle.set_theme(mode);
        }
    }

    #[must_use]
    pub fn drain_events(&self) -> Vec<TrayEvent> {
        self.backend.drain_events()
    }

    #[must_use]
    pub fn active_count(&self) -> usize {
        self.handles.len()
    }

    #[must_use]
    pub fn has_live_tray(&self) -> bool {
        !self.handles.is_empty()
    }

    #[must_use]
    pub fn backend_name(&self) -> &'static str {
        self.backend.name()
    }

    #[must_use]
    pub fn live_ids(&self) -> Vec<TrayId> {
        self.handles.keys().copied().collect()
    }
}
