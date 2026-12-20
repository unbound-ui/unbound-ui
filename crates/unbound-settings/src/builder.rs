//! 统一设置系统声明式装配入口（[`SettingsSystemBuilder`] 与 [`SettingsSystem`]）。
//!
//! 将唯一配置真相源 [`SettingsStore`]、模块注册表 [`SettingsRegistry`] 与纯 UI 瞬态
//! [`SettingsViewState`] 组合为单轨运行时句柄，直连 [`SettingsRenderHooks`] 与
//! [`SettingsExtensionSlot`]，严格维持核心层零磁盘 I/O（ADR-0062）。

use serde::Serialize;
use unbound_app::i18n::Locale;
use unbound_app::{AppContext, ViewBuilder};
use unbound_math::Color;
use unbound_settings_core::{
    Namespace, SettingDefinition, SettingsPatch, SettingsStore, ShuangpinScheme, SubscriptionFilter,
};
use unbound_world::NodeId;

use super::bridges::{
    DiagnosticsRuntimeState, DiagnosticsSnapshot, McpRuntimeSnapshot, McpRuntimeState,
    ShortcutsRuntimeState, ShortcutsSnapshot, SystemIntegrationRuntimeState,
    SystemIntegrationSnapshot,
};
use super::event::{SettingsEvent, SettingsViewState, apply_event, apply_settings_to_context};
use super::install_artifacts::InstallArtifactsState;
use super::module::{
    LocaleOption, SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry,
    StandardDesktopCapabilities,
};
use super::search::{SettingsSearchHit, SettingsSearchIndex};
use super::view::{
    SettingsActionDecoder, SettingsRenderHooks, SettingsViewConfig, render_settings_view,
};

/// 单轨统一设置系统运行时装配体（聚合 [`SettingsStore`] + [`SettingsRegistry`] + [`SettingsViewState`]）。
#[derive(Debug)]
pub struct SettingsSystem {
    store: SettingsStore,
    registry: SettingsRegistry,
    view_state: SettingsViewState,
}

impl Default for SettingsSystem {
    fn default() -> Self {
        SettingsSystemBuilder::new().build()
    }
}

impl SettingsSystem {
    /// 创建声明式设置系统构建器。
    #[must_use]
    pub fn builder() -> SettingsSystemBuilder {
        SettingsSystemBuilder::new()
    }

    /// 返回唯一设置状态真相源只读引用。
    #[must_use]
    pub const fn store(&self) -> &SettingsStore {
        &self.store
    }

    /// 返回唯一设置状态真相源可变引用。
    pub fn store_mut(&mut self) -> &mut SettingsStore {
        &mut self.store
    }

    /// 返回设置模块注册表只读引用。
    #[must_use]
    pub const fn registry(&self) -> &SettingsRegistry {
        &self.registry
    }

    /// 返回设置模块注册表可变引用。
    pub fn registry_mut(&mut self) -> &mut SettingsRegistry {
        &mut self.registry
    }

    /// 返回纯 UI 视图瞬态只读引用。
    #[must_use]
    pub const fn view_state(&self) -> &SettingsViewState {
        &self.view_state
    }

    /// 返回纯 UI 视图瞬态可变引用。
    pub fn view_state_mut(&mut self) -> &mut SettingsViewState {
        &mut self.view_state
    }

    /// 将强类型 [`SettingsEvent`] 归约至内部 [`SettingsStore`] 与 [`SettingsViewState`]。
    pub fn apply_event(&mut self, event: &SettingsEvent) {
        apply_event(&mut self.store, &mut self.view_state, event);
    }

    /// 将当前 [`SettingsStore`] 的主题、缩放、字体、动效与行为配置同步至 [`AppContext`]。
    pub fn apply_to_context(
        &self,
        ctx: &mut AppContext,
        system_dark: bool,
        system_accent: Option<Color>,
    ) {
        apply_settings_to_context(&self.store, ctx, system_dark, system_accent);
    }

    /// 结合当前运行期可见模块状态、`SettingsStore` 声明式定义与拼音/双拼配置执行统一全局设置检索。
    #[must_use]
    pub fn search(
        &self,
        query: &str,
        locale: Locale,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        SettingsSearchIndex::search_with_store(
            &self.registry,
            &self.store,
            Some(&self.view_state),
            query,
            locale,
            max_results,
        )
    }

    /// 按显式指定的双拼方案执行统一全局设置检索。
    #[must_use]
    pub fn search_with_shuangpin_scheme(
        &self,
        query: &str,
        locale: Locale,
        scheme: ShuangpinScheme,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        SettingsSearchIndex::search_with_shuangpin_scheme(
            &self.registry,
            &self.store,
            Some(&self.view_state),
            query,
            locale,
            max_results,
            scheme,
        )
    }

