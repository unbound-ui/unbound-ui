// lang-allow: 多语种安装产物设置契约与跨语种搜索集成测试
//! Spec #1941（ADR-0135）确定性集成测试：条件内置 `Installation` 模块与通用安装产物视图。
//!
//! 覆盖验收项：
//! 1. 条件显隐与侧栏分区顺序（默认隐藏、激活后位于 `System` 区且在 `Updates` 之上、`without_module` 裁剪生效）；
//! 2. 活跃页自动回退（不可用时 `Installation` 自动回退至首个可见模块）；
//! 3. 双层 i18n（已知 `builtin_i18n_key` 7 语种原生文案 + 未知扩展产物协议 `LocalizedText` 兜底 `en`）与跨语种搜索；
//! 4. `PerUser` 即点即用、Windows `PerMachine` 草稿批量提交与 UAC 取消保草稿、Linux `PerMachine` 只读态、`mandatory` 仅修复；
//! 5. 进页防抖刷新与无头 `AppRuntime` 渲染确定性键验证。

use unbound_app::i18n::Locale;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_math::Vec2;
use unbound_settings::{
    BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT, BUILTIN_ARTIFACT_KEY_PATH_ENTRY,
    BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT, BuiltinSettingsModule,
    DEFAULT_LINUX_READONLY_COMMAND_HINT, INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS,
    InstallArtifactAction, InstallArtifactCategory, InstallArtifactDescriptor, InstallArtifactKind,
    InstallArtifactOperation, InstallArtifactStatus, InstallArtifactsPhase,
    InstallArtifactsStrings, InstallScope, LocalizedText, NoopSettingsHooks,
    SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY, SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
    SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY, SettingsActionDecoder, SettingsEvent, SettingsModuleId,
    SettingsRegistry, SettingsSearchIndex, SettingsStore, SettingsViewConfig, SettingsViewState,
    apply_event, render_settings_view, settings_install_artifact_repair_key,
    settings_install_artifact_toggle_key,
};

fn sample_artifacts() -> Vec<InstallArtifactDescriptor> {
    vec![
        InstallArtifactDescriptor {
            id: "shortcut.desktop".to_owned(),
            category: InstallArtifactCategory::Shortcuts,
            kind: InstallArtifactKind::Toggle,
            state: InstallArtifactStatus::Present,
            mandatory: false,
            requires_elevation: false,
            builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT.to_owned()),
            label: LocalizedText::new("Desktop fallback"),
            description: LocalizedText::new("Desktop fallback desc"),
        },
        InstallArtifactDescriptor {
            id: "shortcut.start_menu".to_owned(),
            category: InstallArtifactCategory::Shortcuts,
            kind: InstallArtifactKind::Toggle,
            state: InstallArtifactStatus::Drifted,
            mandatory: true,
            requires_elevation: false,
            builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT.to_owned()),
            label: LocalizedText::new("Start Menu fallback"),
            description: LocalizedText::new("Start Menu fallback desc"),
        },
        InstallArtifactDescriptor {
            id: "integration.path".to_owned(),
            category: InstallArtifactCategory::SystemIntegration,
            kind: InstallArtifactKind::Toggle,
            state: InstallArtifactStatus::Missing,
            mandatory: false,
            requires_elevation: false,
            builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_PATH_ENTRY.to_owned()),
            label: LocalizedText::new("PATH fallback"),
            description: LocalizedText::new("PATH fallback desc"),
        },
        InstallArtifactDescriptor {
            id: "ext.shell_context_menu".to_owned(),
            category: InstallArtifactCategory::Maintenance,
            kind: InstallArtifactKind::Toggle,
            state: InstallArtifactStatus::Missing,
            mandatory: false,
            requires_elevation: false,
            builtin_i18n_key: None,
            label: LocalizedText::new("Explorer context menu")
                .with_tag("zh-CN", "资源管理器右键菜单"),
            description: LocalizedText::new("Register shell extension for quick launch")
                .with_tag("zh-CN", "注册外壳扩展以支持快速启动"),
        },
    ]
}

