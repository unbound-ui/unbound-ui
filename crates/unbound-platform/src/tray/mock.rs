use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::menu::{TrayMenuDiff, TrayMenuModel, TrayMenuTracker, select_active_menu};
use super::model::{
    RescueCallback, TrayActivationPolicy, TrayConfig, TrayCustomMenuRequest, TrayEvent,
    TrayHeartbeatState, TrayIconSource, TrayId, TrayMenuAnchor, TrayMenuClaimState,
    TrayMenuClaimTracker, TrayMenuDispatchKind, TrayMenuId, TrayMenuPresentationPolicy,
    TrayMenuRequestId, TrayStatus, TrayThemeMode, TrayWaker, decide_menu_dispatch,
    resolve_activation_event,
};
use super::{TrayBackend, TrayNotificationSeverity};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MockTrayNotification {
    pub tray_id: TrayId,
    pub title: String,
    pub body: String,
    pub severity: TrayNotificationSeverity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MockTraySnapshot {
    pub id: TrayId,
    pub tooltip: String,
    pub icon: TrayIconSource,
    pub status: TrayStatus,
    pub visible: bool,
    pub menu: TrayMenuModel,
    pub menu_revision: u32,
    pub rescue_menu: TrayMenuModel,
    pub rescue_menu_revision: u32,
    pub activation_policy: TrayActivationPolicy,
    pub theme: TrayThemeMode,
    pub heartbeat_timeout_ms: u64,
    pub heartbeat_stalled: bool,
    pub heartbeat_count: u64,
    pub menu_presentation_policy: TrayMenuPresentationPolicy,
    pub custom_menu_timeout_ms: u64,
    pub claim_state: TrayMenuClaimState,
    pub native_normal_fallback_count: u64,
    pub native_rescue_count: u64,
    pub custom_claimed_count: u64,
}

struct MockTrayInstance {
    tooltip: String,
    icon: TrayIconSource,
    status: TrayStatus,
    visible: bool,
    menu_tracker: TrayMenuTracker,
    rescue_menu_tracker: TrayMenuTracker,
    activation_policy: TrayActivationPolicy,
    theme: TrayThemeMode,
    heartbeat: TrayHeartbeatState,
    heartbeat_count: u64,
    menu_presentation_policy: TrayMenuPresentationPolicy,
    custom_menu_timeout_ms: u64,
    claim_tracker: TrayMenuClaimTracker,
    native_normal_fallback_count: u64,
    native_rescue_count: u64,
    custom_claimed_count: u64,
}

#[derive(Default)]
struct MockTrayState {
    instances: BTreeMap<TrayId, MockTrayInstance>,
    events: VecDeque<TrayEvent>,
    custom_menu_requests: VecDeque<TrayCustomMenuRequest>,
    notifications: Vec<MockTrayNotification>,
    now_ms: u64,
}

struct MockTrayInner {
    next_id: AtomicU64,
    supports_separate_activate: AtomicBool,
    supports_custom_menu: AtomicBool,
    wake_count: AtomicUsize,
    state: Mutex<MockTrayState>,
    waker: Mutex<Option<TrayWaker>>,
    rescue_callbacks: Mutex<HashMap<(TrayId, TrayMenuId), RescueCallback>>,
}

#[derive(Clone)]
pub struct MockTrayBackend {
    inner: Arc<MockTrayInner>,
}

impl Default for MockTrayBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for MockTrayBackend {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MockTrayBackend")
            .field("live_ids", &self.live_ids())
            .field("wake_count", &self.wake_count())
            .finish_non_exhaustive()
    }
}