    /// 执行声明式表单控件与内部 [`SettingsStore`] 的双向同步（`store.revision()` 增量驱动）。
    pub fn sync_declarative(&mut self, ctx: &AppContext) -> Vec<SettingsEvent> {
        SettingsActionDecoder::sync_declarative_store(ctx, &mut self.store, &mut self.view_state)
    }

    /// 渲染完整声明式设置视图，并将内部 [`SettingsStore`] 直连至 [`SettingsRenderHooks`]。
    pub fn render(
        &mut self,
        view: &mut ViewBuilder<'_>,
        key: u64,
        config: &SettingsViewConfig<'_>,
        hooks: &mut dyn SettingsRenderHooks,
    ) -> NodeId {
        render_settings_view(
            view,
            key,
            config,
            &self.store,
            &mut self.view_state,
            &self.registry,
            hooks,
        )
    }

    /// 拆解返回底层三元组 `(SettingsStore, SettingsRegistry, SettingsViewState)`。
    #[must_use]
    pub fn into_parts(self) -> (SettingsStore, SettingsRegistry, SettingsViewState) {
        (self.store, self.registry, self.view_state)
    }
}

/// 统一设置系统声明式构建器。
///
/// 支持链式注册自定义模块、声明式 [`SettingDefinition`]、类型化 [`Namespace<T>`] 默认值、
/// 变更订阅回调与条件内置模块运行态，最终构建单轨 [`SettingsSystem`]。
#[derive(Debug)]
pub struct SettingsSystemBuilder {
    store: SettingsStore,
    registry: SettingsRegistry,
    view_state: SettingsViewState,
}