fn state_with_scope(scope: InstallScope, elevation_supported: bool) -> SettingsViewState {
    let mut state = SettingsViewState::default();
    state.install_artifacts.apply_snapshot(
        "com.unbound.demo",
        scope,
        matches!(scope, InstallScope::PerMachine),
        elevation_supported,
        sample_artifacts(),
    );
    state
}

struct InstallSettingsTestApp {
    locale: Locale,
    state: Option<SettingsStore>,
    view_state: SettingsViewState,
    registry: SettingsRegistry,
}

impl Application for InstallSettingsTestApp {
    type State = (SettingsStore, SettingsViewState, SettingsRegistry);

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        (
            self.state.take().unwrap_or_default(),
            self.view_state.clone(),
            self.registry.clone(),
        )
    }

    fn reduce(&mut self, _: &mut Self::State, event: AppEvent, _: &mut AppContext) -> EventOutcome {
        let dirty = match event {
            AppEvent::Resize { .. } => DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT),
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = SettingsViewConfig::new(self.locale);
        let mut vs = state.1.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(
            ui,
            0x1941_0001,
            &cfg,
            &state.0,
            &mut vs,
            &state.2,
            &mut hooks,
        );
    }
}

#[test]
fn conditional_visibility_sidebar_order_and_active_fallback() {
    let registry = SettingsRegistry::with_default_modules();
    let default_state = SettingsViewState::default();
    assert!(!default_state.install_artifacts.is_available());

    // 默认无运行期快照时，既有 project_sidebar 与 project_sidebar_for_state 均隐藏 Installation。
    let proj_default = registry.project_sidebar(Locale::EnUs);
    let ids_default: Vec<SettingsModuleId> = proj_default
        .flatten_main_items()
        .into_iter()
        .map(|(_, id)| id)
        .collect();
    assert!(!ids_default.contains(&SettingsModuleId::Builtin(
        BuiltinSettingsModule::Installation
    )));
    assert_eq!(
        proj_default,
        registry.project_sidebar_for_state(Locale::EnUs, &default_state)
    );

    // 不可用时，若当前活跃页落在 Installation，必须自动回退至首个可见模块（Appearance）。
    let fallback = registry.resolve_visible_active_module(
        &SettingsModuleId::Builtin(BuiltinSettingsModule::Installation),
        Some(&default_state),
    );
    assert_eq!(
        fallback,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
    );

    // 激活后，Installation 展示在 System 区且严格位于 Updates 之上。
    let active_state = state_with_scope(InstallScope::PerUser, false);
    let proj_active = registry.project_sidebar_for_state(Locale::EnUs, &active_state);
    let ids_active: Vec<SettingsModuleId> = proj_active
        .flatten_main_items()
        .into_iter()
        .map(|(_, id)| id)
        .collect();
    let inst_pos = ids_active
        .iter()
        .position(|id| *id == SettingsModuleId::Builtin(BuiltinSettingsModule::Installation))
        .expect("Installation must appear when available");
    let updates_pos = ids_active
        .iter()
        .position(|id| *id == SettingsModuleId::Builtin(BuiltinSettingsModule::Updates))
        .expect("Updates must appear");
    assert_eq!(inst_pos + 1, updates_pos);

    // without_module 裁剪后即使运行期可用也不得再出现。
    let mut trimmed = SettingsRegistry::with_default_modules();
    trimmed.without_module(BuiltinSettingsModule::Installation);
    let proj_trimmed = trimmed.project_sidebar_for_state(Locale::EnUs, &active_state);
    assert!(
        !proj_trimmed
            .flatten_main_items()
            .iter()
            .any(|(_, id)| *id == SettingsModuleId::Builtin(BuiltinSettingsModule::Installation))
    );
}

