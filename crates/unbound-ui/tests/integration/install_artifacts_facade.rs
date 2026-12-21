//! `unbound-ui` 门面默认安装产物桥接重导出与零样板接线集成测试。
//!
//! 验证：
//! 1. `unbound-ui` 默认启用并重导出 `unbound_installer_bridge` 及核心类型，完全不依赖 `updater` feature；
//! 2. `bind_install_artifacts_wake` 与 `WakeHandle` 联动在后台线程探测完成后触发唤醒；
//! 3. `route_settings_event_with_install_artifacts` 自动分流安装产物事件与常规设置事件。

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use unbound_ui::desktop::{ThemePreference, WakeHandle};
use unbound_ui::settings::{
    ARTIFACTS_PROTOCOL_VERSION, ArtifactOperationOutcome, ArtifactOperationResult,
    ArtifactsApplyPlan, ArtifactsApplyResult, ArtifactsApplyStatus, ArtifactsQueryResponse,
    BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT, BuiltinSettingsModule, InstallArtifactCategory,
    InstallArtifactKind, InstallArtifactStatus, InstallArtifactsBackend, InstallArtifactsError,
    InstallArtifactsPhase, InstallArtifactsRuntime, InstallArtifactsSettingsBridge, InstallScope,
    ProtocolArtifactDescriptor, SettingsEvent, SettingsStore, SettingsViewState,
    bind_install_artifacts_wake, create_default_install_artifacts_bridge,
    route_settings_event_with_install_artifacts,
};

struct FacadeStubBackend;

impl InstallArtifactsBackend for FacadeStubBackend {
    fn query(&self) -> Result<Option<ArtifactsQueryResponse>, InstallArtifactsError> {
        let mut label = BTreeMap::new();
        label.insert("en".to_owned(), "Desktop shortcut".to_owned());
        Ok(Some(ArtifactsQueryResponse {
            protocol_version: ARTIFACTS_PROTOCOL_VERSION,
            app_id: "com.unbound.facade".to_owned(),
            scope: InstallScope::PerUser,
            elevation_required: false,
            elevation_supported: true,
            readonly_command_hint: None,
            artifacts: vec![ProtocolArtifactDescriptor {
                id: "shortcut.desktop".to_owned(),
                category: InstallArtifactCategory::Shortcuts,
                kind: InstallArtifactKind::Toggle,
                state: InstallArtifactStatus::Missing,
                mandatory: false,
                requires_elevation: false,
                builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT.to_owned()),
                label,
                description: BTreeMap::new(),
            }],
        }))
    }

    fn apply(
        &self,
        _plan: &ArtifactsApplyPlan,
    ) -> Result<ArtifactsApplyResult, InstallArtifactsError> {
        let mut snap = self.query()?.expect("snapshot");
        snap.artifacts[0].state = InstallArtifactStatus::Present;
        Ok(ArtifactsApplyResult {
            protocol_version: ARTIFACTS_PROTOCOL_VERSION,
            status: ArtifactsApplyStatus::Ok,
            results: vec![ArtifactOperationResult {
                id: "shortcut.desktop".to_owned(),
                outcome: ArtifactOperationOutcome::Applied,
                new_state: InstallArtifactStatus::Present,
                error: None,
            }],
            snapshot: Some(snap),
            message: None,
        })
    }
}

#[test]
fn facade_reexports_installer_bridge_and_wires_wake_handle_without_updater_feature() {
    assert_eq!(BuiltinSettingsModule::Installation.id(), "installation");

    // 验证默认构造器在测试/开发态（无收据）下安全完成探测且保持不可用隐藏态。
    let default_bridge = create_default_install_artifacts_bridge(None);
    assert!(default_bridge.wait_idle(Duration::from_secs(5)));
    let mut dev_view_state = SettingsViewState::new();
    default_bridge.sync(&mut dev_view_state);
    assert!(!dev_view_state.install_artifacts.is_available());

    // 验证 WakeHandle 绑定与统一事件路由辅助。
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let wake_hits_clone = Arc::clone(&wake_hits);
    let wake = WakeHandle::new();
    wake.set(Arc::new(move || {
        wake_hits_clone.fetch_add(1, Ordering::SeqCst);
    }));

    let runtime = Arc::new(InstallArtifactsRuntime::with_backend(
        Arc::new(FacadeStubBackend),
        None,
    ));
    let bridge = InstallArtifactsSettingsBridge::new(runtime);
    bind_install_artifacts_wake(&bridge, wake);

    assert!(bridge.start_probe());
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    assert!(wake_hits.load(Ordering::SeqCst) >= 1);

    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::new();
    bridge.sync(&mut view_state);
    assert!(view_state.install_artifacts.is_available());
    assert_eq!(
        view_state.install_artifacts.phase,
        InstallArtifactsPhase::Ready
    );

    // 常规设置事件走回落归约，返回 false。
    let handled_theme = route_settings_event_with_install_artifacts(
        &bridge,
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
        &mut store,
        &mut view_state,
    );
    assert!(!handled_theme);
    assert_eq!(
        store.builtin().appearance.theme,
        unbound_settings_core::ThemeMode::Dark
    );

    // 安装产物事件由桥接器消费，返回 true 并在后台应用。
    let handled_artifact = route_settings_event_with_install_artifacts(
        &bridge,
        &SettingsEvent::InstallArtifactSetEnabled {
            id: "shortcut.desktop".to_owned(),
            enabled: true,
        },
        &mut store,
        &mut view_state,
    );
    assert!(handled_artifact);
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    bridge.sync(&mut view_state);
    assert!(
        view_state
            .install_artifacts
            .find_artifact("shortcut.desktop")
            .expect("desktop artifact")
            .state
            .is_enabled()
    );
}