impl MockTrayBackend {
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(MockTrayInner {
                next_id: AtomicU64::new(1),
                supports_separate_activate: AtomicBool::new(true),
                supports_custom_menu: AtomicBool::new(true),
                wake_count: AtomicUsize::new(0),
                state: Mutex::new(MockTrayState::default()),
                waker: Mutex::new(None),
                rescue_callbacks: Mutex::new(HashMap::new()),
            }),
        }
    }

    #[must_use]
    pub fn with_separate_activate(self, supported: bool) -> Self {
        self.inner
            .supports_separate_activate
            .store(supported, Ordering::Release);
        self
    }

    #[must_use]
    pub fn with_custom_menu_support(self, supported: bool) -> Self {
        self.inner
            .supports_custom_menu
            .store(supported, Ordering::Release);
        self
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, MockTrayState> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn notify_waker(&self) {
        let waker = self
            .inner
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(cb) = waker {
            self.inner.wake_count.fetch_add(1, Ordering::SeqCst);
            cb();
        }
    }

    pub fn inject_event(&self, event: TrayEvent) {
        {
            let mut state = self.lock_state();
            state.events.push_back(event);
        }
        self.notify_waker();
    }

    pub fn simulate_activate(&self, id: TrayId) -> Option<TrayEvent> {
        let policy = {
            let state = self.lock_state();
            state.instances.get(&id)?.activation_policy
        };
        let event = resolve_activation_event(
            id,
            policy,
            self.inner
                .supports_separate_activate
                .load(Ordering::Acquire),
        );
        self.inject_event(event);
        Some(event)
    }

    pub fn simulate_menu_command(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        let callback = {
            let map = self
                .inner
                .rescue_callbacks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(&(id, menu_id)).cloned()
        };
        if let Some(cb) = callback {
            cb();
            return true;
        }
        self.inject_event(TrayEvent::MenuCommand { id, menu_id });
        false
    }

    pub fn simulate_reattach_all(&self) -> Vec<TrayId> {
        let reattached: Vec<TrayId> = {
            let mut state = self.lock_state();
            let ids: Vec<TrayId> = state
                .instances
                .iter()
                .filter_map(|(id, inst)| inst.visible.then_some(*id))
                .collect();
            for &id in &ids {
                state.events.push_back(TrayEvent::Reattached { id });
            }
            ids
        };
        if !reattached.is_empty() {
            self.notify_waker();
        }
        reattached
    }

    pub fn simulate_context_menu(
        &self,
        id: TrayId,
        anchor: TrayMenuAnchor,
    ) -> Option<TrayMenuDispatchKind> {
        let supports_custom = self.inner.supports_custom_menu.load(Ordering::Acquire);
        let (kind, should_wake) = {
            let mut state = self.lock_state();
            let now_ms = state.now_ms;
            let inst = state.instances.get_mut(&id)?;
            let stalled = inst.heartbeat.is_stalled(now_ms);
            let normal_empty = inst.menu_tracker.current().is_empty();
            let rescue_empty = inst.rescue_menu_tracker.current().is_empty();
            let kind = decide_menu_dispatch(
                stalled,
                inst.menu_presentation_policy,
                supports_custom,
                normal_empty,
                rescue_empty,
            );
            match kind {
                TrayMenuDispatchKind::ImmediateNativeRescue => {
                    inst.claim_tracker.cancel_pending();
                    inst.native_rescue_count = inst.native_rescue_count.saturating_add(1);
                    (kind, false)
                }
                TrayMenuDispatchKind::ImmediateNativeNormal => {
                    inst.claim_tracker.cancel_pending();
                    inst.native_normal_fallback_count =
                        inst.native_normal_fallback_count.saturating_add(1);
                    (kind, false)
                }
                TrayMenuDispatchKind::RequestCustom => {
                    let request_id = inst
                        .claim_tracker
                        .begin_request(now_ms, inst.custom_menu_timeout_ms);
                    let request = TrayCustomMenuRequest {
                        tray_id: id,
                        request_id,
                        anchor,
                        menu: inst.menu_tracker.current().clone(),
                        theme: inst.theme,
                    };
                    state.custom_menu_requests.push_back(request);
                    (kind, true)
                }
                TrayMenuDispatchKind::Empty => (kind, false),
            }
        };
        if should_wake {
            self.notify_waker();
        }
        Some(kind)
    }

    pub fn advance_heartbeat_ms(&self, delta_ms: u64) -> u64 {
        let mut state = self.lock_state();
        state.now_ms = state.now_ms.saturating_add(delta_ms);
        state.now_ms
    }

    pub fn advance_claim_clock_ms(&self, delta_ms: u64) -> Vec<(TrayId, TrayMenuRequestId)> {
        let mut state = self.lock_state();
        state.now_ms = state.now_ms.saturating_add(delta_ms);
        let now_ms = state.now_ms;
        let mut expired = Vec::new();
        for (&id, inst) in &mut state.instances {
            if let Some(request_id) = inst.claim_tracker.expire_any_due(now_ms) {
                inst.native_normal_fallback_count =
                    inst.native_normal_fallback_count.saturating_add(1);
                expired.push((id, request_id));
            }
        }
        expired
    }

    #[must_use]
    pub fn active_menu(&self, id: TrayId) -> Option<TrayMenuModel> {
        let state = self.lock_state();
        let inst = state.instances.get(&id)?;
        let stalled = inst.heartbeat.is_stalled(state.now_ms);
        Some(
            select_active_menu(
                stalled,
                inst.menu_tracker.current(),
                inst.rescue_menu_tracker.current(),
            )
            .clone(),
        )
    }

    #[must_use]
    pub fn live_ids(&self) -> Vec<TrayId> {
        let state = self.lock_state();
        state.instances.keys().copied().collect()
    }

    #[must_use]
    pub fn snapshot(&self, id: TrayId) -> Option<MockTraySnapshot> {
        let state = self.lock_state();
        let inst = state.instances.get(&id)?;
        Some(MockTraySnapshot {
            id,
            tooltip: inst.tooltip.clone(),
            icon: inst.icon.clone(),
            status: inst.status,
            visible: inst.visible,
            menu: inst.menu_tracker.current().clone(),
            menu_revision: inst.menu_tracker.revision(),
            rescue_menu: inst.rescue_menu_tracker.current().clone(),
            rescue_menu_revision: inst.rescue_menu_tracker.revision(),
            activation_policy: inst.activation_policy,
            theme: inst.theme,
            heartbeat_timeout_ms: inst.heartbeat.timeout_ms(),
            heartbeat_stalled: inst.heartbeat.is_stalled(state.now_ms),
            heartbeat_count: inst.heartbeat_count,
            menu_presentation_policy: inst.menu_presentation_policy,
            custom_menu_timeout_ms: inst.custom_menu_timeout_ms,
            claim_state: inst.claim_tracker.state(),
            native_normal_fallback_count: inst.native_normal_fallback_count,
            native_rescue_count: inst.native_rescue_count,
            custom_claimed_count: inst.custom_claimed_count,
        })
    }

    #[must_use]
    pub fn notifications(&self) -> Vec<MockTrayNotification> {
        let state = self.lock_state();
        state.notifications.clone()
    }

    #[must_use]
    pub fn wake_count(&self) -> usize {
        self.inner.wake_count.load(Ordering::SeqCst)
    }
}

