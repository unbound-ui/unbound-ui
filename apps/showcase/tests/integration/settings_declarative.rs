//! 展厅统一声明式设置中心集成测试（#1981）：
//! - 验证 7 大新增内置模块（Workspace、InputAndSearch、Storage、Shortcuts、Diagnostics、Mcp、SystemAndPermissions）
//!   与 4 大纯内存沙箱伪后端在展厅设置中心全部激活可用；
//! - 验证声明式自定义模块（Toggle / Select / SoftRestart Slider）的 `store.revision()` 双向同步与软重启工作流；
//! - 验证 `SettingSurface::ExternalPopup` 全局搜索命中、`SettingsNavigationIntent::OpenExternalPopup`
//!   与展厅轻量浮层的开合及持久化写入闭环。

use serde_json::json;
use showcase::pages::PageId;
use showcase::pages::settings::{
    ACTION_EXTERNAL_POPUP_CLOSE, ACTION_EXTERNAL_POPUP_TOGGLE, SHOWCASE_CUSTOM_MODULE_ID,
    SHOWCASE_EXTERNAL_POPUP_SURFACE_ID, SHOWCASE_SETTING_CARD_DENSITY,
    SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY, SHOWCASE_SETTING_TELEMETRY_OPT_IN,
    SHOWCASE_SETTING_WORKER_THREADS, SettingsClickOutcome, apply_settings_event_to_showcase,
    handle_settings_click, sync_settings_text_inputs,
};
use showcase::shell::GalleryApp;
use showcase::state::GalleryState;
use showcase::updater::ShowcaseUpdater;
use unbound_app::{AppContext, AppRuntime, Locale};
use unbound_installer_bridge::{InstallArtifactsConfig, InstallArtifactsSettingsBridge};
use unbound_math::Vec2;
use unbound_settings::{
    BuiltinSettingsModule, STANDARD_GENERAL_MODULE_ID, SettingSurface, SettingsEvent,
    SettingsModuleId, SettingsNavigationIntent, SettingsSearchIndex, SidebarEntry,
    declarative_control_key, declarative_toggle_key, sync_declarative_controls_from_store,
};

#[test]
fn showcase_exposes_all_seven_new_builtin_modules_and_four_sandbox_bridges() {
    let state = GalleryState::default();
    let controller = &state.settings_controller;
    let vs = controller.view_state();

    // 1. 四大纯内存沙箱伪后端已激活对应条件内置模块。
    assert!(vs.shortcuts_runtime.enabled);
    assert!(vs.diagnostics_runtime.enabled);
    assert!(vs.mcp_runtime.enabled);
    assert!(vs.system_integration_runtime.enabled);

    // 2. 标准桌面预设默认激活 general 复合页，且统一重置严格单入口挂载于 Storage。
    assert!(controller.registry().is_standard_desktop_preset());
    assert_eq!(
        vs.active_module,
        SettingsModuleId::Custom(STANDARD_GENERAL_MODULE_ID.to_owned())
    );
    assert_eq!(
        controller.registry().reset_cleanup_host_module(),
        Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Storage))
    );

    // 3. 全部 7 大可选内置模块均出现在侧栏投影中。
    let projection = controller
        .registry()
        .project_sidebar_for_state(Locale::EnUs, vs);
    let visible_builtins: Vec<BuiltinSettingsModule> = projection
        .entries
        .iter()
        .filter_map(|entry| match entry {
            SidebarEntry::Item {
                module_id: SettingsModuleId::Builtin(b),
                ..
            } => Some(*b),
            _ => None,
        })
        .collect();

    // Showcase 预设主动收敛 InputAndSearch 以遵守扁平侧栏 <= 12 项硬上限（#2630）。
    for required in [
        BuiltinSettingsModule::Workspace,
        BuiltinSettingsModule::Storage,
        BuiltinSettingsModule::Shortcuts,
        BuiltinSettingsModule::Diagnostics,
        BuiltinSettingsModule::Mcp,
        BuiltinSettingsModule::SystemAndPermissions,
    ] {
        assert!(
            visible_builtins.contains(&required),
            "expected builtin module {required:?} to be active in Showcase settings sidebar"
        );
    }

    // 4. 注入 Appearance 的可扩展行在标准桌面预设下归属 general 复合页并可被搜索命中。
    let pixel_hits = SettingsSearchIndex::search_with_store(
        controller.registry(),
        controller.store(),
        Some(vs),
        "pixel snap",
        Locale::EnUs,
        10,
    );
    let pixel_hit = pixel_hits
        .iter()
        .find(|hit| hit.item_id == "appearance.showcase_pixel_snap")
        .expect("global search must hit Pixel Snap extension row inside general composite page");
    assert_eq!(
        pixel_hit.module_id,
        SettingsModuleId::Custom(STANDARD_GENERAL_MODULE_ID.to_owned())
    );
}

