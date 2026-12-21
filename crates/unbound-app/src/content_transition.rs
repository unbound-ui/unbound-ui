//! 声明式内容切换宿主（`ContentTransitionHost`）与加载态控件适配层。
//!
//! 整合前置工单的三大核心能力，为 `Tab`、`NavigationView` 与 `WorkspaceWindowShell`
//! 提供统一、零宿主业务概念的声明式内容切换抽象：
//! - 双轨转场（[`TransitionMode::DualSlide`] / [`TransitionMode::SingleEnter`] /
//!   [`TransitionMode::CrossFade`]）与方向自适应推导（[`NavigationAxis`]）；
//! - 作用域级状态冻结（[`crate::state_store::ScopedFreeze`]）与三态挂载策略
//!   （[`MountPolicy`] 容器级默认 + 单页覆写 + 退场期防回收保护）；
//! - 防闪烁加载门控（[`LoadingGateState`]）+ 结构化骨架预设（[`SkeletonPreset`]）
//!   + 解析矢量 `Spinner` 默认回退，并联动 `content_ready` 与 `ScrollRestoreTicket`。

use rustc_hash::FxHashMap;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    ControlState, LoadingGateConfig, LoadingGatePhase, LoadingGateState, LoadingOverlayDesc,
    LoadingPlaceholder, LoadingTierPolicy, NavigationAxis, NavigationTransitionInfo,
    NavigationViewPaneDisplayMode, PageTransitionFrame, PageTransitionState, PersistKey,
    SkeletonDesc, SkeletonPreset, SkeletonState, SpinnerDesc, SpinnerState, TextCtx,
    TransitionMode, UiWidget, WidgetOutput, WidgetTickOutcome, emit_loading_overlay,
    infer_navigation_transition,
};

use crate::state_store::{MountPolicy, MountPolicyController, MountSyncOutcome, WidgetStateStore};

/// 下游扩展与宿主容器显式声明的骨架屏策略（严禁实现 `Default`，强制调用方显式决策）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkeletonPolicy<S = ()> {
    /// 由控件几何描述符通过 `SkeletonDerivable` 自动推导视口级结构化骨架。
    AutoDerived,
    /// 由宿主或扩展提供自定义骨架配置载荷。
    Custom(S),
    /// 纯内存同步数据源：无需展示异步加载骨架占位。
    SyncInMemory,
}

/// 声明式内容切换宿主中单个页面的配置描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ContentPageSpec {
    /// 页面稳定标识（同时作为转场路由 ID 与 `WidgetStateStore` 冻结作用域 `scope_id`）。
    pub page_id: u64,
    /// 可选单页挂载保活策略覆写；为 `None` 时继承容器级默认 [`MountPolicy`]。
    pub mount_policy: Option<MountPolicy>,
    /// 该页当前是否可渲染（如冷启动未水合或重型离屏视图未就绪时传 `false`，
    /// 切离时自动从 `DualSlide` 安全降级为 `SingleEnter`）。
    pub renderable: bool,
    /// 可选单页转场模式覆写（如重型 GPU 视图可显式指定 `Some(TransitionMode::SingleEnter)`）。
    pub transition_mode: Option<TransitionMode>,
    /// 该页异步数据是否仍在加载中。
    pub loading: bool,
    /// 可选单页加载门控配置覆写；为 `None` 时继承宿主默认 [`LoadingGateConfig`]。
    pub loading_config: Option<LoadingGateConfig>,
    /// 可选单页分级加载策略覆写（优先于默认 `loading_placeholder` 回退，兼容既有配置）。
    pub loading_tier_policy: Option<LoadingTierPolicy>,
    /// 可选单页骨架屏预设；为 `None` 时继承宿主预设（均未指定时回退为解析矢量 `Spinner`）。
    pub loading_placeholder: Option<SkeletonPreset>,
    /// 可选单页加载态无障碍播报标签；为 `None` 时继承宿主默认标签。
    pub loading_label: Option<String>,
    /// 与该页 `LoadingGateState::content_ready` 联动的持久化滚动区键列表（ADR-0062）。
    pub scroll_persist_keys: Vec<PersistKey>,
}

impl ContentPageSpec {
    /// 创建默认可渲染、继承容器策略的页面描述符。
    #[must_use]
    pub const fn new(page_id: u64) -> Self {
        Self {
            page_id,
            mount_policy: None,
            renderable: true,
            transition_mode: None,
            loading: false,
            loading_config: None,
            loading_tier_policy: None,
            loading_placeholder: None,
            loading_label: None,
            scroll_persist_keys: Vec::new(),
        }
    }

    /// 覆写该页的挂载保活策略。
    #[must_use]
    pub const fn with_mount_policy(mut self, policy: MountPolicy) -> Self {
        self.mount_policy = Some(policy);
        self
    }

    /// 声明该页当前是否可渲染（用于未水合页面自动降级为 `SingleEnter`）。
    #[must_use]
    pub const fn with_renderable(mut self, renderable: bool) -> Self {
        self.renderable = renderable;
        self
    }

    /// 覆写该页的转场模式（如重型 GPU 视图指定 `TransitionMode::SingleEnter`）。
    #[must_use]
    pub const fn with_transition_mode(mut self, mode: TransitionMode) -> Self {
        self.transition_mode = Some(mode);
        self
    }

    /// 声明该页是否处于异步加载中。
    #[must_use]
    pub const fn with_loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// 覆写该页的防闪烁加载门控配置。
    #[must_use]
    pub const fn with_loading_config(mut self, config: LoadingGateConfig) -> Self {
        self.loading_config = Some(config);
        self
    }

    /// 为该页指定分级加载策略（支持静默窗 → `Spinner` → `Skeleton` 分级升级）。
    #[must_use]
    pub fn with_loading_tier_policy(mut self, policy: LoadingTierPolicy) -> Self {
        self.loading_tier_policy = Some(policy);
        self
    }

    /// 为该页指定结构化骨架屏预设。
    #[must_use]
    pub fn with_loading_preset(mut self, preset: SkeletonPreset) -> Self {
        self.loading_placeholder = Some(preset);
        self
    }

    /// 为该页指定可选骨架屏预设（`None` 时回退为解析矢量 `Spinner`）。
    #[must_use]
    pub fn with_loading_optional_preset(mut self, preset: Option<SkeletonPreset>) -> Self {
        self.loading_placeholder = preset;
        self
    }

    /// 设置该页加载态无障碍播报标签。
    #[must_use]
    pub fn with_loading_label(mut self, label: impl Into<String>) -> Self {
        self.loading_label = Some(label.into());
        self
    }

    /// 绑定单个与该页 `content_ready` 联动的持久化滚动区键。
    #[must_use]
    pub fn with_scroll_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.scroll_persist_keys.push(key.into());
        self
    }

    /// 批量绑定与该页 `content_ready` 联动的持久化滚动区键。
    #[must_use]
    pub fn with_scroll_persist_keys<I, K>(mut self, keys: I) -> Self
    where
        I: IntoIterator<Item = K>,
        K: Into<PersistKey>,
    {
        self.scroll_persist_keys
            .extend(keys.into_iter().map(Into::into));
        self
    }
}