#[test]
fn dual_layer_i18n_seven_locales_and_cross_locale_search() {
    let registry = SettingsRegistry::with_default_modules();
    let unavailable = SettingsViewState::default();

    // 不可用时全局搜索严禁返回任何 Installation 命中。
    assert!(
        SettingsSearchIndex::search(&registry, "Desktop shortcut", Locale::EnUs, 20)
            .iter()
            .all(|h| h.module_id != SettingsModuleId::Builtin(BuiltinSettingsModule::Installation))
    );
    assert!(
        SettingsSearchIndex::search_for_state(
            &registry,
            &unavailable,
            "Desktop shortcut",
            Locale::EnUs,
            20,
        )
        .iter()
        .all(|h| h.module_id != SettingsModuleId::Builtin(BuiltinSettingsModule::Installation))
    );

    // 7 语种原生文案全非空，且德语/法语原生区分英文。
    for locale in Locale::ALL {
        let s = InstallArtifactsStrings::for_locale(locale);
        assert!(!s.module_title.is_empty());
        assert!(!s.btn_recheck.is_empty());
        assert!(!s.btn_apply_changes.is_empty());
    }
    assert_eq!(
        InstallArtifactsStrings::for_locale(Locale::DeDe).module_title,
        "Installation"
    );
    assert_eq!(
        InstallArtifactsStrings::for_locale(Locale::FrFr).btn_recheck,
        "Vérifier à nouveau"
    );

    let active = state_with_scope(InstallScope::PerUser, false);
    // 已知内置产物优先消费 7 语种原生文案（而非协议 fallback）。
    assert_eq!(
        active.install_artifacts.artifacts[0].resolved_label(Locale::ZhCn),
        "桌面快捷方式"
    );
    assert_eq!(
        active.install_artifacts.artifacts[0].resolved_label(Locale::DeDe),
        "Desktop-Verknüpfung"
    );
    // 未知扩展产物消费协议 LocalizedText，未覆盖语种回退 en。
    let ext = &active.install_artifacts.artifacts[3];
    assert_eq!(ext.resolved_label(Locale::ZhCn), "资源管理器右键菜单");
    assert_eq!(ext.resolved_label(Locale::EnUs), "Explorer context menu");
    assert_eq!(ext.resolved_label(Locale::JaJp), "Explorer context menu");

    // 跨语种检索：英文界面搜中文内置产物、英文界面搜中文未知扩展产物均须命中。
    let hits_builtin =
        SettingsSearchIndex::search_for_state(&registry, &active, "桌面快捷方式", Locale::EnUs, 10);
    assert!(
        hits_builtin
            .iter()
            .any(|h| h.item_id == "installation.artifact.shortcut.desktop")
    );

    let hits_ext = SettingsSearchIndex::search_for_state(
        &registry,
        &active,
        "资源管理器右键菜单",
        Locale::EnUs,
        10,
    );
    assert!(
        hits_ext
            .iter()
            .any(|h| h.item_id == "installation.artifact.ext.shell_context_menu")
    );
}

#[test]
fn per_user_immediate_and_mandatory_repair_only_contract() {
    let registry = SettingsRegistry::with_default_modules();
    let mut state = state_with_scope(InstallScope::PerUser, false);

    // 1. 普通开关可切换，立即进入 busy_artifact_ids 反馈态。
    let toggle_ev = SettingsActionDecoder::decode(
        settings_install_artifact_toggle_key(0),
        &SettingsStore::default(),
        &mut state,
        &registry,
    );
    assert_eq!(
        toggle_ev,
        Some(SettingsEvent::InstallArtifactSetEnabled {
            id: "shortcut.desktop".to_owned(),
            enabled: false,
        })
    );
    apply_event(
        &mut SettingsStore::default(),
        &mut state,
        &toggle_ev.expect("toggle event"),
    );
    assert!(state.install_artifacts.is_artifact_busy("shortcut.desktop"));
    // 模拟首条单点操作回执完成，恢复空闲态后再验证强制产物修复动作。
    state.install_artifacts.phase = InstallArtifactsPhase::Ready;
    state.install_artifacts.busy_artifact_ids.clear();

    // 2. mandatory = true 产物禁止关闭，仅在 Drifted/Missing 时允许修复。
    assert_eq!(
        SettingsActionDecoder::decode(
            settings_install_artifact_toggle_key(1),
            &SettingsStore::default(),
            &mut state,
            &registry
        ),
        None
    );
    let repair_ev = SettingsActionDecoder::decode(
        settings_install_artifact_repair_key(1),
        &SettingsStore::default(),
        &mut state,
        &registry,
    );
    assert_eq!(
        repair_ev,
        Some(SettingsEvent::InstallArtifactRepair {
            id: "shortcut.start_menu".to_owned(),
        })
    );
    apply_event(
        &mut SettingsStore::default(),
        &mut state,
        &repair_ev.expect("repair event"),
    );
    assert!(
        state
            .install_artifacts
            .is_artifact_busy("shortcut.start_menu")
    );
}