impl TrayBackend for MockTrayBackend {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn set_waker(&self, waker: Option<TrayWaker>) {
        let mut guard = self
            .inner
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = waker;
    }

    fn create(&self, config: TrayConfig) -> Result<TrayId, String> {
        if !config.icon.is_valid() {
            return Err("invalid tray icon source".to_owned());
        }
        let id = TrayId(self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let mut state = self.lock_state();
        state.instances.insert(
            id,
            MockTrayInstance {
                tooltip: config.tooltip,
                icon: config.icon,
                status: config.status,
                visible: config.visible,
                menu_tracker: TrayMenuTracker::with_initial(config.menu),
                rescue_menu_tracker: TrayMenuTracker::with_initial(config.rescue_menu),
                activation_policy: config.activation_policy,
                theme: config.theme,
                heartbeat: TrayHeartbeatState::new(config.heartbeat_timeout_ms),
                heartbeat_count: 0,
                menu_presentation_policy: config.menu_presentation_policy,
                custom_menu_timeout_ms: config.custom_menu_timeout_ms,
                claim_tracker: TrayMenuClaimTracker::new(),
                native_normal_fallback_count: 0,
                native_rescue_count: 0,
                custom_claimed_count: 0,
            },
        );
        Ok(id)
    }

    fn destroy(&self, id: TrayId) -> bool {
        let removed = {
            let mut state = self.lock_state();
            let removed = state.instances.remove(&id).is_some();
            if removed {
                state.custom_menu_requests.retain(|req| req.tray_id != id);
            }
            removed
        };
        if removed {
            let mut callbacks = self
                .inner
                .rescue_callbacks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            callbacks.retain(|(tray_id, _), _| *tray_id != id);
        }
        removed
    }

    fn set_tooltip(&self, id: TrayId, tooltip: String) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.tooltip = tooltip;
        true
    }

    fn set_icon(&self, id: TrayId, icon: TrayIconSource) -> bool {
        if !icon.is_valid() {
            return false;
        }
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.icon = icon;
        true
    }