/// 声明式内容切换宿主描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ContentTransitionHostDesc {
    /// 容器内有序页面描述符列表（顺序用于按索引差自动推导转场方向）。
    pub pages: Vec<ContentPageSpec>,
    /// 当前激活页面标识。
    pub active_page_id: u64,
    /// 导航主轴方向（决定索引差自动推导左右、上下或微升方向）。
    pub axis: NavigationAxis,
    /// 容器默认转场模式（默认 [`TransitionMode::SingleEnter`]）。
    pub transition_mode: TransitionMode,
    /// 可选显式转场方向覆写；为 `None` 时按 `axis` 与新旧索引差自动推导。
    pub transition_override: Option<NavigationTransitionInfo>,
    /// 容器级默认挂载与保活策略（默认 `LazyKeepAlive { max_cached: None }`）。
    pub default_mount_policy: MountPolicy,
    /// 宿主级加载状态标志（与当前激活页的 `page.loading` 取逻辑或）。
    pub loading: bool,
    /// 可选宿主级加载门控配置覆写；为 `None` 时自动继承运行时 `AppContext::loading_feedback_policy()`。
    pub loading_config: Option<LoadingGateConfig>,
    /// 宿主级默认分级加载策略（可选；与既有 `loading_config` / `loading_placeholder` 完全兼容）。
    pub loading_tier_policy: Option<LoadingTierPolicy>,
    /// 宿主级默认骨架屏预设；为 `None` 时自动回退为解析矢量 `Spinner`。
    pub loading_placeholder: Option<SkeletonPreset>,
    /// 宿主级默认加载态无障碍播报标签（默认 `"Loading"`）。
    pub loading_label: String,
    /// 宿主级持久化滚动区键列表（在激活页 `content_ready` 时统一放行）。
    pub scroll_persist_keys: Vec<PersistKey>,
}

impl ContentTransitionHostDesc {
    /// 创建默认配置的内容切换宿主描述符（水平方向 + `SingleEnter` + `LazyKeepAlive`）。
    #[must_use]
    pub fn new(pages: Vec<ContentPageSpec>, active_page_id: u64) -> Self {
        Self {
            pages,
            active_page_id,
            axis: NavigationAxis::Horizontal,
            transition_mode: TransitionMode::SingleEnter,
            transition_override: None,
            default_mount_policy: MountPolicy::default(),
            loading: false,
            loading_config: None,
            loading_tier_policy: None,
            loading_placeholder: None,
            loading_label: "Loading".to_owned(),
            scroll_persist_keys: Vec::new(),
        }
    }

    /// 构造水平标签页内容切换宿主描述符。
    #[must_use]
    pub fn tabs(pages: Vec<ContentPageSpec>, active_page_id: u64) -> Self {
        Self::new(pages, active_page_id).with_axis(NavigationAxis::Horizontal)
    }

    /// 构造垂直标签页内容切换宿主描述符。
    #[must_use]
    pub fn vertical_tabs(pages: Vec<ContentPageSpec>, active_page_id: u64) -> Self {
        Self::new(pages, active_page_id).with_axis(NavigationAxis::Vertical)
    }

    /// 按 `NavigationViewPaneDisplayMode` 自动推导主轴方向的导航内容切换宿主描述符。
    ///
    /// - [`NavigationViewPaneDisplayMode::Top`] 映射为 [`NavigationAxis::Horizontal`]；
    /// - 侧边模式（`Auto` / `Left` / `LeftCompact` / `LeftMinimal`）映射为 [`NavigationAxis::Vertical`]。
    #[must_use]
    pub fn navigation(
        pages: Vec<ContentPageSpec>,
        active_page_id: u64,
        pane_mode: NavigationViewPaneDisplayMode,
    ) -> Self {
        let axis = match pane_mode {
            NavigationViewPaneDisplayMode::Top => NavigationAxis::Horizontal,
            NavigationViewPaneDisplayMode::Auto
            | NavigationViewPaneDisplayMode::Left
            | NavigationViewPaneDisplayMode::LeftCompact
            | NavigationViewPaneDisplayMode::LeftMinimal => NavigationAxis::Vertical,
        };
        Self::new(pages, active_page_id).with_axis(axis)
    }

    /// 设置导航轴向。
    #[must_use]
    pub const fn with_axis(mut self, axis: NavigationAxis) -> Self {
        self.axis = axis;
        self
    }

    /// 设置容器默认转场模式。
    #[must_use]
    pub const fn with_transition_mode(mut self, mode: TransitionMode) -> Self {
        self.transition_mode = mode;
        self
    }

    /// 显式覆写本次切换的转场方向。
    #[must_use]
    pub const fn with_transition_override(mut self, info: NavigationTransitionInfo) -> Self {
        self.transition_override = Some(info);
        self
    }

    /// 设置容器级默认挂载与保活策略。
    #[must_use]
    pub const fn with_default_mount_policy(mut self, policy: MountPolicy) -> Self {
        self.default_mount_policy = policy;
        self
    }

    /// 设置宿主级加载状态标志。
    #[must_use]
    pub const fn with_loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// 显式覆写宿主级防闪烁加载门控配置（优先于运行时全局加载延迟策略）。
    #[must_use]
    pub const fn with_loading_config(mut self, config: LoadingGateConfig) -> Self {
        self.loading_config = Some(config);
        self
    }

    /// 显式覆写宿主级分级加载策略（支持 T1 → T2 分级升级，同步自动推导门控配置）。
    #[must_use]
    pub fn with_loading_tier_policy(mut self, policy: LoadingTierPolicy) -> Self {
        self.loading_config = Some(policy.gate_config());
        self.loading_tier_policy = Some(policy);
        self
    }

    /// 设置宿主级默认结构化骨架屏预设。
    #[must_use]
    pub fn with_loading_preset(mut self, preset: SkeletonPreset) -> Self {
        self.loading_placeholder = Some(preset);
        self
    }

    /// 设置宿主级默认可选骨架屏预设（`None` 时回退为解析矢量 `Spinner`）。
    #[must_use]
    pub fn with_loading_optional_preset(mut self, preset: Option<SkeletonPreset>) -> Self {
        self.loading_placeholder = preset;
        self
    }

    /// 设置宿主级默认加载态无障碍标签。
    #[must_use]
    pub fn with_loading_label(mut self, label: impl Into<String>) -> Self {
        self.loading_label = label.into();
        self
    }

