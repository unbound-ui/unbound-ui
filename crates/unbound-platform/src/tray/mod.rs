#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
pub mod linux;
pub mod menu;
pub mod mock;
pub mod model;
#[cfg(windows)]
pub mod win32;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
pub use linux::LinuxTrayBackend;
pub use menu::{
    TrayMenuDiff, TrayMenuIcon, TrayMenuModel, TrayMenuNode, TrayMenuTracker, select_active_menu,
};
pub use mock::{MockTrayBackend, MockTrayNotification, MockTraySnapshot};
pub use model::{
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, DEFAULT_HEARTBEAT_TIMEOUT_MS, RescueCallback,
    TrayActivationPolicy, TrayConfig, TrayCustomMenuRequest, TrayEvent, TrayHeartbeatState,
    TrayIconSource, TrayId, TrayMenuAnchor, TrayMenuClaimState, TrayMenuClaimTracker,
    TrayMenuDispatchKind, TrayMenuId, TrayMenuPresentationPolicy, TrayMenuRequestId, TrayRgbaFrame,
    TrayStatus, TrayThemeMode, TrayWaker, decide_menu_dispatch, resolve_activation_event,
    resolve_effective_stalled, resolve_menu_presentation_policy, rgba_to_argb32_be,
    select_best_frame,
};
#[cfg(windows)]
pub use win32::Win32TrayBackend;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TaskbarProgressState {
    NoProgress,
    Indeterminate,
    Normal,
    Error,
    Paused,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TrayNotificationSeverity {
    Info,
    Warning,
    Error,
}

pub fn set_taskbar_progress(hwnd: isize, completed: u64, total: u64, state: TaskbarProgressState) {
    #[cfg(windows)]
    {
        win32::update_taskbar_progress(hwnd, completed, total, state);
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, completed, total, state);
    }
}

#[must_use]
pub const fn notification_urgency(severity: TrayNotificationSeverity) -> u8 {
    match severity {
        TrayNotificationSeverity::Info => 0,
        TrayNotificationSeverity::Warning => 1,
        TrayNotificationSeverity::Error => 2,
    }
}

pub trait TrayBackend: Send + Sync {
    fn name(&self) -> &'static str;

    fn set_waker(&self, waker: Option<TrayWaker>);

    fn create(&self, config: TrayConfig) -> Result<TrayId, String>;

    fn destroy(&self, id: TrayId) -> bool;

    fn set_tooltip(&self, id: TrayId, tooltip: String) -> bool;

    fn set_icon(&self, id: TrayId, icon: TrayIconSource) -> bool;

    fn set_status(&self, id: TrayId, status: TrayStatus) -> bool;

    fn set_visible(&self, id: TrayId, visible: bool) -> bool;

    fn set_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff>;

    fn set_rescue_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff>;

    fn set_activation_policy(&self, id: TrayId, policy: TrayActivationPolicy) -> bool;

    fn set_theme(&self, id: TrayId, theme: TrayThemeMode) -> bool;

    fn register_rescue_callback(
        &self,
        id: TrayId,
        menu_id: TrayMenuId,
        callback: RescueCallback,
    ) -> bool;

    fn unregister_rescue_callback(&self, id: TrayId, menu_id: TrayMenuId) -> bool;

    fn report_heartbeat(&self, id: TrayId) -> bool;

    fn set_heartbeat_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool;

    fn set_heartbeat_stalled_override(&self, id: TrayId, stalled: Option<bool>) -> bool;

    fn is_heartbeat_stalled(&self, id: TrayId) -> bool;

    fn show_notification(
        &self,
        id: TrayId,
        title: &str,
        body: &str,
        severity: TrayNotificationSeverity,
    ) -> bool;

    fn drain_events(&self) -> Vec<TrayEvent>;

    fn supports_separate_activate(&self) -> bool {
        true
    }

    fn supports_custom_menu(&self) -> bool {
        false
    }

    fn set_menu_presentation_policy(
        &self,
        _id: TrayId,
        _policy: TrayMenuPresentationPolicy,
    ) -> bool {
        false
    }

    fn set_custom_menu_timeout_ms(&self, _id: TrayId, _timeout_ms: u64) -> bool {
        false
    }

    fn drain_custom_menu_requests(&self) -> Vec<TrayCustomMenuRequest> {
        Vec::new()
    }

    fn claim_custom_menu(&self, _id: TrayId, _request_id: TrayMenuRequestId) -> bool {
        false
    }

    fn reject_custom_menu(&self, _id: TrayId, _request_id: TrayMenuRequestId) -> bool {
        false
    }

    fn dispatch_custom_menu_command(&self, _id: TrayId, _menu_id: TrayMenuId) -> bool {
        false
    }
}