#[test]
fn windows_per_machine_staged_batch_and_uac_cancel_preserves_drafts() {
    let registry = SettingsRegistry::with_default_modules();
    let mut state = state_with_scope(InstallScope::PerMachine, true);

    assert!(state.install_artifacts.uses_staged_batch_mode());
    assert!(!state.install_artifacts.is_read_only());

    // 暂存多条变更（关闭桌面快捷方式 + 修复开始菜单 + 启用 PATH）。
    apply_event(
        &mut SettingsStore::default(),
        &mut state,
        &SettingsEvent::InstallArtifactSetEnabled {
            id: "shortcut.desktop".to_owned(),
            enabled: false,
        },
    );
    apply_event(
        &mut SettingsStore::default(),
        &mut state,
        &SettingsEvent::InstallArtifactRepair {
            id: "shortcut.start_menu".to_owned(),
        },
    );
    apply_event(
        &mut SettingsStore::default(),
        &mut state,
        &SettingsEvent::InstallArtifactSetEnabled {
            id: "integration.path".to_owned(),
            enabled: true,
        },
    );
    assert_eq!(state.install_artifacts.pending_count(), 3);

    // 批量提交按钮解码出按声明顺序排列的全部操作。
    let batch_ev = SettingsActionDecoder::decode(
        SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
        &SettingsStore::default(),
        &mut state,
        &registry,
    );
    assert_eq!(
        batch_ev,
        Some(SettingsEvent::InstallArtifactApplyBatch {
            operations: vec![
                InstallArtifactOperation::new("shortcut.desktop", InstallArtifactAction::Disable),
                InstallArtifactOperation::new("shortcut.start_menu", InstallArtifactAction::Repair),
                InstallArtifactOperation::new("integration.path", InstallArtifactAction::Enable),
            ],
        })
    );

    // 模拟用户取消 UAC：优雅保留全部已暂存草稿。
    apply_event(
        &mut SettingsStore::default(),
        &mut state,
        &batch_ev.expect("batch event"),
    );
    assert_eq!(
        state.install_artifacts.phase,
        InstallArtifactsPhase::Applying
    );
    state
        .install_artifacts
        .mark_elevation_cancelled(Some("User cancelled UAC".to_owned()));
    assert_eq!(
        state.install_artifacts.phase,
        InstallArtifactsPhase::ElevationCancelled
    );
    assert_eq!(state.install_artifacts.pending_count(), 3);

    // 放弃更改清空全部草稿并回到 Ready。
    let discard_ev = SettingsActionDecoder::decode(
        SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
        &SettingsStore::default(),
        &mut state,
        &registry,
    );
    assert_eq!(
        discard_ev,
        Some(SettingsEvent::InstallArtifactDiscardPending)
    );
    apply_event(
        &mut SettingsStore::default(),
        &mut state,
        &discard_ev.expect("discard event"),
    );
    assert!(!state.install_artifacts.has_pending_changes());
    assert_eq!(state.install_artifacts.phase, InstallArtifactsPhase::Ready);
}