    /// 绑定单个与激活页 `content_ready` 联动的持久化滚动区键。
    #[must_use]
    pub fn with_scroll_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.scroll_persist_keys.push(key.into());
        self
    }

    /// 批量绑定与激活页 `content_ready` 联动的持久化滚动区键。
    #[must_use]
    pub fn with_scroll_persist_keys<I, K>(mut self, keys: I) -> Self
    where
        I: IntoIterator<Item = K>,
        K: Into<PersistKey>,
    {
        self.scroll_persist_keys
            .extend(keys.into_iter().map(Into::into));
        self
    }

    /// 查找指定页面描述符。
    #[must_use]
    pub fn find_page(&self, page_id: u64) -> Option<&ContentPageSpec> {
        self.pages.iter().find(|page| page.page_id == page_id)
    }

    /// 解析指定页面生效的分级加载策略（页面级优先于宿主级）。
    #[must_use]
    pub fn effective_loading_tier_policy(&self, page_id: u64) -> Option<&LoadingTierPolicy> {
        self.find_page(page_id)
            .and_then(|page| page.loading_tier_policy.as_ref())
            .or(self.loading_tier_policy.as_ref())
    }

    /// 解析指定页面生效的加载门控配置（页面显式覆写 → 宿主显式覆写 → 运行时全局 [`unbound_theme::LoadingFeedbackPolicy`]）。
    #[must_use]
    pub fn effective_loading_config_with_default(
        &self,
        page_id: u64,
        default_policy: unbound_theme::LoadingFeedbackPolicy,
    ) -> LoadingGateConfig {
        if let Some(page) = self.find_page(page_id) {
            if let Some(cfg) = page.loading_config {
                return cfg;
            }
            if let Some(policy) = page.loading_tier_policy.as_ref() {
                return policy.gate_config();
            }
        }
        if let Some(cfg) = self.loading_config {
            return cfg;
        }
        if let Some(policy) = self.loading_tier_policy.as_ref() {
            return policy.gate_config();
        }
        LoadingGateConfig::from_policy(default_policy)
    }

    /// 解析指定页面生效的加载门控配置（未指定覆写时回退默认 `250ms / 200ms` 策略）。
    #[must_use]
    pub fn effective_loading_config(&self, page_id: u64) -> LoadingGateConfig {
        self.effective_loading_config_with_default(
            page_id,
            unbound_theme::LoadingFeedbackPolicy::default(),
        )
    }

    /// 解析指定页面生效的骨架屏预设（`None` 表示回退为解析矢量 `Spinner`）。
    #[must_use]
    pub fn effective_loading_placeholder(&self, page_id: u64) -> Option<SkeletonPreset> {
        self.find_page(page_id)
            .and_then(|page| page.loading_placeholder.clone())
            .or_else(|| self.loading_placeholder.clone())
    }

    /// 解析指定页面生效的加载态无障碍标签。
    #[must_use]
    pub fn effective_loading_label(&self, page_id: u64) -> String {
        self.find_page(page_id)
            .and_then(|page| page.loading_label.clone())
            .unwrap_or_else(|| self.loading_label.clone())
    }
}

/// 单帧同步 [`ContentTransitionHostState::sync`] 产出的转场、挂载与加载门控决策快照。
#[derive(Clone, Debug, PartialEq)]
pub struct ContentTransitionSyncResult {
    /// 当前帧入场与可选退场页的双轨变换快照。
    pub frame: PageTransitionFrame,
    /// 本帧挂载策略同步结果（活跃渲染集、新冻结集、解冻集、淘汰集）。
    pub mount_outcome: MountSyncOutcome,
    /// 当前激活页的加载门控阶段。
    pub active_loading_phase: LoadingGatePhase,
    /// 当前激活页真实内容是否已就绪（用于联动持久化滚动区恢复）。
    pub active_content_ready: bool,
    /// 本帧转为就绪状态、需要通知 `ScrollPersistenceManager::mark_content_ready` 的键列表。
    pub ready_scroll_keys: Vec<PersistKey>,
    /// 当前宿主是否仍有需要连续帧保活的视觉动画（转场、可见占位动画或衔接过渡；`PendingDelay` 恒为 `false`）。
    pub needs_animation: bool,
    /// 下一次离散门控阈值唤醒的精确剩余毫秒数（供运行时以 `AnimationDemand::After` 0-FPS 单次唤醒）。
    pub next_discrete_wake_ms: Option<u32>,
}

/// 内容切换宿主或独立加载作用域单次步进结果（严格区分结构跃迁与纯 Tier 2 相位动画）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContentHostTickOutcome {
    /// 是否发生了需要重建视图树的结构/布局/透明度变化（转场滑动、阶段跃迁、层级升级或 `Revealing` 渐变）。
    pub(crate) structural_changed: bool,
    /// 步进后是否仍存在需要连续帧保活的视觉动画。
    pub(crate) needs_continuous: bool,
    /// 步进后下一次离散时间阈值的精确剩余毫秒数（若无则为 `None`）。
    pub(crate) next_discrete_wake_ms: Option<u32>,
}

/// 声明式内容切换宿主的运行期状态（托管于 `WidgetStateStore`）。
#[derive(Clone, Debug)]
pub struct ContentTransitionHostState {
    transition: PageTransitionState,
    mount_controller: MountPolicyController,
    active_index: Option<usize>,
    active_page_id: Option<u64>,
    loading_gates: FxHashMap<u64, LoadingGateState>,
    last_notified_ready: FxHashMap<u64, bool>,
}

impl Default for ContentTransitionHostState {
    fn default() -> Self {
        Self::new(0, MountPolicy::default())
    }
}

impl ContentTransitionHostState {
    /// 创建内容切换宿主状态机。
    #[must_use]
    pub fn new(initial_page_id: u64, default_policy: MountPolicy) -> Self {
        Self {
            transition: PageTransitionState::new(initial_page_id),
            mount_controller: MountPolicyController::new(default_policy),
            active_index: None,
            active_page_id: None,
            loading_gates: FxHashMap::default(),
            last_notified_ready: FxHashMap::default(),
        }
    }

    /// 同步本帧描述符、全局 [`MotionPolicy`] 与 [`WidgetStateStore`] 作用域冻结状态
    /// （未显式覆写延迟配置时回退默认加载延迟策略）。
    pub fn sync(
        &mut self,
        desc: &ContentTransitionHostDesc,
        policy: MotionPolicy,
        store: &mut WidgetStateStore,
    ) -> ContentTransitionSyncResult {
        self.sync_with_loading_policy(
            desc,
            policy,
            unbound_theme::LoadingFeedbackPolicy::default(),
            store,
        )
    }