#[test]
fn showcase_declarative_custom_module_revision_two_way_sync_and_soft_restart() {
    let mut state = GalleryState::default();
    let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    let mut updater = ShowcaseUpdater::new_default();
    let install_artifacts =
        InstallArtifactsSettingsBridge::from_config(InstallArtifactsConfig::new());

    // 1. 首次从 store.revision() 同步声明式控件到 AppContext，第二次同版本幂等跳过。
    {
        let (store, view_state, _) = state.settings_controller.parts_mut();
        assert!(sync_declarative_controls_from_store(
            &ctx, store, view_state
        ));
        assert!(!sync_declarative_controls_from_store(
            &ctx, store, view_state
        ));
    }
    assert_eq!(
        ctx.switch_value(declarative_toggle_key(SHOWCASE_SETTING_TELEMETRY_OPT_IN)),
        Some(true)
    );
    assert_eq!(
        ctx.slider_value(declarative_control_key(SHOWCASE_SETTING_WORKER_THREADS)),
        Some(4.0)
    );

    // 2. Toggle 控件通过统一 handle_settings_click 零胶水写入 SettingsStore。
    let toggle_key = declarative_toggle_key(SHOWCASE_SETTING_TELEMETRY_OPT_IN);
    assert_eq!(
        handle_settings_click(
            toggle_key,
            &mut state,
            &mut ctx,
            &mut updater,
            &install_artifacts,
        ),
        SettingsClickOutcome::Handled
    );
    assert_eq!(
        state
            .settings_controller
            .store()
            .get_value(SHOWCASE_SETTING_TELEMETRY_OPT_IN),
        Some(json!(false))
    );

    // 3. Select 控件写入合法枚举值并持久化至 SettingsStore。
    apply_settings_event_to_showcase(
        &mut state,
        &SettingsEvent::DeclarativeValueChanged {
            key: SHOWCASE_SETTING_CARD_DENSITY.to_owned(),
            value: json!("compact"),
        },
        &mut ctx,
    );
    assert_eq!(
        state
            .settings_controller
            .store()
            .get_value(SHOWCASE_SETTING_CARD_DENSITY),
        Some(json!("compact"))
    );

    // 4. Slider（SoftRestart 项）通过 AppContext 双向回写 SettingsStore，并激活 SoftRestart 待重启标记。
    assert!(!state.settings_controller.store().requires_soft_restart());
    ctx.set_slider_value(
        declarative_control_key(SHOWCASE_SETTING_WORKER_THREADS),
        10.0,
    );
    assert!(sync_settings_text_inputs(&ctx, &mut state));
    assert_eq!(
        state
            .settings_controller
            .store()
            .get_value(SHOWCASE_SETTING_WORKER_THREADS),
        Some(json!(10))
    );
    assert!(state.settings_controller.store().requires_soft_restart());

    // 5. 切入声明式自定义模块并在无头运行时渲染一帧，验证零 panic 完整渲染。
    let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1280.0, 800.0));
    rt.application_mut().state.active_page = PageId::Settings;
    rt.application_mut()
        .state
        .settings_controller
        .view_state_mut()
        .active_module = SettingsModuleId::Custom(SHOWCASE_CUSTOM_MODULE_ID.to_owned());
    let _ = rt.frame(0.0);
}

#[test]
fn showcase_external_popup_search_intent_opens_and_toggles_demo_overlay() {
    let mut state = GalleryState::default();
    let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    let mut updater = ShowcaseUpdater::new_default();
    let install_artifacts =
        InstallArtifactsSettingsBridge::from_config(InstallArtifactsConfig::new());

    // 1. 全局搜索必须命中归属 ExternalPopup 表面的声明式设置项。
    let hits = SettingsSearchIndex::search_with_store(
        state.settings_controller.registry(),
        state.settings_controller.store(),
        Some(state.settings_controller.view_state()),
        "quick inspector",
        Locale::EnUs,
        10,
    );
    let popup_hit = hits
        .iter()
        .find(|hit| hit.item_id == SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY)
        .expect("global search must match ExternalPopup setting item");
    assert!(matches!(
        &popup_hit.surface,
        SettingSurface::ExternalPopup { surface_id, .. }
            if surface_id == SHOWCASE_EXTERNAL_POPUP_SURFACE_ID
    ));

    // 2. 派发 OpenExternalPopup 导航意图后，展厅轻量演示浮层打开并高亮对应 item_id。
    assert!(!state.external_popup_demo.open);
    apply_settings_event_to_showcase(
        &mut state,
        &SettingsEvent::NavigationIntent(SettingsNavigationIntent::OpenExternalPopup {
            surface_id: SHOWCASE_EXTERNAL_POPUP_SURFACE_ID.to_owned(),
            item_id: SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY.to_owned(),
        }),
        &mut ctx,
    );
    assert!(state.external_popup_demo.open);
    assert_eq!(
        state.external_popup_demo.surface_id,
        SHOWCASE_EXTERNAL_POPUP_SURFACE_ID
    );
    assert_eq!(
        state.external_popup_demo.highlighted_item_id,
        SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY
    );

    // 3. 在浮层内切换开关应直接写回 SettingsStore，点击关闭按钮应收起浮层。
    assert_eq!(
        handle_settings_click(
            ACTION_EXTERNAL_POPUP_TOGGLE,
            &mut state,
            &mut ctx,
            &mut updater,
            &install_artifacts,
        ),
        SettingsClickOutcome::Handled
    );
    assert_eq!(
        state
            .settings_controller
            .store()
            .get_value(SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY),
        Some(json!(true))
    );

    assert_eq!(
        handle_settings_click(
            ACTION_EXTERNAL_POPUP_CLOSE,
            &mut state,
            &mut ctx,
            &mut updater,
            &install_artifacts,
        ),
        SettingsClickOutcome::Handled
    );
    assert!(!state.external_popup_demo.open);
}