impl Default for SettingsSystemBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsSystemBuilder {
    /// 创建带全部内置模块与默认 Schema 的构建器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            store: SettingsStore::new(),
            registry: SettingsRegistry::with_default_modules(),
            view_state: SettingsViewState::default(),
        }
    }

    /// 创建采用标准桌面设置预设（三段式权威骨架）的构建器，并默认激活首个模块 `general`。
    #[must_use]
    pub fn standard_desktop(caps: StandardDesktopCapabilities) -> Self {
        let registry = SettingsRegistry::with_standard_desktop_preset(&caps);
        let mut view_state = SettingsViewState::default();
        if let Some(first) = registry.modules().first() {
            view_state.active_module = first.id.clone();
        }
        Self {
            store: SettingsStore::new(),
            registry,
            view_state,
        }
    }

    /// 注入外部已加载（如由 Layer 2 持久化恢复）的 [`SettingsStore`]。
    #[must_use]
    pub fn with_store(mut self, store: SettingsStore) -> Self {
        self.store = store;
        self
    }

    /// 注入自定义 [`SettingsRegistry`]。
    #[must_use]
    pub fn with_registry(mut self, registry: SettingsRegistry) -> Self {
        self.registry = registry;
        self
    }

    /// 注入自定义初始 [`SettingsViewState`]。
    #[must_use]
    pub fn with_view_state(mut self, view_state: SettingsViewState) -> Self {
        self.view_state = view_state;
        self
    }

    /// 向注册表追加自定义业务设置模块（与内置模块共享同一侧栏投影与全局搜索）。
    #[must_use]
    pub fn register_module(mut self, descriptor: SettingsModuleDescriptor) -> Self {
        self.registry.register_module(descriptor);
        self
    }

    /// 向 [`SettingsStore`] 注册一条声明式 [`SettingDefinition`] 并自动登记至三档重置注册表。
    #[must_use]
    pub fn register_definition(mut self, definition: SettingDefinition) -> Self {
        self.store.register_definition(definition);
        self
    }

    /// 为指定类型化扩展命名空间 [`Namespace<T>`] 初始化默认快照（若尚未存在则写入 `T::default()`）。
    #[must_use]
    pub fn register_namespace_default<T: Default + Serialize>(
        mut self,
        namespace: &Namespace<T>,
    ) -> Self {
        if !self.store.has_namespace(namespace.name()) {
            let _ = self.store.set_namespace(namespace.name(), &T::default());
            self.store.mark_clean();
            self.store.capture_soft_restart_baseline();
        }
        self
    }

    /// 注册额外可选界面语言选项。
    #[must_use]
    pub fn with_locale_options(mut self, locales: impl IntoIterator<Item = LocaleOption>) -> Self {
        let mut merged = self.registry.locales().to_vec();
        merged.extend(locales);
        self.registry.set_locales(merged);
        self
    }

    /// 设置初始激活模块。
    #[must_use]
    pub fn with_initial_module(mut self, module_id: impl Into<SettingsModuleId>) -> Self {
        self.view_state.navigate_to(module_id, None);
        self
    }

    /// 注入运行期安装产物探测快照（决定条件内置模块「安装」是否可见）。
    #[must_use]
    pub fn with_install_artifacts(mut self, artifacts: InstallArtifactsState) -> Self {
        self.view_state.install_artifacts = artifacts;
        self
    }

    /// 启用快捷键条件内置模块并注入初始运行态快照。
    #[must_use]
    pub fn with_shortcuts_snapshot(mut self, snapshot: ShortcutsSnapshot) -> Self {
        self.view_state.shortcuts_runtime.apply_snapshot(snapshot);
        self
    }

    /// 注入自定义快捷键运行态（可控制 `enabled` 可见态）。
    #[must_use]
    pub fn with_shortcuts_runtime(mut self, runtime: ShortcutsRuntimeState) -> Self {
        self.view_state.shortcuts_runtime = runtime;
        self
    }

    /// 便捷启用快捷键条件内置模块（在侧栏与全局搜索中可见）。
    #[must_use]
    pub fn enable_shortcuts(mut self) -> Self {
        self.view_state.shortcuts_runtime.enabled = true;
        self
    }

    /// 启用诊断与性能条件内置模块并注入初始运行态快照。
    #[must_use]
    pub fn with_diagnostics_snapshot(mut self, snapshot: DiagnosticsSnapshot) -> Self {
        self.view_state.diagnostics_runtime.apply_snapshot(snapshot);
        self
    }

    /// 注入自定义诊断运行态。
    #[must_use]
    pub fn with_diagnostics_runtime(mut self, runtime: DiagnosticsRuntimeState) -> Self {
        self.view_state.diagnostics_runtime = runtime;
        self
    }

    /// 便捷启用诊断与性能条件内置模块。
    #[must_use]
    pub fn enable_diagnostics(mut self) -> Self {
        self.view_state.diagnostics_runtime.enabled = true;
        self
    }

    /// 启用 MCP 服务条件内置模块并注入初始运行态快照。
    #[must_use]
    pub fn with_mcp_snapshot(mut self, snapshot: McpRuntimeSnapshot) -> Self {
        self.view_state.mcp_runtime.apply_snapshot(snapshot);
        self
    }

    /// 注入自定义 MCP 运行态。
    #[must_use]
    pub fn with_mcp_runtime(mut self, runtime: McpRuntimeState) -> Self {
        self.view_state.mcp_runtime = runtime;
        self
    }

    /// 便捷启用 MCP 服务条件内置模块。
    #[must_use]
    pub fn enable_mcp(mut self) -> Self {
        self.view_state.mcp_runtime.enabled = true;
        self
    }

    /// 启用系统集成与权限条件内置模块并注入初始运行态快照。
    #[must_use]
    pub fn with_system_integration_snapshot(mut self, snapshot: SystemIntegrationSnapshot) -> Self {
        self.view_state
            .system_integration_runtime
            .apply_snapshot(snapshot);
        self
    }

    /// 注入自定义系统集成与权限运行态。
    #[must_use]
    pub fn with_system_integration_runtime(
        mut self,
        runtime: SystemIntegrationRuntimeState,
    ) -> Self {
        self.view_state.system_integration_runtime = runtime;
        self
    }

    /// 便捷启用系统集成与权限条件内置模块。
    #[must_use]
    pub fn enable_system_and_permissions(mut self) -> Self {
        self.view_state.system_integration_runtime.enabled = true;
        self
    }

    /// 注册设置变更订阅回调（直连 [`SettingsStore::on_change`]）。
    #[must_use]
    pub fn on_change<F>(mut self, filter: SubscriptionFilter, callback: F) -> Self
    where
        F: Fn(&SettingsPatch) + Send + Sync + 'static,
    {
        let _ = self.store.on_change(filter, callback);
        self
    }

    /// 完成装配并返回单轨 [`SettingsSystem`]。
    #[must_use]
    pub fn build(mut self) -> SettingsSystem {
        let resolved = self
            .registry
            .resolve_visible_active_module(&self.view_state.active_module, Some(&self.view_state));
        if resolved != self.view_state.active_module {
            self.view_state.navigate_to(resolved, None);
        }
        SettingsSystem {
            store: self.store,
            registry: self.registry,
            view_state: self.view_state,
        }
    }
}