    /// 同步本帧描述符、全局 [`MotionPolicy`]、全局 [`unbound_theme::LoadingFeedbackPolicy`]
    /// 与 [`WidgetStateStore`] 作用域冻结状态。
    pub fn sync_with_loading_policy(
        &mut self,
        desc: &ContentTransitionHostDesc,
        policy: MotionPolicy,
        loading_policy: unbound_theme::LoadingFeedbackPolicy,
        store: &mut WidgetStateStore,
    ) -> ContentTransitionSyncResult {
        self.transition.set_policy(policy);
        self.mount_controller
            .set_default_policy(desc.default_mount_policy);
        for page in &desc.pages {
            if let Some(override_policy) = page.mount_policy {
                self.mount_controller
                    .set_scope_policy(page.page_id, override_policy);
            } else {
                self.mount_controller.clear_scope_policy(page.page_id);
            }
        }

        let next_index = desc
            .pages
            .iter()
            .position(|page| page.page_id == desc.active_page_id);
        let active_page_id = if next_index.is_some() {
            desc.active_page_id
        } else if let Some(first) = desc.pages.first() {
            first.page_id
        } else {
            desc.active_page_id
        };
        let resolved_next_index = next_index.unwrap_or(0);

        if self.active_page_id != Some(active_page_id) {
            let previous_page_id = self.active_page_id;
            let requested_mode =
                self.resolve_requested_mode(desc, previous_page_id, active_page_id);
            if let Some(prev_id) = previous_page_id {
                let info = desc.transition_override.unwrap_or_else(|| {
                    infer_navigation_transition(desc.axis, self.active_index, resolved_next_index)
                });
                let prev_spec = desc.find_page(prev_id);
                let outgoing_renderable = prev_spec.is_some_and(|spec| spec.renderable)
                    && self.mount_controller.is_mounted(prev_id);
                self.transition.navigate_with_mode(
                    active_page_id,
                    info,
                    requested_mode,
                    outgoing_renderable,
                );
            } else {
                self.transition = PageTransitionState::new(active_page_id)
                    .with_mode(requested_mode)
                    .with_policy(policy);
            }
            self.active_page_id = Some(active_page_id);
            self.active_index = Some(resolved_next_index);
        } else {
            let requested_mode = self.resolve_requested_mode(
                desc,
                self.transition.outgoing_route_id(),
                active_page_id,
            );
            if requested_mode == TransitionMode::SingleEnter
                && self.transition.mode() != TransitionMode::SingleEnter
            {
                self.transition.set_mode(TransitionMode::SingleEnter);
            }
        }

        // 若退场页在过渡中途变为不可渲染或被移除，立即安全降级为 `SingleEnter`。
        if let Some(out_id) = self.transition.outgoing_route_id() {
            let still_renderable = desc.find_page(out_id).is_some_and(|spec| spec.renderable)
                && self.mount_controller.is_mounted(out_id);
            if !still_renderable {
                self.transition.set_outgoing_renderable(false);
            }
        }

        let all_scopes: Vec<u64> = desc.pages.iter().map(|page| page.page_id).collect();
        let exiting_scope = self.transition.outgoing_route_id();
        let mount_outcome = self.mount_controller.sync(
            &all_scopes,
            (!all_scopes.is_empty()).then_some(active_page_id),
            exiting_scope,
            store,
        );

        for &evicted_id in &mount_outcome.evicted_scopes {
            self.loading_gates.remove(&evicted_id);
            self.last_notified_ready.remove(&evicted_id);
        }

        let mut ready_scroll_keys = Vec::new();
        for &scope_id in &mount_outcome.render_scopes {
            let Some(page) = desc.find_page(scope_id) else {
                continue;
            };
            let is_active = scope_id == active_page_id;
            let effective_loading = if is_active {
                desc.loading || page.loading
            } else {
                page.loading
            };
            let effective_config =
                desc.effective_loading_config_with_default(scope_id, loading_policy);
            let gate = self
                .loading_gates
                .entry(scope_id)
                .or_insert_with(|| LoadingGateState::with_config(effective_config));
            gate.set_config(effective_config);
            gate.set_loading_with_policy(effective_loading, policy);

            let ready = gate.content_ready();
            let prev_ready = self.last_notified_ready.get(&scope_id).copied();
            if ready && prev_ready != Some(true) {
                ready_scroll_keys.extend(page.scroll_persist_keys.iter().cloned());
                if is_active {
                    ready_scroll_keys.extend(desc.scroll_persist_keys.iter().cloned());
                }
            }
            self.last_notified_ready.insert(scope_id, ready);
        }

        let active_gate = self.loading_gates.get(&active_page_id);
        let active_loading_phase =
            active_gate.map_or(LoadingGatePhase::Ready, LoadingGateState::phase);
        let active_content_ready = active_gate.is_none_or(LoadingGateState::content_ready);
        let frame = self.transition.current_frame();
        let needs_animation = self.needs_continuous_animation(policy);
        let next_discrete_wake_ms = self.next_discrete_wake_ms();

        ContentTransitionSyncResult {
            frame,
            mount_outcome,
            active_loading_phase,
            active_content_ready,
            ready_scroll_keys,
            needs_animation,
            next_discrete_wake_ms,
        }
    }

    /// 推进宿主内部的页面转场与活跃加载门控动画；全部收敛或处于减弱动效静止态时返回 `false`。
    pub fn tick(&mut self, dt_s: f32, policy: MotionPolicy) -> bool {
        let outcome = self.tick_detailed(dt_s, policy);
        outcome.needs_continuous || outcome.next_discrete_wake_ms.is_some()
    }

    /// 推进宿主内部的页面转场与加载门控状态机，并精确区分结构跃迁、连续保活与离散定时唤醒。
    pub(crate) fn tick_detailed(
        &mut self,
        dt_s: f32,
        policy: MotionPolicy,
    ) -> ContentHostTickOutcome {
        let transition_was_anim = self.transition.is_animating();
        let transition_still_anim = self.transition.tick_with_policy(dt_s, policy);
        let mut structural_changed = transition_was_anim || transition_still_anim;

        for gate in self.loading_gates.values_mut() {
            let prev_phase = gate.phase();
            let prev_tier = gate.tier();
            let prev_ready = gate.content_ready();
            let _ = gate.tick(dt_s, policy);
            let next_phase = gate.phase();
            let next_tier = gate.tier();
            let next_ready = gate.content_ready();
            if prev_phase != next_phase
                || prev_tier != next_tier
                || prev_ready != next_ready
                || prev_phase == LoadingGatePhase::Revealing
                || next_phase == LoadingGatePhase::Revealing
            {
                structural_changed = true;
            }
        }

        ContentHostTickOutcome {
            structural_changed,
            needs_continuous: self.needs_continuous_animation(policy),
            next_discrete_wake_ms: self.next_discrete_wake_ms(),
        }
    }

    /// 判断当前宿主在给定 [`MotionPolicy`] 下是否需要连续帧保活（不包含 `PendingDelay` 静默等待）。
    #[must_use]
    pub fn needs_continuous_animation(&self, policy: MotionPolicy) -> bool {
        self.transition.is_animating()
            || self
                .loading_gates
                .values()
                .any(|gate| gate.needs_continuous_animation(policy))
    }

    /// 返回所有活跃页面加载门控中最近的离散时间阈值剩余毫秒数。
    #[must_use]
    pub fn next_discrete_wake_ms(&self) -> Option<u32> {
        self.loading_gates
            .values()
            .filter_map(LoadingGateState::next_discrete_wake_ms)
            .min()
    }

    /// 判断当前宿主在给定 [`MotionPolicy`] 下是否仍存在活跃动画或待触发离散计时。
    #[must_use]
    pub fn is_animating(&self, policy: MotionPolicy) -> bool {
        self.needs_continuous_animation(policy) || self.next_discrete_wake_ms().is_some()
    }

    /// 访问底层页面转场状态机。
    #[must_use]
    pub const fn transition(&self) -> &PageTransitionState {
        &self.transition
    }

    /// 访问底层挂载保活策略控制器。
    #[must_use]
    pub const fn mount_controller(&self) -> &MountPolicyController {
        &self.mount_controller
    }

    /// 访问指定页面的加载门控状态机。
    #[must_use]
    pub fn loading_gate(&self, page_id: u64) -> Option<&LoadingGateState> {
        self.loading_gates.get(&page_id)
    }

    /// 返回当前激活页面标识。
    #[must_use]
    pub const fn active_page_id(&self) -> Option<u64> {
        self.active_page_id
    }

    fn resolve_requested_mode(
        &self,
        desc: &ContentTransitionHostDesc,
        outgoing_page_id: Option<u64>,
        incoming_page_id: u64,
    ) -> TransitionMode {
        let incoming_override = desc
            .find_page(incoming_page_id)
            .and_then(|page| page.transition_mode);
        let outgoing_override = outgoing_page_id
            .and_then(|id| desc.find_page(id))
            .and_then(|page| page.transition_mode);
        if incoming_override == Some(TransitionMode::SingleEnter)
            || outgoing_override == Some(TransitionMode::SingleEnter)
        {
            return TransitionMode::SingleEnter;
        }
        incoming_override.unwrap_or(desc.transition_mode)
    }
}