pub struct TrayHandle {
    id: TrayId,
    backend: Arc<dyn TrayBackend>,
}

impl core::fmt::Debug for TrayHandle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TrayHandle")
            .field("id", &self.id)
            .field("backend", &self.backend.name())
            .finish()
    }
}

impl TrayHandle {
    pub fn create(backend: Arc<dyn TrayBackend>, config: TrayConfig) -> Result<Self, String> {
        let id = backend.create(config)?;
        Ok(Self { id, backend })
    }

    #[must_use]
    pub const fn id(&self) -> TrayId {
        self.id
    }

    #[must_use]
    pub fn backend(&self) -> &Arc<dyn TrayBackend> {
        &self.backend
    }

    pub fn set_tooltip(&self, tooltip: impl Into<String>) -> bool {
        self.backend.set_tooltip(self.id, tooltip.into())
    }

    pub fn set_icon(&self, icon: TrayIconSource) -> bool {
        self.backend.set_icon(self.id, icon)
    }

    pub fn set_status(&self, status: TrayStatus) -> bool {
        self.backend.set_status(self.id, status)
    }

    pub fn set_visible(&self, visible: bool) -> bool {
        self.backend.set_visible(self.id, visible)
    }

    pub fn set_menu(&self, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        self.backend.set_menu(self.id, menu)
    }

    pub fn set_rescue_menu(&self, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        self.backend.set_rescue_menu(self.id, menu)
    }

    pub fn set_activation_policy(&self, policy: TrayActivationPolicy) -> bool {
        self.backend.set_activation_policy(self.id, policy)
    }

    pub fn set_theme(&self, theme: TrayThemeMode) -> bool {
        self.backend.set_theme(self.id, theme)
    }

    pub fn register_rescue_callback(
        &self,
        menu_id: TrayMenuId,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> bool {
        self.backend
            .register_rescue_callback(self.id, menu_id, Arc::new(callback))
    }

    pub fn unregister_rescue_callback(&self, menu_id: TrayMenuId) -> bool {
        self.backend.unregister_rescue_callback(self.id, menu_id)
    }

    pub fn report_heartbeat(&self) -> bool {
        self.backend.report_heartbeat(self.id)
    }

    pub fn set_heartbeat_timeout_ms(&self, timeout_ms: u64) -> bool {
        self.backend.set_heartbeat_timeout_ms(self.id, timeout_ms)
    }

    pub fn set_heartbeat_stalled_override(&self, stalled: Option<bool>) -> bool {
        self.backend
            .set_heartbeat_stalled_override(self.id, stalled)
    }

    #[must_use]
    pub fn is_heartbeat_stalled(&self) -> bool {
        self.backend.is_heartbeat_stalled(self.id)
    }

    pub fn show_notification(
        &self,
        title: &str,
        body: &str,
        severity: TrayNotificationSeverity,
    ) -> bool {
        self.backend
            .show_notification(self.id, title, body, severity)
    }

    pub fn set_menu_presentation_policy(&self, policy: TrayMenuPresentationPolicy) -> bool {
        self.backend.set_menu_presentation_policy(self.id, policy)
    }

    pub fn set_custom_menu_timeout_ms(&self, timeout_ms: u64) -> bool {
        self.backend.set_custom_menu_timeout_ms(self.id, timeout_ms)
    }

    #[must_use]
    pub fn supports_custom_menu(&self) -> bool {
        self.backend.supports_custom_menu()
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        let _ = self.backend.destroy(self.id);
    }
}

#[derive(Debug)]
pub struct NoopTrayBackend {
    next_id: AtomicU64,
}

impl Default for NoopTrayBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl NoopTrayBackend {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
        }
    }
}