#[test]
fn linux_per_machine_readonly_blocks_mutations_and_provides_sudo_hint() {
    let registry = SettingsRegistry::with_default_modules();
    let mut state = state_with_scope(InstallScope::PerMachine, false);

    assert!(state.install_artifacts.is_read_only());

    // 已以 root/sudo 提权运行时（elevation_required = false）不再强制只读。
    let mut elevated_linux = state.clone();
    elevated_linux.install_artifacts.elevation_required = false;
    assert!(!elevated_linux.install_artifacts.is_read_only());

    assert_eq!(
        state.install_artifacts.effective_readonly_command_hint(),
        DEFAULT_LINUX_READONLY_COMMAND_HINT
    );

    // 只读态严禁解码开关、修复或批量提交，但允许顶部「重新检查」。
    assert_eq!(
        SettingsActionDecoder::decode(
            settings_install_artifact_toggle_key(0),
            &SettingsStore::default(),
            &mut state,
            &registry
        ),
        None
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            settings_install_artifact_repair_key(1),
            &SettingsStore::default(),
            &mut state,
            &registry
        ),
        None
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
            &SettingsStore::default(),
            &mut state,
            &registry
        ),
        Some(SettingsEvent::InstallArtifactRefresh)
    );
}

#[test]
fn enter_page_refresh_is_debounced() {
    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = state_with_scope(InstallScope::PerUser, false);
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Installation);

    // 首次进入立即触发。
    assert_eq!(
        view_state.poll_install_artifacts_enter_refresh(&registry, 10_000),
        Some(SettingsEvent::InstallArtifactRefresh)
    );
    // 停留在同一页不重复触发。
    assert_eq!(
        view_state.poll_install_artifacts_enter_refresh(&registry, 10_500),
        None
    );

    // 切走并在防抖窗口内切回：被防抖拦截。
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
    assert_eq!(
        view_state.poll_install_artifacts_enter_refresh(&registry, 10_600),
        None
    );
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Installation);
    assert_eq!(
        view_state.poll_install_artifacts_enter_refresh(
            &registry,
            10_000 + INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS - 1,
        ),
        None
    );

    // 超过防抖窗口再次切入：允许触发。
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
    assert_eq!(
        view_state.poll_install_artifacts_enter_refresh(&registry, 12_000),
        None
    );
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Installation);
    assert_eq!(
        view_state.poll_install_artifacts_enter_refresh(
            &registry,
            10_000 + INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS,
        ),
        Some(SettingsEvent::InstallArtifactRefresh)
    );
}

#[test]
fn headless_runtime_renders_all_three_modes_with_deterministic_keys() {
    let registry = SettingsRegistry::with_default_modules();

    // 1. Windows PerMachine + 待提交草稿 + UAC 取消态。
    let mut win_state = state_with_scope(InstallScope::PerMachine, true);
    win_state
        .install_artifacts
        .stage_toggle("shortcut.desktop", false);
    win_state.install_artifacts.mark_elevation_cancelled(None);
    win_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Installation);

    let mut rt = AppRuntime::new(
        InstallSettingsTestApp {
            locale: Locale::ZhCn,
            state: Some(SettingsStore::default()),
            view_state: win_state,
            registry: registry.clone(),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.widget_rect(SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(settings_install_artifact_toggle_key(0))
            .is_some()
    );
    assert!(
        rt.widget_rect(settings_install_artifact_repair_key(1))
            .is_some()
    );

    // 2. Linux PerMachine 只读态：不渲染批量提交按钮，但渲染重新检查与禁用开关。
    let mut linux_state = state_with_scope(InstallScope::PerMachine, false);
    linux_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Installation);
    let mut rt_linux = AppRuntime::new(
        InstallSettingsTestApp {
            locale: Locale::EnUs,
            state: Some(SettingsStore::default()),
            view_state: linux_state,
            registry,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_linux.frame(1.0 / 60.0);
    assert!(
        rt_linux
            .widget_rect(SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY)
            .is_some()
    );
    assert!(
        rt_linux
            .widget_rect(SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY)
            .is_none()
    );
}