/// 独立容器/组件级分级加载作用域状态（供 `ViewBuilder::loading_scope` 托管于 `WidgetStateStore`）。
#[derive(Clone, Debug)]
pub struct LoadingScopeState {
    gate: LoadingGateState,
}

impl Default for LoadingScopeState {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadingScopeState {
    /// 创建默认就绪态的独立加载作用域状态机。
    #[must_use]
    pub fn new() -> Self {
        Self {
            gate: LoadingGateState::new(),
        }
    }

    /// 同步本帧加载标志、[`LoadingTierPolicy`] 与全局 [`MotionPolicy`]，返回当前门控快照。
    pub fn sync(
        &mut self,
        loading: bool,
        tier_policy: &LoadingTierPolicy,
        motion: MotionPolicy,
    ) -> LoadingGateState {
        self.sync_with_loading_policy(
            loading,
            Some(tier_policy),
            unbound_theme::LoadingFeedbackPolicy::default(),
            motion,
        )
    }

    /// 同步本帧加载标志、可选显式 [`LoadingTierPolicy`]、运行时全局
    /// [`unbound_theme::LoadingFeedbackPolicy`] 与 [`MotionPolicy`]，返回当前门控快照。
    ///
    /// 当 `tier_policy` 为 `None` 时自动继承 `default_policy`；显式传入 `Some(policy)` 时优先使用覆写值。
    pub fn sync_with_loading_policy(
        &mut self,
        loading: bool,
        tier_policy: Option<&LoadingTierPolicy>,
        default_policy: unbound_theme::LoadingFeedbackPolicy,
        motion: MotionPolicy,
    ) -> LoadingGateState {
        let cfg = tier_policy.map_or_else(
            || LoadingGateConfig::from_policy(default_policy),
            LoadingTierPolicy::gate_config,
        );
        self.gate.set_config(cfg);
        self.gate.set_loading_with_policy(loading, motion);
        self.gate
    }

    /// 推进加载作用域门控计时器，严格区分阶段/层级跃迁与纯 Tier 2 连续动画。
    pub(crate) fn tick_detailed(
        &mut self,
        dt_s: f32,
        motion: MotionPolicy,
    ) -> ContentHostTickOutcome {
        let prev_phase = self.gate.phase();
        let prev_tier = self.gate.tier();
        let prev_ready = self.gate.content_ready();
        let _ = self.gate.tick(dt_s, motion);
        let next_phase = self.gate.phase();
        let next_tier = self.gate.tier();
        let next_ready = self.gate.content_ready();
        let structural_changed = prev_phase != next_phase
            || prev_tier != next_tier
            || prev_ready != next_ready
            || prev_phase == LoadingGatePhase::Revealing
            || next_phase == LoadingGatePhase::Revealing;
        ContentHostTickOutcome {
            structural_changed,
            needs_continuous: self.gate.needs_continuous_animation(motion),
            next_discrete_wake_ms: self.gate.next_discrete_wake_ms(),
        }
    }

    /// 访问底层 [`LoadingGateState`]。
    #[must_use]
    pub const fn gate(&self) -> &LoadingGateState {
        &self.gate
    }

    /// 判断当前加载作用域是否需要连续帧保活。
    #[must_use]
    pub fn needs_continuous_animation(&self, motion: MotionPolicy) -> bool {
        self.gate.needs_continuous_animation(motion)
    }

    /// 返回下一次离散阈值唤醒的精确剩余毫秒数。
    #[must_use]
    pub fn next_discrete_wake_ms(&self) -> Option<u32> {
        self.gate.next_discrete_wake_ms()
    }
}

/// 单块骨架屏的 `UiWidget` 声明式适配层（供 `ViewBuilder::skeleton_box` 使用，支持 Tier 2 原地覆写）。
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonBoxWidget {
    /// 骨架块描述符。
    pub desc: SkeletonDesc,
    /// 当前帧生效的全局 [`MotionPolicy`]。
    pub policy: MotionPolicy,
}

impl SkeletonBoxWidget {
    /// 构造骨架块适配控件。
    #[must_use]
    pub const fn new(desc: SkeletonDesc, policy: MotionPolicy) -> Self {
        Self { desc, policy }
    }
}

impl UiWidget for SkeletonBoxWidget {
    type State = SkeletonState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(shared) = self.desc.shared_phase {
            state.set_phase(shared);
        }
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.desc.animated || policy.should_snap_for(MotionCategory::Decorative, false) {
            return WidgetTickOutcome::IDLE;
        }
        let changed = state.tick_with_policy(dt, true, policy);
        WidgetTickOutcome {
            repaint: changed,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.desc.animated
            && !self
                .policy
                .should_snap_for(MotionCategory::Decorative, false)
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.desc.rect.width() > 0.0 && self.desc.rect.width().is_finite() {
            self.desc.rect.width()
        } else {
            120.0
        };
        let h = if self.desc.rect.height() > 0.0 && self.desc.rect.height().is_finite() {
            self.desc.rect.height()
        } else {
            16.0
        };
        Vec2::new(w, h)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut resolved = self.desc;
        resolved.rect = rect;
        // 清除静态快照相位，确保 Tier 2 原地覆写期间直接消费 `widget_state` 的最新推进相位。
        resolved.shared_phase = None;
        resolved.render_with_policy(widget_state, self.policy)
    }
}

/// 结构化骨架屏预设的 `UiWidget` 声明式适配层（供 `ViewBuilder::skeleton_preset` 使用，支持 Tier 2 原地覆写）。
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonPresetWidget {
    /// 结构化骨架屏预设。
    pub preset: SkeletonPreset,
    /// 是否启用扫光动画（受 `MotionCategory::Decorative` 策略约束）。
    pub animated: bool,
    /// 外围实时区域无障碍标签。
    pub label: String,
    /// 可选全局同步扫光相位（在重建期同步至内部状态，确保同屏所有骨架块严格同相）。
    pub shared_phase: Option<f32>,
    /// 当前帧生效的全局 [`MotionPolicy`]。
    pub policy: MotionPolicy,
}

impl SkeletonPresetWidget {
    /// 构造结构化骨架预设适配控件。
    #[must_use]
    pub fn new(preset: SkeletonPreset, animated: bool, policy: MotionPolicy) -> Self {
        Self {
            preset,
            animated,
            label: "Loading".to_owned(),
            shared_phase: None,
            policy,
        }
    }

