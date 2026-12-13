//! lang-allow: 中文注释与文档
//! `unbound-app` 托管系统托盘宿主层：管理多实例 RAII 托盘句柄、主题同步、心跳上报、事件排空与双模菜单认领。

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

/// 将应用主题种类 [`ThemeKind`] 映射为托盘外观主题模式 [`TrayThemeMode`]。
#[must_use]
pub const fn tray_theme_mode_from_kind(kind: ThemeKind) -> TrayThemeMode {
    match kind {
        ThemeKind::Dark => TrayThemeMode::Dark,
        ThemeKind::Light => TrayThemeMode::Light,
        ThemeKind::HighContrast => TrayThemeMode::HighContrast,
    }
}

/// 应用层托管系统托盘宿主：按 [`TrayId`] 索引管理多个存活的 [`TrayHandle`]，
/// 并在宿主销毁或显式卸载时通过 RAII `Drop` 自动注销全部系统托盘实例。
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
    /// 使用当前平台的默认托盘后端创建托管宿主。
    #[must_use]
    pub fn new() -> Self {
        Self::with_backend(default_tray_backend())
    }

    /// 使用指定托盘后端（如无头测试中的 `MockTrayBackend`）创建托管宿主。
    #[must_use]
    pub fn with_backend(backend: Arc<dyn TrayBackend>) -> Self {
        Self {
            backend,
            waker: None,
            handles: BTreeMap::new(),
            last_presentation_outcome: Cell::new(None),
        }
    }

    /// 切换底层托盘后端（会先安全注销旧后端上的全部存活实例，并把当前 waker 安装到新后端）。
    pub fn set_backend(&mut self, backend: Arc<dyn TrayBackend>) {
        self.handles.clear();
        self.last_presentation_outcome.set(None);
        backend.set_waker(self.waker.clone());
        self.backend = backend;
    }

    /// 安装或清除托盘事件到达时用于唤醒主事件循环的跨线程回调。
    pub fn set_waker(&mut self, waker: Option<TrayWaker>) {
        self.waker = waker.clone();
        self.backend.set_waker(waker);
    }

    /// 按配置挂载一个新的托管托盘实例并返回其唯一 [`TrayId`]。
    pub fn mount(&mut self, config: TrayConfig) -> Result<TrayId, String> {
        let handle = TrayHandle::create(Arc::clone(&self.backend), config)?;
        let id = handle.id();
        self.handles.insert(id, handle);
        Ok(id)
    }

    /// 卸载并销毁指定托盘实例（触发 RAII `Drop` 自动注销）。
    pub fn unmount(&mut self, id: TrayId) -> bool {
        self.handles.remove(&id).is_some()
    }

    /// 卸载并销毁全部存活的托盘实例。
    pub fn unmount_all(&mut self) {
        self.handles.clear();
    }

    /// 更新指定托盘实例的悬停提示文案。
    pub fn set_tooltip(&self, id: TrayId, tooltip: impl Into<String>) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_tooltip(tooltip))
    }

    /// 更新指定托盘实例的图标来源。
    pub fn set_icon(&self, id: TrayId, icon: TrayIconSource) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_icon(icon))
    }

    /// 更新指定托盘实例的运行状态。
    pub fn set_status(&self, id: TrayId, status: TrayStatus) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_status(status))
    }

    /// 更新指定托盘实例的可见性。
    pub fn set_visible(&self, id: TrayId, visible: bool) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_visible(visible))
    }

    /// 整树提交声明式常规菜单模型。
    pub fn set_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        self.handles.get(&id)?.set_menu(menu)
    }

    /// 整树提交声明式心跳急救菜单模型。
    pub fn set_rescue_menu(&self, id: TrayId, menu: TrayMenuModel) -> Option<TrayMenuDiff> {
        self.handles.get(&id)?.set_rescue_menu(menu)
    }

    /// 更新指定托盘实例的左键点击触发策略。
    pub fn set_activation_policy(&self, id: TrayId, policy: TrayActivationPolicy) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_activation_policy(policy))
    }

    /// 更新指定托盘实例的外观主题模式。
    pub fn set_theme(&self, id: TrayId, theme: TrayThemeMode) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_theme(theme))
    }

    /// 更新指定托盘实例的上下文菜单呈现策略。
    pub fn set_menu_presentation_policy(
        &self,
        id: TrayId,
        policy: TrayMenuPresentationPolicy,
    ) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_menu_presentation_policy(policy))
    }

    /// 更新指定托盘实例的自定义菜单认领超时时间（毫秒）。
    pub fn set_custom_menu_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_custom_menu_timeout_ms(timeout_ms))
    }

    /// 返回当前底层托盘后端是否支持自定义上下文菜单渲染。
    #[must_use]
    pub fn supports_custom_menu(&self) -> bool {
        self.backend.supports_custom_menu()
    }

    /// 排空底层托盘后端积累的全部自定义上下文菜单弹出请求。
    #[must_use]
    pub fn drain_custom_menu_requests(&self) -> Vec<TrayCustomMenuRequest> {
        self.backend.drain_custom_menu_requests()
    }

    /// 宿主认领指定票据的自定义菜单弹出请求，阻止原生菜单超时回退。
    pub fn claim_custom_menu(&self, id: TrayId, request_id: TrayMenuRequestId) -> bool {
        self.backend.claim_custom_menu(id, request_id)
    }

    /// 宿主主动退回指定票据的自定义菜单请求，立即触发原生菜单回退。
    pub fn reject_custom_menu(&self, id: TrayId, request_id: TrayMenuRequestId) -> bool {
        self.backend.reject_custom_menu(id, request_id)
    }

    /// 将自定义菜单内选中的菜单项命令回传至托盘后端派发。
    pub fn dispatch_custom_menu_command(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        self.backend.dispatch_custom_menu_command(id, menu_id)
    }

    /// 返回最近一次托盘上下文菜单呈现的结果记录。
    #[must_use]
    pub fn last_presentation_outcome(&self) -> Option<TrayMenuPresentationOutcome> {
        self.last_presentation_outcome.get()
    }

    /// 记录最近一次托盘上下文菜单呈现的结果。
    pub fn record_presentation_outcome(&self, outcome: TrayMenuPresentationOutcome) {
        self.last_presentation_outcome.set(Some(outcome));
    }

    /// 为指定托盘实例注册无需经过 GUI 主线程的同步急救回调。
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

    /// 注销指定托盘实例的同步急救回调。
    pub fn unregister_rescue_callback(&self, id: TrayId, menu_id: TrayMenuId) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.unregister_rescue_callback(menu_id))
    }

    /// 经由指定托盘实例发出轻量桌面/气泡通知。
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

    /// 更新指定托盘实例的心跳停滞判定阈值（毫秒）。
    pub fn set_heartbeat_timeout_ms(&self, id: TrayId, timeout_ms: u64) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_heartbeat_timeout_ms(timeout_ms))
    }

    /// 设置或清除指定托盘实例的心跳停滞判定覆写。
    pub fn set_heartbeat_stalled_override(&self, id: TrayId, stalled: Option<bool>) -> bool {
        self.handles
            .get(&id)
            .is_some_and(|handle| handle.set_heartbeat_stalled_override(stalled))
    }

    /// 查询指定托盘实例当前是否处于心跳停滞状态。
    #[must_use]
    pub fn is_heartbeat_stalled(&self, id: TrayId) -> bool {
        self.handles
            .get(&id)
            .is_some_and(TrayHandle::is_heartbeat_stalled)
    }

    /// 对全部存活托管托盘实例上报主线程活跃心跳。
    pub fn report_heartbeats(&self) {
        for handle in self.handles.values() {
            let _ = handle.report_heartbeat();
        }
    }

    /// 将应用明暗主题同步下发至全部存活托管托盘实例。
    pub fn sync_theme(&self, kind: ThemeKind) {
        let mode = tray_theme_mode_from_kind(kind);
        for handle in self.handles.values() {
            let _ = handle.set_theme(mode);
        }
    }

    /// 排空底层后端积累的全部托盘事件。
    #[must_use]
    pub fn drain_events(&self) -> Vec<TrayEvent> {
        self.backend.drain_events()
    }

    /// 返回当前存活托管托盘实例数量。
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.handles.len()
    }

    /// 返回当前是否存在至少一个存活的托管托盘实例。
    #[must_use]
    pub fn has_live_tray(&self) -> bool {
        !self.handles.is_empty()
    }

    /// 返回当前底层托盘后端名称。
    #[must_use]
    pub fn backend_name(&self) -> &'static str {
        self.backend.name()
    }

    /// 返回当前全部存活托盘实例的有序标识列表。
    #[must_use]
    pub fn live_ids(&self) -> Vec<TrayId> {
        self.handles.keys().copied().collect()
    }
}