    fn set_status(&self, id: TrayId, status: TrayStatus) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.status = status;
        true
    }

    fn set_visible(&self, id: TrayId, visible: bool) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.visible = visible;
        true
    }

    fn set_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        let mut state = self.lock_state();
        let inst = state.instances.get_mut(&id)?;
        Some(inst.menu_tracker.submit(menu))
    }

    fn set_rescue_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        let mut state = self.lock_state();
        let inst = state.instances.get_mut(&id)?;
        Some(inst.rescue_menu_tracker.submit(menu))
    }

    fn set_activation_policy(&self, id: TrayId, policy: TrayActivationPolicy) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.activation_policy = policy;
        true
    }

    fn set_theme(&self, id: TrayId, theme: TrayThemeMode) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.theme = theme;
        true
    }

    fn register_rescue_callback(
        &self,
        id: TrayId,
        menu_id: TrayMenuId,
        callback: RescueCallback,
    ) -> bool {
        let exists = self.lock_state().instances.contains_key(&id);
        if !exists {
            return false;
        }
        let mut callbacks = self
            .inner
            .rescue_callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        callbacks.insert((id, menu_id), callback);
        true
    }

    fn unregister_rescue_callback(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        let mut callbacks = self
            .inner
            .rescue_callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        callbacks.remove(&(id, menu_id)).is_some()
    }

    fn report_heartbeat(&self, id: TrayId) -> bool {
        let mut state = self.lock_state();
        let now_ms = state.now_ms;
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.heartbeat.record_heartbeat(now_ms);
        inst.heartbeat_count = inst.heartbeat_count.saturating_add(1);
        true
    }

    fn set_heartbeat_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.heartbeat.set_timeout_ms(timeout_ms);
        true
    }

    fn set_heartbeat_stalled_override(&self, id: TrayId, stalled: Option<bool>) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.heartbeat.set_forced_stalled(stalled);
        true
    }

    fn is_heartbeat_stalled(&self, id: TrayId) -> bool {
        let state = self.lock_state();
        let Some(inst) = state.instances.get(&id) else {
            return false;
        };
        inst.heartbeat.is_stalled(state.now_ms)
    }

    fn show_notification(
        &self,
        id: TrayId,
        title: &str,
        body: &str,
        severity: TrayNotificationSeverity,
    ) -> bool {
        let mut state = self.lock_state();
        if !state.instances.contains_key(&id) {
            return false;
        }
        state.notifications.push(MockTrayNotification {
            tray_id: id,
            title: title.to_owned(),
            body: body.to_owned(),
            severity,
        });
        true
    }

    fn drain_events(&self) -> Vec<TrayEvent> {
        let mut state = self.lock_state();
        state.events.drain(..).collect()
    }

    fn supports_separate_activate(&self) -> bool {
        self.inner
            .supports_separate_activate
            .load(Ordering::Acquire)
    }

    fn supports_custom_menu(&self) -> bool {
        self.inner.supports_custom_menu.load(Ordering::Acquire)
    }

    fn set_menu_presentation_policy(&self, id: TrayId, policy: TrayMenuPresentationPolicy) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.menu_presentation_policy = policy;
        true
    }

    fn set_custom_menu_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        inst.custom_menu_timeout_ms = timeout_ms;
        true
    }

    fn drain_custom_menu_requests(&self) -> Vec<TrayCustomMenuRequest> {
        let mut state = self.lock_state();
        state.custom_menu_requests.drain(..).collect()
    }

    fn claim_custom_menu(&self, id: TrayId, request_id: TrayMenuRequestId) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        if inst.claim_tracker.claim(request_id) {
            inst.custom_claimed_count = inst.custom_claimed_count.saturating_add(1);
            true
        } else {
            false
        }
    }

    fn reject_custom_menu(&self, id: TrayId, request_id: TrayMenuRequestId) -> bool {
        let mut state = self.lock_state();
        let Some(inst) = state.instances.get_mut(&id) else {
            return false;
        };
        if inst.claim_tracker.reject(request_id) {
            inst.native_normal_fallback_count = inst.native_normal_fallback_count.saturating_add(1);
            true
        } else {
            false
        }
    }

    fn dispatch_custom_menu_command(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        if !self.lock_state().instances.contains_key(&id) {
            return false;
        }
        let _ = self.simulate_menu_command(id, menu_id);
        true
    }
}