    /// 设置无障碍播报标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 注入全局同步扫光相位 `[0.0, 1.0)`。
    #[must_use]
    pub fn with_shared_phase(mut self, phase: Option<f32>) -> Self {
        self.shared_phase = phase.map(|p| {
            if p.is_finite() {
                p.rem_euclid(1.0)
            } else {
                0.0
            }
        });
        self
    }
}

impl UiWidget for SkeletonPresetWidget {
    type State = SkeletonState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(shared) = self.shared_phase {
            state.set_phase(shared);
        }
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.animated || policy.should_snap_for(MotionCategory::Decorative, false) {
            return WidgetTickOutcome::IDLE;
        }
        let changed = state.tick_with_policy(dt, true, policy);
        WidgetTickOutcome {
            repaint: changed,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.animated
            && !self
                .policy
                .should_snap_for(MotionCategory::Decorative, false)
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(240.0, 140.0)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let placeholder = LoadingPlaceholder::new(rect)
            .with_preset(self.preset.clone())
            .with_animated(self.animated)
            .with_label(self.label.clone());
        placeholder.render(widget_state, &SpinnerState::new(), true, self.policy)
    }
}

/// 解析矢量加载环的 `UiWidget` 声明式适配层（供 `ViewBuilder::spinner` 使用，支持 Tier 2 原地覆写）。
#[derive(Clone, Debug, PartialEq)]
pub struct SpinnerWidget {
    /// 加载环描述符。
    pub desc: SpinnerDesc,
    /// 是否启用旋转动画（受 `MotionPolicy::reduced_motion` 约束）。
    pub active: bool,
    /// 可选全局同步旋转相位 `[0.0, 1.0)`。
    pub shared_phase: Option<f32>,
    /// 当前帧生效的全局 [`MotionPolicy`]。
    pub policy: MotionPolicy,
}

impl SpinnerWidget {
    /// 构造加载环适配控件。
    #[must_use]
    pub const fn new(desc: SpinnerDesc, active: bool, policy: MotionPolicy) -> Self {
        Self {
            desc,
            active,
            shared_phase: None,
            policy,
        }
    }

    /// 注入全局同步旋转相位 `[0.0, 1.0)`。
    #[must_use]
    pub fn with_shared_phase(mut self, phase: Option<f32>) -> Self {
        self.shared_phase = phase.map(|p| {
            if p.is_finite() {
                p.rem_euclid(1.0)
            } else {
                0.0
            }
        });
        self
    }
}

impl UiWidget for SpinnerWidget {
    type State = SpinnerState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(shared) = self.shared_phase {
            state.set_phase(shared);
        }
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.active || policy.reduced_motion {
            return WidgetTickOutcome::IDLE;
        }
        state.tick(dt, policy)
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.active && !self.policy.reduced_motion
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.desc.rect.width() > 0.0 && self.desc.rect.width().is_finite() {
            self.desc.rect.width()
        } else {
            24.0
        };
        let h = if self.desc.rect.height() > 0.0 && self.desc.rect.height().is_finite() {
            self.desc.rect.height()
        } else {
            24.0
        };
        Vec2::new(w, h)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut resolved = self.desc.clone();
        resolved.rect = rect;
        if self.active
            && !self
                .policy
                .should_snap_for(unbound_anim::MotionCategory::Decorative, false)
        {
            resolved.phase = widget_state.phase();
        }
        resolved.render_with_opacity(state, 1.0)
    }
}

/// 局部加载锁定遮罩的 `UiWidget` 声明式适配层（供 `ViewBuilder::loading_overlay` 使用，支持 Tier 2 原地覆写）。
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingOverlayWidget {
    /// 遮罩描述符。
    pub desc: LoadingOverlayDesc,
    /// 可选全局同步旋转相位 `[0.0, 1.0)`。
    pub shared_phase: Option<f32>,
    /// 当前帧生效的全局 [`MotionPolicy`]。
    pub policy: MotionPolicy,
}

impl LoadingOverlayWidget {
    /// 构造局部加载遮罩适配控件。
    #[must_use]
    pub const fn new(desc: LoadingOverlayDesc, policy: MotionPolicy) -> Self {
        Self {
            desc,
            shared_phase: None,
            policy,
        }
    }

    /// 注入全局同步旋转相位 `[0.0, 1.0)`。
    #[must_use]
    pub fn with_shared_phase(mut self, phase: Option<f32>) -> Self {
        self.shared_phase = phase.map(|p| {
            if p.is_finite() {
                p.rem_euclid(1.0)
            } else {
                0.0
            }
        });
        self
    }
}

impl UiWidget for LoadingOverlayWidget {
    type State = SpinnerState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(shared) = self.shared_phase {
            state.set_phase(shared);
        }
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.desc.active || policy.reduced_motion {
            return WidgetTickOutcome::IDLE;
        }
        state.tick(dt, policy)
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.desc.active && !self.policy.reduced_motion
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.desc.rect.width() > 0.0 && self.desc.rect.width().is_finite() {
            self.desc.rect.width()
        } else {
            160.0
        };
        let h = if self.desc.rect.height() > 0.0 && self.desc.rect.height().is_finite() {
            self.desc.rect.height()
        } else {
            120.0
        };
        Vec2::new(w, h)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut resolved = self.desc.clone();
        resolved.rect = rect;
        if resolved.active
            && !self
                .policy
                .should_snap_for(unbound_anim::MotionCategory::Decorative, false)
        {
            resolved.phase = widget_state.phase();
        }
        emit_loading_overlay(&resolved, state)
    }
}

/// 宿主内部加载占位视图的持久化动画状态（供 Tier 2 原地覆写期间同步推进扫光与加载环相位）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct HostLoadingPlaceholderState {
    pub(crate) skeleton: SkeletonState,
    pub(crate) spinner: SpinnerState,
}

/// 宿主内部由 [`LoadingGateState`] 驱动的加载占位视图适配层（骨架预设或 `Spinner` 回退，支持 Tier 2 原地覆写）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HostLoadingPlaceholderWidget {
    pub(crate) placeholder: LoadingPlaceholder,
    pub(crate) skeleton_state: SkeletonState,
    pub(crate) spinner_state: SpinnerState,
    pub(crate) busy: bool,
    pub(crate) policy: MotionPolicy,
}

impl UiWidget for HostLoadingPlaceholderWidget {
    type State = HostLoadingPlaceholderState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        state.skeleton = self.skeleton_state;
        state.spinner = self.spinner_state;
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.placeholder.animated
            || !self.busy
            || policy.should_snap_for(MotionCategory::Decorative, false)
        {
            return WidgetTickOutcome::IDLE;
        }
        let sk_changed = state.skeleton.tick_with_policy(dt, true, policy);
        let sp_outcome = state.spinner.tick(dt, policy);
        WidgetTickOutcome {
            repaint: sk_changed || sp_outcome.repaint,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.placeholder.animated
            && self.busy
            && !self
                .policy
                .should_snap_for(MotionCategory::Decorative, false)
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(240.0, 140.0)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut resolved = self.placeholder.clone();
        resolved.rect = rect;
        // 清除静态快照相位，使 Tier 2 原地覆写期间直接消费 `widget_state.skeleton` 最新相位。
        resolved.shared_phase = None;
        resolved.render(
            &widget_state.skeleton,
            &widget_state.spinner,
            self.busy,
            self.policy,
        )
    }
}

#[cfg(test)]
mod tests {
    use unbound_anim::MotionPolicy;
    use unbound_widgets::{
        LoadingGateConfig, LoadingGatePhase, NavigationTransitionInfo,
        NavigationViewPaneDisplayMode, PersistKey, SkeletonPreset, TransitionMode,
    };

    use super::{ContentPageSpec, ContentTransitionHostDesc, ContentTransitionHostState};
    use crate::state_store::{MountPhase, MountPolicy, WidgetStateStore};

    #[test]
    fn dual_slide_protects_outgoing_until_finish_then_freezes_or_evicts_by_policy() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(1, MountPolicy::lazy_keep_alive(None));
        let policy = MotionPolicy::normal();