impl TrayBackend for NoopTrayBackend {
    fn name(&self) -> &'static str {
        "noop"
    }

    fn set_waker(&self, _waker: Option<TrayWaker>) {}

    fn create(&self, config: TrayConfig) -> Result<TrayId, String> {
        if !config.icon.is_valid() {
            return Err("invalid tray icon source".to_owned());
        }
        Ok(TrayId(self.next_id.fetch_add(1, Ordering::Relaxed)))
    }

    fn destroy(&self, _id: TrayId) -> bool {
        true
    }

    fn set_tooltip(&self, _id: TrayId, _tooltip: String) -> bool {
        false
    }

    fn set_icon(&self, _id: TrayId, _icon: TrayIconSource) -> bool {
        false
    }

    fn set_status(&self, _id: TrayId, _status: TrayStatus) -> bool {
        false
    }

    fn set_visible(&self, _id: TrayId, _visible: bool) -> bool {
        false
    }

    fn set_menu(&self, _id: TrayId, _menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        None
    }

    fn set_rescue_menu(&self, _id: TrayId, _menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        None
    }

    fn set_activation_policy(&self, _id: TrayId, _policy: TrayActivationPolicy) -> bool {
        false
    }

    fn set_theme(&self, _id: TrayId, _theme: TrayThemeMode) -> bool {
        false
    }

    fn register_rescue_callback(
        &self,
        _id: TrayId,
        _menu_id: TrayMenuId,
        _callback: RescueCallback,
    ) -> bool {
        false
    }

    fn unregister_rescue_callback(&self, _id: TrayId, _menu_id: TrayMenuId) -> bool {
        false
    }

    fn report_heartbeat(&self, _id: TrayId) -> bool {
        false
    }

    fn set_heartbeat_timeout_ms(&self, _id: TrayId, _timeout_ms: u64) -> bool {
        false
    }

    fn set_heartbeat_stalled_override(&self, _id: TrayId, _stalled: Option<bool>) -> bool {
        false
    }

    fn is_heartbeat_stalled(&self, _id: TrayId) -> bool {
        false
    }

    fn show_notification(
        &self,
        _id: TrayId,
        _title: &str,
        _body: &str,
        _severity: TrayNotificationSeverity,
    ) -> bool {
        false
    }

    fn drain_events(&self) -> Vec<TrayEvent> {
        Vec::new()
    }
}