        // 第 1 帧：显式启用 DualSlide，激活第 1 页并写入作用域内控件状态。
        let desc1 = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1),
                ContentPageSpec::new(2).with_mount_policy(MountPolicy::LazyUnmount),
                ContentPageSpec::new(3),
            ],
            1,
        )
        .with_transition_mode(TransitionMode::DualSlide);
        store.begin_frame();
        let sync1 = state.sync(&desc1, policy, &mut store);
        assert_eq!(sync1.mount_outcome.render_scopes, vec![1]);
        store.with_scope(1, |s| {
            *s.use_state::<u32>(101) = 42;
        });
        let _ = store.end_frame();

        // 第 2 帧：切至第 2 页，DualSlide 期间第 1 页仍受保护且未被冻结。
        let desc2 = ContentTransitionHostDesc::tabs(desc1.pages.clone(), 2)
            .with_transition_mode(TransitionMode::DualSlide);
        store.begin_frame();
        let sync2 = state.sync(&desc2, policy, &mut store);
        assert_eq!(sync2.frame.effective_mode, TransitionMode::DualSlide);
        assert_eq!(sync2.frame.incoming_route_id, 2);
        assert_eq!(sync2.frame.outgoing_route_id, Some(1));
        assert_eq!(
            state.transition().transition(),
            NavigationTransitionInfo::SlideFromRight
        );
        assert!(sync2.mount_outcome.render_scopes.contains(&1));
        assert!(sync2.mount_outcome.render_scopes.contains(&2));
        assert!(!store.is_scope_frozen(1));
        store.with_scope(1, |s| {
            let _ = s.use_state::<u32>(101);
        });
        store.with_scope(2, |s| {
            *s.use_state::<u32>(201) = 77;
        });
        let _ = store.end_frame();

        // 推进转场直至收敛：返回 false 后，下一次 sync 将第 1 页按 LazyKeepAlive 冻结。
        let mut steps = 0;
        while state.tick(0.05, policy) {
            steps += 1;
            assert!(steps < 60, "transition must converge within bounded steps");
        }
        store.begin_frame();
        let sync3 = state.sync(&desc2, policy, &mut store);
        assert_eq!(sync3.frame.outgoing_route_id, None);
        assert_eq!(sync3.mount_outcome.render_scopes, vec![2]);
        assert!(store.is_scope_frozen(1));
        assert_eq!(state.mount_controller().phase(1), MountPhase::Frozen);
        store.with_scope(2, |s| {
            let _ = s.use_state::<u32>(201);
        });
        let changes = store.end_frame();
        assert!(changes.unmounted.is_empty());
        assert_eq!(store.get::<u32>(101), Some(&42));

        // 切至第 3 页并待转场结束：第 2 页覆写为 LazyUnmount，过渡结束后即刻卸载。
        let desc3 = ContentTransitionHostDesc::tabs(desc1.pages, 3)
            .with_transition_mode(TransitionMode::DualSlide);
        store.begin_frame();
        let sync4 = state.sync(&desc3, policy, &mut store);
        assert_eq!(sync4.frame.outgoing_route_id, Some(2));
        while state.tick(0.05, policy) {}
        store.begin_frame();
        let sync5 = state.sync(&desc3, policy, &mut store);
        assert!(sync5.mount_outcome.evicted_scopes.contains(&2));
        assert_eq!(state.mount_controller().phase(2), MountPhase::Unmounted);
        let changes_after = store.end_frame();
        assert!(changes_after.unmounted.contains(&201));
        assert_eq!(store.get::<u32>(101), Some(&42));
    }

    #[test]
    fn unrenderable_or_explicit_single_enter_degrades_safely() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(1, MountPolicy::default());
        let policy = MotionPolicy::normal();

        let desc1 = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1).with_renderable(false),
                ContentPageSpec::new(2),
                ContentPageSpec::new(3).with_transition_mode(TransitionMode::SingleEnter),
            ],
            1,
        )
        .with_transition_mode(TransitionMode::DualSlide);
        let _ = state.sync(&desc1, policy, &mut store);

        // 从不可渲染的第 1 页切到第 2 页：自动降级为 SingleEnter，无退场槽位。
        let desc2 = ContentTransitionHostDesc::tabs(desc1.pages.clone(), 2)
            .with_transition_mode(TransitionMode::DualSlide);
        let sync2 = state.sync(&desc2, policy, &mut store);
        assert_eq!(sync2.frame.effective_mode, TransitionMode::SingleEnter);
        assert_eq!(sync2.frame.outgoing_route_id, None);
        assert!(sync2.frame.incoming.active);

        // 从第 2 页切到显式指定 SingleEnter 的第 3 页：同样走 SingleEnter。
        while state.tick(0.05, policy) {}
        let desc3 = ContentTransitionHostDesc::tabs(desc1.pages, 3)
            .with_transition_mode(TransitionMode::DualSlide);
        let sync3 = state.sync(&desc3, policy, &mut store);
        assert_eq!(sync3.frame.effective_mode, TransitionMode::SingleEnter);
        assert_eq!(sync3.frame.outgoing_route_id, None);
    }

    #[test]
    fn default_single_enter_has_no_outgoing_overlay_across_frames() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(1, MountPolicy::default());
        let policy = MotionPolicy::normal();

        let pages = vec![ContentPageSpec::new(1), ContentPageSpec::new(2)];
        let desc1 = ContentTransitionHostDesc::navigation(
            pages.clone(),
            1,
            NavigationViewPaneDisplayMode::Left,
        );
        assert_eq!(desc1.transition_mode, TransitionMode::SingleEnter);

        store.begin_frame();
        let _ = state.sync(&desc1, policy, &mut store);
        let _ = store.end_frame();

        // 默认切换至第 2 页：任意动画帧均只渲染目标新页，无退场页叠影。
        let desc2 =
            ContentTransitionHostDesc::navigation(pages, 2, NavigationViewPaneDisplayMode::Left);
        store.begin_frame();
        let sync2 = state.sync(&desc2, policy, &mut store);
        assert_eq!(sync2.frame.effective_mode, TransitionMode::SingleEnter);
        assert_eq!(sync2.frame.incoming_route_id, 2);
        assert_eq!(sync2.frame.outgoing_route_id, None);
        assert_eq!(sync2.frame.outgoing, None);
        assert_eq!(sync2.mount_outcome.render_scopes, vec![2]);
        assert!(sync2.needs_animation);
        let _ = store.end_frame();

        let mut steps = 0;
        while state.tick(0.03, policy) {
            steps += 1;
            assert!(steps < 60);
            let frame = state.transition().current_frame();
            assert_eq!(frame.effective_mode, TransitionMode::SingleEnter);
            assert_eq!(frame.outgoing_route_id, None);
            assert_eq!(frame.outgoing, None);
        }
    }

    #[test]
    fn reduced_motion_snaps_instantly_and_navigation_axis_adapts() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(10, MountPolicy::default());

        // 侧边导航默认推导垂直上下滑动。
        let side_desc1 = ContentTransitionHostDesc::navigation(
            vec![ContentPageSpec::new(10), ContentPageSpec::new(20)],
            10,
            NavigationViewPaneDisplayMode::Left,
        );
        let _ = state.sync(&side_desc1, MotionPolicy::normal(), &mut store);
        let side_desc2 = ContentTransitionHostDesc::navigation(
            side_desc1.pages.clone(),
            20,
            NavigationViewPaneDisplayMode::Left,
        );
        let sync_normal = state.sync(&side_desc2, MotionPolicy::normal(), &mut store);
        assert_eq!(
            state.transition().transition(),
            NavigationTransitionInfo::SlideFromBottom
        );
        assert!(sync_normal.needs_animation);

        // 启用减弱动效后瞬切并停止请求连续帧。
        let sync_reduced = state.sync(&side_desc1, MotionPolicy::reduced(), &mut store);
        assert!(!sync_reduced.needs_animation);
        assert!(!state.tick(0.016, MotionPolicy::reduced()));
    }

    #[test]
    fn loading_gate_links_content_ready_and_scroll_persist_keys() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(1, MountPolicy::default());
        let policy = MotionPolicy::normal();
        let scroll_key = PersistKey::new("settings.list");

        let loading_desc = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1)
                    .with_loading(true)
                    .with_loading_config(LoadingGateConfig::immediate().with_min_visible_ms(100))
                    .with_loading_preset(SkeletonPreset::list(4))
                    .with_scroll_persist_key(scroll_key.clone()),
            ],
            1,
        );

        let sync_loading = state.sync(&loading_desc, policy, &mut store);
        assert_eq!(sync_loading.active_loading_phase, LoadingGatePhase::Visible);
        assert!(!sync_loading.active_content_ready);
        assert!(sync_loading.ready_scroll_keys.is_empty());
        assert!(sync_loading.needs_animation);

        // 加载在最短停留期满后完成：进入 Revealing 阶段并释放持久化滚动恢复键。
        assert!(state.tick(0.12, policy));
        let ready_desc = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1)
                    .with_loading(false)
                    .with_loading_config(LoadingGateConfig::immediate().with_min_visible_ms(100))
                    .with_scroll_persist_key(scroll_key.clone()),
            ],
            1,
        );
        let sync_ready = state.sync(&ready_desc, policy, &mut store);
        assert!(sync_ready.active_content_ready);
        assert_eq!(sync_ready.ready_scroll_keys, vec![scroll_key]);

        // 推进 reveal 动画至收敛：返回 false，回落静止零功耗。
        let mut steps = 0;
        while state.tick(0.05, policy) {
            steps += 1;
            assert!(steps < 60);
        }
        let sync_settled = state.sync(&ready_desc, policy, &mut store);
        assert_eq!(sync_settled.active_loading_phase, LoadingGatePhase::Ready);
        assert!(!sync_settled.needs_animation);
    }

    #[test]
    fn app_runtime_drives_content_transition_host_and_loading_shortcuts_to_idle() {
        use unbound_abi::NodeFlags;
        use unbound_math::{Rect, Vec2};
        use unbound_widgets::{LoadingOverlayDesc, SkeletonDesc, SpinnerDesc};

        use crate::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        };
        use unbound_text::TextStyle;

        struct HostTestState {
            active_page: u64,
            show_shortcuts: bool,
        }

        struct HostTestApp;

        impl Application for HostTestApp {
            type State = HostTestState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                HostTestState {
                    active_page: 1,
                    show_shortcuts: false,
                }
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Custom { id: 1, .. } => {
                        state.active_page = 2;
                        EventOutcome::new(DirtyFlags::ALL)
                    }
                    AppEvent::Custom { id: 2, .. } => {
                        state.active_page = 1;
                        EventOutcome::new(DirtyFlags::ALL)
                    }
                    AppEvent::Custom { id: 3, .. } => {
                        state.show_shortcuts = true;
                        EventOutcome::new(DirtyFlags::ALL)
                    }
                    AppEvent::Custom { id: 4, .. } => {
                        state.show_shortcuts = false;
                        EventOutcome::new(DirtyFlags::ALL)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let pages = vec![ContentPageSpec::new(1), ContentPageSpec::new(2)];
                ui.tab_content_host(9001u64, pages, state.active_page, |page_ui, page_id| {
                    *page_ui.use_state::<u32>(page_id * 100) = page_id as u32 * 10;
                    page_ui.text(
                        page_id * 100 + 1,
                        format!("Page {page_id}"),
                        TextStyle::default(),
                    );
                });
                if state.show_shortcuts {
                    ui.skeleton_preset(9101u64, SkeletonPreset::settings_cards(2), true);
                    ui.skeleton_box(
                        9102u64,
                        SkeletonDesc::new(Rect::new(0.0, 0.0, 80.0, 16.0)).animated(),
                    );
                    ui.spinner(
                        9103u64,
                        SpinnerDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0), 0.0),
                    );
                    ui.loading_overlay(
                        9104u64,
                        LoadingOverlayDesc::new(Rect::new(0.0, 0.0, 200.0, 100.0), true, 0.0),
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(HostTestApp, Vec2::new(800.0, 600.0));
        rt.set_motion_policy(unbound_anim::MotionPolicy::normal());
        let _ = rt.frame(0.0);

        // 验证外层宿主容器强制携带 `NodeFlags::CLIP`。
        let host_node = rt.node_keys.get(&9001u64).copied();
        assert!(host_node.is_some());
        if let Some(node_id) = host_node {
            let has_clip = rt
                .world()
                .get(node_id)
                .is_some_and(|n| n.desc.has(NodeFlags::CLIP));
            assert!(has_clip);
        }

        // 切至第 2 页触发默认 SingleEnter 转场，tick 必须返回非空 DirtyFlags 并最终收敛为 NONE。
        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        let first_tick = rt.tick(0.016);
        assert_ne!(first_tick, DirtyFlags::NONE);
        let _ = rt.frame(0.0);

        let mut settled = false;
        for _ in 0..80 {
            let d = rt.tick(0.05);
            let _ = rt.frame(0.0);
            if d == DirtyFlags::NONE {
                settled = true;
                break;
            }
        }
        assert!(
            settled,
            "content transition host must settle to DirtyFlags::NONE"
        );

        // 静止态继续 tick 保持零功耗 DirtyFlags::NONE。
        assert_eq!(rt.tick(0.016), DirtyFlags::NONE);

        // 开启加载快捷控件后产生持续刷新，开启减弱动效后立刻回落 DirtyFlags::NONE。
        let _ = rt.dispatch(AppEvent::Custom {
            id: 3,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        assert_ne!(rt.tick(0.016), DirtyFlags::NONE);

        rt.set_motion_policy(MotionPolicy::reduced());
        let _ = rt.frame(0.0);
        assert_eq!(rt.tick(0.016), DirtyFlags::NONE);

        // 切回第 1 页在减弱动效下瞬切，不产生动画脏帧。
        let _ = rt.dispatch(AppEvent::Custom {
            id: 2,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        assert_eq!(rt.tick(0.016), DirtyFlags::NONE);
    }

    #[test]
    fn skeleton_policy_supports_explicit_variants() {
        let auto_policy: super::SkeletonPolicy = super::SkeletonPolicy::AutoDerived;
        let sync_policy: super::SkeletonPolicy = super::SkeletonPolicy::SyncInMemory;
        let custom_policy: super::SkeletonPolicy<u32> = super::SkeletonPolicy::Custom(42);

        assert_eq!(auto_policy, super::SkeletonPolicy::AutoDerived);
        assert_eq!(sync_policy, super::SkeletonPolicy::SyncInMemory);
        assert_eq!(custom_policy, super::SkeletonPolicy::Custom(42));
        assert_ne!(auto_policy, sync_policy);
    }
}