#[must_use]
pub fn default_tray_backend() -> Arc<dyn TrayBackend> {
    #[cfg(windows)]
    {
        Arc::new(win32::Win32TrayBackend::new())
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        Arc::new(linux::LinuxTrayBackend::new())
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        Arc::new(NoopTrayBackend::new())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{
        DEFAULT_CUSTOM_MENU_TIMEOUT_MS, DEFAULT_HEARTBEAT_TIMEOUT_MS, MockTrayBackend,
        TrayActivationPolicy, TrayBackend, TrayConfig, TrayEvent, TrayHandle, TrayHeartbeatState,
        TrayIconSource, TrayId, TrayMenuAnchor, TrayMenuClaimState, TrayMenuClaimTracker,
        TrayMenuDispatchKind, TrayMenuId, TrayMenuModel, TrayMenuNode, TrayMenuPresentationPolicy,
        TrayMenuRequestId, TrayMenuTracker, TrayNotificationSeverity, TrayRgbaFrame, TrayStatus,
        TrayThemeMode, decide_menu_dispatch, notification_urgency, resolve_activation_event,
        resolve_menu_presentation_policy, rgba_to_argb32_be, select_active_menu, select_best_frame,
    };
    use crate::ScreenRect;

    #[test]
    fn notification_urgency_maps_all_severities() {
        assert_eq!(notification_urgency(TrayNotificationSeverity::Info), 0);
        assert_eq!(notification_urgency(TrayNotificationSeverity::Warning), 1);
        assert_eq!(notification_urgency(TrayNotificationSeverity::Error), 2);
    }

    #[test]
    fn multi_instance_handles_isolate_state_and_drop_unregisters() {
        let backend = MockTrayBackend::new();
        let dyn_backend: Arc<dyn TrayBackend> = Arc::new(backend.clone());

        let first = TrayHandle::create(
            Arc::clone(&dyn_backend),
            TrayConfig::new("Primary Tray").with_status(TrayStatus::Active),
        )
        .expect("primary tray should be created");
        let second = TrayHandle::create(
            Arc::clone(&dyn_backend),
            TrayConfig::new("Background Sync")
                .with_status(TrayStatus::Passive)
                .with_theme(TrayThemeMode::Dark),
        )
        .expect("secondary tray should be created");

        assert_ne!(first.id(), second.id());
        assert_eq!(backend.live_ids(), vec![first.id(), second.id()]);

        assert!(first.set_tooltip("Primary Updated"));
        assert!(second.set_status(TrayStatus::NeedsAttention));

        let snap_a = backend.snapshot(first.id()).expect("first snapshot");
        let snap_b = backend.snapshot(second.id()).expect("second snapshot");
        assert_eq!(snap_a.tooltip, "Primary Updated");
        assert_eq!(snap_a.status, TrayStatus::Active);
        assert_eq!(snap_b.tooltip, "Background Sync");
        assert_eq!(snap_b.status, TrayStatus::NeedsAttention);
        assert_eq!(snap_b.theme, TrayThemeMode::Dark);

        let dropped_id = first.id();
        drop(first);
        assert_eq!(backend.live_ids(), vec![second.id()]);
        assert!(backend.snapshot(dropped_id).is_none());

        drop(second);
        assert!(backend.live_ids().is_empty());
    }

    #[test]
    fn menu_tracker_diffs_declaratively_and_increments_revision_monotonically() {
        let mut tracker = TrayMenuTracker::new();
        assert_eq!(tracker.revision(), 0);

        let v1 = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Show Window").with_shortcut_hint("Ctrl+Shift+U"),
            TrayMenuNode::check_item(2, "Auto Sync", true),
            TrayMenuNode::separator(),
            TrayMenuNode::submenu(
                10,
                "Theme",
                vec![
                    TrayMenuNode::radio_item(11, "Light", "theme", false),
                    TrayMenuNode::radio_item(12, "Dark", "theme", true),
                ],
            ),
            TrayMenuNode::action(99, "Quit"),
        ]);

        let diff1 = tracker.submit(v1.clone());
        assert!(diff1.changed);
        assert_eq!(diff1.revision, 1);
        assert!(diff1.structural_change);
        assert_eq!(
            diff1.updated_ids,
            vec![
                TrayMenuId(1),
                TrayMenuId(2),
                TrayMenuId(10),
                TrayMenuId(11),
                TrayMenuId(12),
                TrayMenuId(99),
            ]
        );
        assert!(diff1.removed_ids.is_empty());

        let diff_noop = tracker.submit(v1.clone());
        assert!(!diff_noop.changed);
        assert_eq!(diff_noop.revision, 1);
        assert!(!diff_noop.structural_change);
        assert!(diff_noop.updated_ids.is_empty());
        assert!(diff_noop.removed_ids.is_empty());

        let v2 = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Show Window").with_shortcut_hint("Ctrl+Shift+U"),
            TrayMenuNode::check_item(2, "Auto Sync", false),
            TrayMenuNode::separator(),
            TrayMenuNode::submenu(
                10,
                "Theme",
                vec![
                    TrayMenuNode::radio_item(11, "Light", "theme", true),
                    TrayMenuNode::radio_item(12, "Dark", "theme", false),
                ],
            ),
            TrayMenuNode::action(99, "Quit"),
        ]);
        let diff2 = tracker.submit(v2);
        assert!(diff2.changed);
        assert_eq!(diff2.revision, 2);
        assert!(!diff2.structural_change);
        assert_eq!(
            diff2.updated_ids,
            vec![TrayMenuId(2), TrayMenuId(11), TrayMenuId(12)]
        );
        assert!(diff2.removed_ids.is_empty());

        let v3 = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Show Window").with_shortcut_hint("Ctrl+Shift+U"),
            TrayMenuNode::check_item(2, "Auto Sync", false),
            TrayMenuNode::submenu(
                10,
                "Theme",
                vec![
                    TrayMenuNode::radio_item(11, "Light", "theme", true),
                    TrayMenuNode::radio_item(12, "Dark", "theme", false),
                ],
            ),
            TrayMenuNode::action(100, "Restart"),
        ]);
        let diff3 = tracker.submit(v3);
        assert!(diff3.changed);
        assert_eq!(diff3.revision, 3);
        assert!(diff3.structural_change);
        assert_eq!(diff3.updated_ids, vec![TrayMenuId(100)]);
        assert_eq!(diff3.removed_ids, vec![TrayMenuId(99)]);
    }

    #[test]
    fn icon_validation_argb32_conversion_and_multidpi_frame_selection() {
        let valid_16 = TrayRgbaFrame::new(16, 16, vec![255; 16 * 16 * 4]);
        let valid_32 = TrayRgbaFrame::new(32, 32, vec![128; 32 * 32 * 4]);
        let invalid_size = TrayRgbaFrame::new(16, 16, vec![0; 10]);
        let zero_dim = TrayRgbaFrame::new(0, 16, Vec::new());

        assert!(valid_16.is_valid());
        assert!(valid_32.is_valid());
        assert!(!invalid_size.is_valid());
        assert!(!zero_dim.is_valid());

        assert!(TrayIconSource::app_default().is_valid());
        assert!(
            TrayIconSource::theme_name("unbound-tray")
                .with_template(true)
                .is_template()
        );
        assert!(!TrayIconSource::theme_name("   ").is_valid());
        assert!(!TrayIconSource::rgba(Vec::new()).is_valid());
        assert!(!TrayIconSource::rgba(vec![invalid_size.clone()]).is_valid());
        assert!(TrayIconSource::rgba(vec![valid_16.clone(), valid_32.clone()]).is_valid());

        let rgba = [0x11, 0x22, 0x33, 0xFF, 0xAA, 0xBB, 0xCC, 0x80];
        let argb = rgba_to_argb32_be(&rgba);
        assert_eq!(argb, vec![0xFF, 0x11, 0x22, 0x33, 0x80, 0xAA, 0xBB, 0xCC]);

        let frames = vec![invalid_size, valid_16.clone(), valid_32.clone()];
        assert_eq!(select_best_frame(&frames, 16), Some(&valid_16));
        assert_eq!(select_best_frame(&frames, 24), Some(&valid_32));
        assert_eq!(select_best_frame(&frames, 64), Some(&valid_32));
        assert_eq!(select_best_frame(&[zero_dim], 16), None);
    }

    #[test]
    fn heartbeat_stall_rescue_menu_and_honest_activation_downgrade() {
        let mut hb = TrayHeartbeatState::new(3_000);
        assert!(!hb.is_stalled(10_000));
        hb.record_heartbeat(1_000);
        assert!(!hb.is_stalled(3_999));
        assert!(hb.is_stalled(4_000));
        hb.set_forced_stalled(Some(false));
        assert!(!hb.is_stalled(99_999));
        hb.set_forced_stalled(Some(true));
        assert!(hb.is_stalled(1_000));
        hb.set_forced_stalled(None);
        assert!(!hb.is_stalled(2_500));

        let normal = TrayMenuModel::new(vec![TrayMenuNode::action(1, "Open")]);
        let rescue = TrayMenuModel::new(vec![TrayMenuNode::action(99, "Force Exit")]);
        let empty = TrayMenuModel::default();
        assert_eq!(select_active_menu(false, &normal, &rescue), &normal);
        assert_eq!(select_active_menu(true, &normal, &rescue), &rescue);
        assert_eq!(select_active_menu(true, &normal, &empty), &normal);

        let id = TrayId(7);
        assert_eq!(
            resolve_activation_event(id, TrayActivationPolicy::LeftActivateRightMenu, true),
            TrayEvent::Activated { id }
        );
        assert_eq!(
            resolve_activation_event(id, TrayActivationPolicy::LeftActivateRightMenu, false),
            TrayEvent::ContextMenuRequested { id }
        );
        assert_eq!(
            resolve_activation_event(id, TrayActivationPolicy::MenuOnly, true),
            TrayEvent::ContextMenuRequested { id }
        );
    }

    #[test]
    fn mock_backend_rescue_callback_and_waker_semantics() {
        let backend = MockTrayBackend::new().with_separate_activate(false);
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_clone = Arc::clone(&wakes);
        backend.set_waker(Some(Arc::new(move || {
            wakes_clone.fetch_add(1, Ordering::SeqCst);
        })));

        let handle = TrayHandle::create(
            Arc::new(backend.clone()),
            TrayConfig::new("Demo")
                .with_menu(TrayMenuModel::new(vec![TrayMenuNode::action(1, "Show")]))
                .with_rescue_menu(TrayMenuModel::new(vec![TrayMenuNode::action(
                    99,
                    "Force Quit",
                )])),
        )
        .expect("tray created");

        let rescue_hits = Arc::new(AtomicUsize::new(0));
        let rescue_hits_clone = Arc::clone(&rescue_hits);
        assert!(handle.register_rescue_callback(TrayMenuId(99), move || {
            rescue_hits_clone.fetch_add(1, Ordering::SeqCst);
        }));

        assert!(backend.simulate_menu_command(handle.id(), TrayMenuId(99)));
        assert_eq!(rescue_hits.load(Ordering::SeqCst), 1);
        assert!(backend.drain_events().is_empty());
        assert_eq!(backend.wake_count(), 0);

        let activated = backend.simulate_activate(handle.id());
        assert_eq!(
            activated,
            Some(TrayEvent::ContextMenuRequested { id: handle.id() })
        );
        assert!(!backend.simulate_menu_command(handle.id(), TrayMenuId(1)));
        assert_eq!(backend.wake_count(), 2);
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        assert_eq!(
            backend.drain_events(),
            vec![
                TrayEvent::ContextMenuRequested { id: handle.id() },
                TrayEvent::MenuCommand {
                    id: handle.id(),
                    menu_id: TrayMenuId(1),
                },
            ]
        );

        assert!(handle.report_heartbeat());
        backend.advance_heartbeat_ms(DEFAULT_HEARTBEAT_TIMEOUT_MS);
        assert!(handle.is_heartbeat_stalled());
        assert_eq!(
            backend.active_menu(handle.id()),
            Some(TrayMenuModel::new(vec![TrayMenuNode::action(
                99,
                "Force Quit"
            )]))
        );
    }

    #[test]
    fn menu_presentation_policy_and_dispatch_decisions() {
        assert_eq!(
            resolve_menu_presentation_policy(
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                true,
            ),
            TrayMenuPresentationPolicy::CustomWithNativeFallback
        );
        assert_eq!(
            resolve_menu_presentation_policy(
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                false,
            ),
            TrayMenuPresentationPolicy::NativeOnly
        );
        assert_eq!(
            resolve_menu_presentation_policy(TrayMenuPresentationPolicy::NativeOnly, true),
            TrayMenuPresentationPolicy::NativeOnly
        );
        assert_eq!(
            resolve_menu_presentation_policy(TrayMenuPresentationPolicy::NativeOnly, false),
            TrayMenuPresentationPolicy::NativeOnly
        );

        assert_eq!(
            decide_menu_dispatch(
                true,
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                true,
                false,
                false,
            ),
            TrayMenuDispatchKind::ImmediateNativeRescue
        );
        assert_eq!(
            decide_menu_dispatch(
                true,
                TrayMenuPresentationPolicy::NativeOnly,
                false,
                true,
                false,
            ),
            TrayMenuDispatchKind::ImmediateNativeRescue
        );

        assert_eq!(
            decide_menu_dispatch(
                true,
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                true,
                true,
                true,
            ),
            TrayMenuDispatchKind::Empty
        );
        assert_eq!(
            decide_menu_dispatch(
                true,
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                true,
                false,
                true,
            ),
            TrayMenuDispatchKind::RequestCustom
        );

        assert_eq!(
            decide_menu_dispatch(
                false,
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                true,
                true,
                false,
            ),
            TrayMenuDispatchKind::Empty
        );
        assert_eq!(
            decide_menu_dispatch(
                false,
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                true,
                false,
                false,
            ),
            TrayMenuDispatchKind::RequestCustom
        );
        assert_eq!(
            decide_menu_dispatch(
                false,
                TrayMenuPresentationPolicy::CustomWithNativeFallback,
                false,
                false,
                false,
            ),
            TrayMenuDispatchKind::ImmediateNativeNormal
        );
        assert_eq!(
            decide_menu_dispatch(
                false,
                TrayMenuPresentationPolicy::NativeOnly,
                true,
                false,
                false,
            ),
            TrayMenuDispatchKind::ImmediateNativeNormal
        );
    }

    #[test]
    fn claim_tracker_enforces_monotonic_single_winner_transitions() {
        let mut tracker = TrayMenuClaimTracker::new();
        assert_eq!(tracker.state(), TrayMenuClaimState::Idle);
        assert_eq!(tracker.pending_request_id(), None);

        let req1 = tracker.begin_request(1_000, DEFAULT_CUSTOM_MENU_TIMEOUT_MS);
        assert_eq!(req1, TrayMenuRequestId::new(1));
        assert_eq!(req1.raw(), 1);
        assert_eq!(TrayMenuRequestId::from(1), req1);
        assert_eq!(tracker.pending_request_id(), Some(req1));
        assert_eq!(
            tracker.state(),
            TrayMenuClaimState::Pending {
                request_id: req1,
                deadline_ms: 1_200,
            }
        );
        assert!(tracker.claim(req1));
        assert_eq!(tracker.state(), TrayMenuClaimState::ClaimedByCustom(req1));
        assert_eq!(tracker.pending_request_id(), None);
        assert!(!tracker.claim(req1));
        assert!(!tracker.reject(req1));
        assert!(!tracker.expire_if_due(req1, 5_000));
        assert_eq!(tracker.expire_any_due(5_000), None);
        assert_eq!(tracker.state(), TrayMenuClaimState::ClaimedByCustom(req1));

        let req2 = tracker.begin_request(2_000, 150);
        assert_eq!(req2, TrayMenuRequestId::new(2));
        assert!(tracker.reject(req2));
        assert_eq!(tracker.state(), TrayMenuClaimState::FallbackToNative(req2));
        assert!(!tracker.claim(req2));
        assert!(!tracker.reject(req2));
        assert!(!tracker.expire_if_due(req2, 9_999));

        let req3 = tracker.begin_request(3_000, 200);
        assert_eq!(req3, TrayMenuRequestId::new(3));
        assert!(!tracker.expire_if_due(req3, 3_199));
        assert_eq!(tracker.expire_any_due(3_199), None);
        assert!(tracker.expire_if_due(req3, 3_200));
        assert_eq!(tracker.state(), TrayMenuClaimState::FallbackToNative(req3));
        assert!(!tracker.claim(req3));

        let req4 = tracker.begin_request(4_000, 200);
        let req5 = tracker.begin_request(4_050, 200);
        assert!(req5 > req4);
        assert_eq!(tracker.pending_request_id(), Some(req5));
        assert!(!tracker.claim(req4));
        assert!(!tracker.reject(req4));
        assert!(!tracker.expire_if_due(req4, 9_999));
        assert_eq!(tracker.expire_any_due(4_250), Some(req5));
        assert_eq!(tracker.state(), TrayMenuClaimState::FallbackToNative(req5));

        tracker.cancel_pending();
        assert_eq!(tracker.state(), TrayMenuClaimState::FallbackToNative(req5));
        let req6 = tracker.begin_request(5_000, 100);
        assert_eq!(tracker.pending_request_id(), Some(req6));
        tracker.cancel_pending();
        assert_eq!(tracker.state(), TrayMenuClaimState::Idle);
        assert!(!tracker.claim(req6));
    }

    #[test]
    fn mock_backend_dual_mode_menu_four_paths_end_to_end() {
        let backend = MockTrayBackend::new();
        assert!(backend.supports_custom_menu());
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_clone = Arc::clone(&wakes);
        backend.set_waker(Some(Arc::new(move || {
            wakes_clone.fetch_add(1, Ordering::SeqCst);
        })));

        let normal_menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Open Window"),
            TrayMenuNode::action(2, "Preferences"),
        ]);
        let rescue_menu = TrayMenuModel::new(vec![TrayMenuNode::action(99, "Force Exit")]);
        let handle = TrayHandle::create(
            Arc::new(backend.clone()),
            TrayConfig::new("Dual Mode Tray")
                .with_menu(normal_menu.clone())
                .with_rescue_menu(rescue_menu)
                .with_theme(TrayThemeMode::Dark)
                .with_custom_menu_timeout_ms(120),
        )
        .expect("tray created");
        assert!(handle.supports_custom_menu());

        let rescue_hits = Arc::new(AtomicUsize::new(0));
        let rescue_hits_clone = Arc::clone(&rescue_hits);
        assert!(handle.register_rescue_callback(TrayMenuId(99), move || {
            rescue_hits_clone.fetch_add(1, Ordering::SeqCst);
        }));

        let anchor = TrayMenuAnchor::new((1800, 1040))
            .with_icon_rect(ScreenRect::new(1788, 1036, 24, 24))
            .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
            .with_scale_factor(1.5);

        assert_eq!(
            backend.simulate_context_menu(handle.id(), anchor),
            Some(TrayMenuDispatchKind::RequestCustom)
        );
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        let reqs = backend.drain_custom_menu_requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].tray_id, handle.id());
        assert_eq!(reqs[0].anchor, anchor);
        assert_eq!(reqs[0].menu, normal_menu);
        assert_eq!(reqs[0].theme, TrayThemeMode::Dark);
        assert!(backend.claim_custom_menu(handle.id(), reqs[0].request_id));
        assert!(backend.advance_claim_clock_ms(500).is_empty());

        let snap = backend.snapshot(handle.id()).expect("snapshot");
        assert_eq!(snap.custom_menu_timeout_ms, 120);
        assert_eq!(
            snap.claim_state,
            TrayMenuClaimState::ClaimedByCustom(reqs[0].request_id)
        );
        assert_eq!(snap.custom_claimed_count, 1);
        assert_eq!(snap.native_normal_fallback_count, 0);

        assert!(backend.dispatch_custom_menu_command(handle.id(), TrayMenuId(1)));
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        assert_eq!(
            backend.drain_events(),
            vec![TrayEvent::MenuCommand {
                id: handle.id(),
                menu_id: TrayMenuId(1),
            }]
        );
        assert!(backend.dispatch_custom_menu_command(handle.id(), TrayMenuId(99)));
        assert_eq!(rescue_hits.load(Ordering::SeqCst), 1);
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        assert!(backend.drain_events().is_empty());

        assert_eq!(
            backend.simulate_context_menu(handle.id(), anchor),
            Some(TrayMenuDispatchKind::RequestCustom)
        );
        let req2 = backend.drain_custom_menu_requests()[0].request_id;
        assert!(backend.reject_custom_menu(handle.id(), req2));
        assert!(!backend.claim_custom_menu(handle.id(), req2));
        let snap = backend.snapshot(handle.id()).expect("snapshot");
        assert_eq!(snap.claim_state, TrayMenuClaimState::FallbackToNative(req2));
        assert_eq!(snap.native_normal_fallback_count, 1);

        assert!(handle.set_custom_menu_timeout_ms(200));
        assert_eq!(
            backend.simulate_context_menu(handle.id(), anchor),
            Some(TrayMenuDispatchKind::RequestCustom)
        );
        let req3 = backend.drain_custom_menu_requests()[0].request_id;
        assert!(backend.advance_claim_clock_ms(199).is_empty());
        assert_eq!(backend.advance_claim_clock_ms(1), vec![(handle.id(), req3)]);
        assert!(!backend.claim_custom_menu(handle.id(), req3));
        let snap = backend.snapshot(handle.id()).expect("snapshot");
        assert_eq!(snap.claim_state, TrayMenuClaimState::FallbackToNative(req3));
        assert_eq!(snap.native_normal_fallback_count, 2);

        assert!(handle.set_heartbeat_stalled_override(Some(true)));
        let wakes_before_rescue = wakes.load(Ordering::SeqCst);
        assert_eq!(
            backend.simulate_context_menu(handle.id(), anchor),
            Some(TrayMenuDispatchKind::ImmediateNativeRescue)
        );
        assert_eq!(wakes.load(Ordering::SeqCst), wakes_before_rescue);
        assert!(backend.drain_custom_menu_requests().is_empty());
        let snap = backend.snapshot(handle.id()).expect("snapshot");
        assert_eq!(snap.native_rescue_count, 1);

        assert!(handle.set_heartbeat_stalled_override(Some(false)));
        assert!(handle.set_menu_presentation_policy(TrayMenuPresentationPolicy::NativeOnly));
        assert_eq!(
            backend.simulate_context_menu(handle.id(), anchor),
            Some(TrayMenuDispatchKind::ImmediateNativeNormal)
        );
        let snap = backend.snapshot(handle.id()).expect("snapshot");
        assert_eq!(
            snap.menu_presentation_policy,
            TrayMenuPresentationPolicy::NativeOnly
        );
        assert_eq!(snap.native_normal_fallback_count, 3);

        let native_only_backend = MockTrayBackend::new().with_custom_menu_support(false);
        assert!(!native_only_backend.supports_custom_menu());
        let native_handle = TrayHandle::create(
            Arc::new(native_only_backend.clone()),
            TrayConfig::new("Linux-like")
                .with_menu(normal_menu)
                .with_menu_presentation_policy(
                    TrayMenuPresentationPolicy::CustomWithNativeFallback,
                ),
        )
        .expect("native-only tray created");
        assert!(!native_handle.supports_custom_menu());
        assert_eq!(
            native_only_backend.simulate_context_menu(native_handle.id(), anchor),
            Some(TrayMenuDispatchKind::ImmediateNativeNormal)
        );
        assert!(native_only_backend.drain_custom_menu_requests().is_empty());
        let native_snap = native_only_backend
            .snapshot(native_handle.id())
            .expect("native snapshot");
        assert_eq!(native_snap.native_normal_fallback_count, 1);
    }

    #[test]
    fn resolve_effective_stalled_distinguishes_idle_sleep_from_real_hang() {
        use super::resolve_effective_stalled;
        use crate::heartbeat::{MainLoopHeartbeatSnapshot, MainLoopPhase};

        let mut hb = TrayHeartbeatState::new(3_000);
        hb.record_heartbeat(1_000);

        let idle_snap = MainLoopHeartbeatSnapshot {
            phase: MainLoopPhase::IdleSleep,
            entered_at_ms: 1_000,
            seq: 5,
        };
        assert!(!resolve_effective_stalled(
            &hb, 3_600_000, idle_snap, 3_600_000
        ));

        let modal_snap = MainLoopHeartbeatSnapshot {
            phase: MainLoopPhase::ModalLoop,
            entered_at_ms: 1_000,
            seq: 6,
        };
        assert!(!resolve_effective_stalled(&hb, 60_000, modal_snap, 60_000));

        let render_snap = MainLoopHeartbeatSnapshot {
            phase: MainLoopPhase::Rendering,
            entered_at_ms: 10_000,
            seq: 7,
        };
        assert!(!resolve_effective_stalled(&hb, 12_999, render_snap, 12_999));
        assert!(resolve_effective_stalled(&hb, 13_000, render_snap, 13_000));

        let gpu_recovery_snap = MainLoopHeartbeatSnapshot {
            phase: MainLoopPhase::GpuRecovery,
            entered_at_ms: 20_000,
            seq: 8,
        };
        assert!(!resolve_effective_stalled(
            &hb,
            22_999,
            gpu_recovery_snap,
            22_999
        ));
        assert!(resolve_effective_stalled(
            &hb,
            23_000,
            gpu_recovery_snap,
            23_000
        ));

        let uninit_snap = MainLoopHeartbeatSnapshot {
            phase: MainLoopPhase::IdleSleep,
            entered_at_ms: 0,
            seq: 0,
        };
        assert!(!resolve_effective_stalled(&hb, 3_999, uninit_snap, 3_999));
        assert!(resolve_effective_stalled(&hb, 4_000, uninit_snap, 4_000));

        hb.set_forced_stalled(Some(true));
        assert!(resolve_effective_stalled(&hb, 1_500, idle_snap, 1_500));
        hb.set_forced_stalled(Some(false));
        assert!(!resolve_effective_stalled(&hb, 99_999, render_snap, 99_999));
    }
}
