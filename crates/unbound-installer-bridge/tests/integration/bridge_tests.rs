// lang-allow: 协议 v1 多语种 LocalizedText 测试载荷与离线确定性集成测试
//! 工单 #1942（ADR-0135）离线确定性集成测试：
//! 1. 协议 v1 编解码（`ok` / `partial` / `elevation_cancelled` / `failed`、未知字段前向兼容与未知扩展产物透传）；
//! 2. `DefaultInstallArtifactsBackend` 无收据单次 `metadata()` 零子进程早退、旧版维护代理静默降级、
//!    独立随机临时子目录传参与读后即时清理；
//! 3. `InstallArtifactsRuntime` 与 `InstallArtifactsSettingsBridge` 后台线程探测/执行、`WakeCallback`
//!    唤醒、`PerUser` 即点即用、`PerMachine` 草稿批量提交、UAC 取消保草稿、部分失败与 Linux 只读态。

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(unix)]
use unbound_installer_bridge::INSTALLER_RECEIPT_FILE_NAME;
use unbound_installer_bridge::{
    ARTIFACTS_PROTOCOL_VERSION, ArtifactOperationOutcome, ArtifactOperationResult,
    ArtifactsApplyPlan, ArtifactsApplyResult, ArtifactsApplyStatus, ArtifactsQueryResponse,
    DefaultInstallArtifactsBackend, InstallArtifactsBackend, InstallArtifactsBridgeOutcome,
    InstallArtifactsError, InstallArtifactsRuntime, InstallArtifactsSettingsBridge,
    ProtocolArtifactDescriptor, ProtocolError, decode_apply_result, decode_query_response,
    encode_apply_plan,
};
use unbound_settings::{
    BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT, BuiltinSettingsModule, InstallArtifactAction,
    InstallArtifactCategory, InstallArtifactKind, InstallArtifactOperation, InstallArtifactStatus,
    InstallArtifactsPhase, InstallScope, Locale, SettingsEvent, SettingsModuleId, SettingsRegistry,
    SettingsViewState,
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

fn unique_test_dir(prefix: &str) -> PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "unbound_installer_bridge_test_{prefix}_{}_{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn sample_per_user_snapshot() -> ArtifactsQueryResponse {
    let mut desktop_label = BTreeMap::new();
    desktop_label.insert("en".to_owned(), "Desktop shortcut".to_owned());
    desktop_label.insert("zh-CN".to_owned(), "桌面快捷方式".to_owned());

    let mut ext_label = BTreeMap::new();
    ext_label.insert("en".to_owned(), "Explorer Context Menu".to_owned());
    ext_label.insert("zh-CN".to_owned(), "资源管理器右键菜单".to_owned());

    ArtifactsQueryResponse {
        protocol_version: ARTIFACTS_PROTOCOL_VERSION,
        app_id: "com.unbound.showcase".to_owned(),
        scope: InstallScope::PerUser,
        elevation_required: false,
        elevation_supported: true,
        readonly_command_hint: None,
        artifacts: vec![
            ProtocolArtifactDescriptor {
                id: "shortcut.desktop".to_owned(),
                category: InstallArtifactCategory::Shortcuts,
                kind: InstallArtifactKind::Toggle,
                state: InstallArtifactStatus::Missing,
                mandatory: false,
                requires_elevation: false,
                builtin_i18n_key: Some(BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT.to_owned()),
                label: desktop_label,
                description: BTreeMap::new(),
            },
            ProtocolArtifactDescriptor {
                id: "ext.context_menu".to_owned(),
                category: InstallArtifactCategory::SystemIntegration,
                kind: InstallArtifactKind::Toggle,
                state: InstallArtifactStatus::Present,
                mandatory: false,
                requires_elevation: false,
                builtin_i18n_key: None,
                label: ext_label,
                description: BTreeMap::new(),
            },
        ],
    }
}

fn sample_per_machine_snapshot(elevation_supported: bool) -> ArtifactsQueryResponse {
    let mut snap = sample_per_user_snapshot();
    snap.scope = InstallScope::PerMachine;
    snap.elevation_required = true;
    snap.elevation_supported = elevation_supported;
    for item in &mut snap.artifacts {
        item.requires_elevation = true;
    }
    snap
}

struct MockBackend {
    query_result: Mutex<Result<Option<ArtifactsQueryResponse>, InstallArtifactsError>>,
    apply_result: Mutex<Result<ArtifactsApplyResult, InstallArtifactsError>>,
    query_calls: AtomicUsize,
    apply_calls: AtomicUsize,
    recorded_plans: Mutex<Vec<ArtifactsApplyPlan>>,
}

impl MockBackend {
    fn new(
        query_result: Result<Option<ArtifactsQueryResponse>, InstallArtifactsError>,
        apply_result: Result<ArtifactsApplyResult, InstallArtifactsError>,
    ) -> Self {
        Self {
            query_result: Mutex::new(query_result),
            apply_result: Mutex::new(apply_result),
            query_calls: AtomicUsize::new(0),
            apply_calls: AtomicUsize::new(0),
            recorded_plans: Mutex::new(Vec::new()),
        }
    }

    fn set_apply_result(&self, result: Result<ArtifactsApplyResult, InstallArtifactsError>) {
        *self.apply_result.lock().expect("lock apply_result") = result;
    }
}

impl InstallArtifactsBackend for MockBackend {
    fn query(&self) -> Result<Option<ArtifactsQueryResponse>, InstallArtifactsError> {
        self.query_calls.fetch_add(1, Ordering::SeqCst);
        self.query_result.lock().expect("lock query_result").clone()
    }

    fn apply(
        &self,
        plan: &ArtifactsApplyPlan,
    ) -> Result<ArtifactsApplyResult, InstallArtifactsError> {
        self.apply_calls.fetch_add(1, Ordering::SeqCst);
        self.recorded_plans
            .lock()
            .expect("lock recorded_plans")
            .push(plan.clone());
        self.apply_result.lock().expect("lock apply_result").clone()
    }
}

#[test]
fn protocol_v1_decodes_query_with_unknown_fields_and_extension_artifacts() {
    let raw = r#"{
        "protocol_version": 1,
        "app_id": "com.unbound.demo",
        "scope": "per_user",
        "elevation_required": false,
        "elevation_supported": true,
        "future_top_level_field": { "nested": [1, 2, 3] },
        "artifacts": [
            {
                "id": "shortcut.desktop",
                "category": "shortcuts",
                "kind": "toggle",
                "state": "present",
                "mandatory": false,
                "requires_elevation": false,
                "builtin_i18n_key": "artifact.shortcut.desktop",
                "label": { "en": "Desktop shortcut", "zh-CN": "桌面快捷方式" },
                "description": { "en": "Create desktop shortcut" },
                "unknown_artifact_meta": "ignored"
            },
            {
                "id": "ext.future_plugin",
                "category": "future_unknown_category",
                "kind": "future_unknown_kind",
                "state": "future_unknown_state",
                "mandatory": false,
                "requires_elevation": false,
                "label": { "en": "Future Extension", "zh-CN": "未来扩展产物" },
                "description": { "en": "Forward-compatible artifact" }
            }
        ]
    }"#;

    let decoded = decode_query_response(raw).expect("valid v1 query response");
    assert_eq!(decoded.protocol_version, 1);
    assert_eq!(decoded.app_id, "com.unbound.demo");
    assert_eq!(decoded.scope, InstallScope::PerUser);
    assert_eq!(decoded.artifacts.len(), 2);

    let settings_descs = decoded.to_settings_descriptors();
    assert_eq!(
        settings_descs[0].category,
        InstallArtifactCategory::Shortcuts
    );
    assert_eq!(settings_descs[0].kind, InstallArtifactKind::Toggle);
    assert_eq!(settings_descs[0].state, InstallArtifactStatus::Present);

    // 未知枚举值前向降级且扩展产物多语种文案无损透传。
    assert_eq!(
        settings_descs[1].category,
        InstallArtifactCategory::Maintenance
    );
    assert_eq!(settings_descs[1].kind, InstallArtifactKind::Action);
    assert_eq!(settings_descs[1].state, InstallArtifactStatus::Unavailable);
    assert_eq!(
        settings_descs[1].resolved_label(Locale::EnUs),
        "Future Extension"
    );
    assert_eq!(
        settings_descs[1].resolved_label(Locale::ZhCn),
        "未来扩展产物"
    );
    assert_eq!(
        settings_descs[1].resolved_label(Locale::JaJp),
        "Future Extension"
    );
}

#[test]
fn protocol_v1_rejects_unsupported_version_and_covers_all_apply_statuses() {
    let unsupported =
        r#"{"protocol_version": 2, "app_id": "x", "scope": "per_user", "artifacts": []}"#;
    assert_eq!(
        decode_query_response(unsupported),
        Err(ProtocolError::UnsupportedVersion {
            expected: 1,
            actual: 2,
        })
    );

    let plan = ArtifactsApplyPlan::v1(vec![
        InstallArtifactOperation::new("shortcut.desktop", InstallArtifactAction::Enable),
        InstallArtifactOperation::new("integration.path", InstallArtifactAction::Repair),
    ]);
    let encoded = encode_apply_plan(&plan).expect("encode v1 plan");
    let decoded_plan: ArtifactsApplyPlan =
        serde_json::from_str(&encoded).expect("roundtrip plan json");
    assert_eq!(decoded_plan, plan);

    for (status_str, expected_status) in [
        ("ok", ArtifactsApplyStatus::Ok),
        ("partial", ArtifactsApplyStatus::Partial),
        (
            "elevation_cancelled",
            ArtifactsApplyStatus::ElevationCancelled,
        ),
        ("failed", ArtifactsApplyStatus::Failed),
    ] {
        let raw = format!(
            r#"{{
                "protocol_version": 1,
                "status": "{status_str}",
                "future_flag": true,
                "results": [
                    {{
                        "id": "shortcut.desktop",
                        "outcome": "applied",
                        "new_state": "present",
                        "error": null,
                        "extra": 42
                    }}
                ],
                "snapshot": null
            }}"#
        );
        let parsed = decode_apply_result(&raw).expect("decode apply result");
        assert_eq!(parsed.status, expected_status);
        assert_eq!(parsed.results.len(), 1);
        assert_eq!(parsed.results[0].outcome, ArtifactOperationOutcome::Applied);
        assert_eq!(parsed.results[0].new_state, InstallArtifactStatus::Present);
    }
}

#[test]
fn default_backend_exits_early_without_spawning_when_receipt_is_missing() {
    let dir = unique_test_dir("no_receipt");
    let marker = dir.join("stub_was_invoked.marker");

    // 即使目录内存在同名 stub，只要缺少 `.unbound-installer-receipt.json` 就绝不能拉起任何子进程。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let stub_path = dir.join("uninstall");
        let script = format!(
            "#!/bin/sh\necho invoked > \"{}\"\nexit 0\n",
            marker.display()
        );
        fs::write(&stub_path, script).expect("write stub script");
        fs::set_permissions(&stub_path, fs::Permissions::from_mode(0o755)).expect("chmod stub");
    }
    #[cfg(windows)]
    {
        let stub_path = dir.join("uninstall.exe");
        fs::write(&stub_path, b"not-executed").expect("write stub placeholder");
    }

    let backend = DefaultInstallArtifactsBackend::for_install_dir(&dir);
    let result = backend.query().expect("query without receipt must succeed");
    assert!(result.is_none(), "missing receipt must return Ok(None)");
    assert!(
        !marker.exists(),
        "maintenance stub must never be spawned when receipt is absent"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn default_backend_degrades_silently_for_legacy_stub_and_cleans_random_temp_dir() {
    use std::os::unix::fs::PermissionsExt;

    // 1. 旧版卸载程序不支持 `artifacts` 子命令退出非零 -> 静默返回 Ok(None)。
    let legacy_dir = unique_test_dir("legacy_stub");
    fs::write(legacy_dir.join(INSTALLER_RECEIPT_FILE_NAME), "{}").expect("write receipt");
    let legacy_stub = legacy_dir.join("uninstall");
    fs::write(
        &legacy_stub,
        "#!/bin/sh\necho 'unknown subcommand' >&2\nexit 2\n",
    )
    .expect("write legacy stub");
    fs::set_permissions(&legacy_stub, fs::Permissions::from_mode(0o755))
        .expect("chmod legacy stub");

    let legacy_backend = DefaultInstallArtifactsBackend::for_install_dir(&legacy_dir);
    let legacy_res = legacy_backend
        .query()
        .expect("legacy stub non-zero exit must degrade silently");
    assert!(legacy_res.is_none());
    let _ = fs::remove_dir_all(&legacy_dir);

    // 2. 新版维护代理：`query` 正常解析 + `apply` 通过独立随机临时子目录传递 plan/result 并读后即清。
    let active_dir = unique_test_dir("active_stub");
    let temp_root = unique_test_dir("temp_root");
    fs::write(active_dir.join(INSTALLER_RECEIPT_FILE_NAME), "{}").expect("write receipt");
    let stub = active_dir.join("uninstall");
    let script = r#"#!/bin/sh
if [ "$1" = "artifacts" ] && [ "$2" = "query" ]; then
  cat <<'EOF'
{"protocol_version":1,"app_id":"com.unbound.test","scope":"per_user","elevation_required":false,"elevation_supported":true,"artifacts":[{"id":"shortcut.desktop","category":"shortcuts","kind":"toggle","state":"missing","mandatory":false,"requires_elevation":false,"builtin_i18n_key":"artifact.shortcut.desktop","label":{"en":"Desktop shortcut"},"description":{"en":"Desktop"}}]}
EOF
  exit 0
fi
if [ "$1" = "artifacts" ] && [ "$2" = "apply" ]; then
  plan_file=""
  result_file=""
  shift 2
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --plan-file) plan_file="$2"; shift 2 ;;
      --result-file) result_file="$2"; shift 2 ;;
      *) shift 1 ;;
    esac
  done
  if [ ! -f "$plan_file" ]; then
    echo "missing plan file" >&2
    exit 3
  fi
  cat <<'EOF' > "$result_file"
{"protocol_version":1,"status":"ok","results":[{"id":"shortcut.desktop","outcome":"applied","new_state":"present","error":null}],"snapshot":{"protocol_version":1,"app_id":"com.unbound.test","scope":"per_user","elevation_required":false,"elevation_supported":true,"artifacts":[{"id":"shortcut.desktop","category":"shortcuts","kind":"toggle","state":"present","mandatory":false,"requires_elevation":false,"builtin_i18n_key":"artifact.shortcut.desktop","label":{"en":"Desktop shortcut"},"description":{"en":"Desktop"}}]}}
EOF
  exit 0
fi
exit 1
"#;
    fs::write(&stub, script).expect("write active stub");
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod active stub");

    let backend =
        DefaultInstallArtifactsBackend::for_install_dir(&active_dir).with_temp_root(&temp_root);
    let queried = backend
        .query()
        .expect("query active stub")
        .expect("active stub must return snapshot");
    assert_eq!(queried.app_id, "com.unbound.test");
    assert_eq!(queried.artifacts.len(), 1);
    assert_eq!(queried.artifacts[0].state, InstallArtifactStatus::Missing);

    let plan = ArtifactsApplyPlan::v1(vec![InstallArtifactOperation::new(
        "shortcut.desktop",
        InstallArtifactAction::Enable,
    )]);
    let applied = backend.apply(&plan).expect("apply via temp subdir");
    assert_eq!(applied.status, ArtifactsApplyStatus::Ok);
    assert_eq!(applied.results[0].new_state, InstallArtifactStatus::Present);

    // 验证随机临时子目录在读回后已立即彻底清理。
    let remaining: Vec<_> = fs::read_dir(&temp_root)
        .expect("read temp_root")
        .filter_map(Result::ok)
        .collect();
    assert!(
        remaining.is_empty(),
        "random temp subdir must be cleaned immediately after apply, leftover: {remaining:?}"
    );

    let _ = fs::remove_dir_all(&active_dir);
    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn runtime_and_bridge_handle_per_user_immediate_apply_and_wake_callback() {
    let initial = sample_per_user_snapshot();
    let mut after = initial.clone();
    after.artifacts[0].state = InstallArtifactStatus::Present;

    let backend = Arc::new(MockBackend::new(
        Ok(Some(initial)),
        Ok(ArtifactsApplyResult {
            protocol_version: ARTIFACTS_PROTOCOL_VERSION,
            status: ArtifactsApplyStatus::Ok,
            results: vec![ArtifactOperationResult {
                id: "shortcut.desktop".to_owned(),
                outcome: ArtifactOperationOutcome::Applied,
                new_state: InstallArtifactStatus::Present,
                error: None,
            }],
            snapshot: Some(after),
            message: None,
        }),
    ));

    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_counter = Arc::clone(&wake_count);
    let runtime = Arc::new(InstallArtifactsRuntime::with_backend(
        Arc::clone(&backend) as Arc<dyn InstallArtifactsBackend>,
        Some(Arc::new(move || {
            wake_counter.fetch_add(1, Ordering::SeqCst);
        })),
    ));
    let bridge = InstallArtifactsSettingsBridge::new(Arc::clone(&runtime));
    let mut settings = SettingsViewState::default();

    assert!(bridge.start_probe());
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);

    assert!(settings.install_artifacts.is_available());
    assert_eq!(settings.install_artifacts.scope, InstallScope::PerUser);
    assert_eq!(
        settings.install_artifacts.phase,
        InstallArtifactsPhase::Ready
    );
    assert!(wake_count.load(Ordering::SeqCst) >= 1);

    // 非安装产物事件必须返回 Ignored。
    assert_eq!(
        bridge.handle_event(&SettingsEvent::UiScaleChanged(1.25), &mut settings),
        InstallArtifactsBridgeOutcome::Ignored
    );

    // PerUser 点击开关立即后台执行并唤醒界面。
    let wake_before_apply = wake_count.load(Ordering::SeqCst);
    let outcome = bridge.handle_event(
        &SettingsEvent::InstallArtifactSetEnabled {
            id: "shortcut.desktop".to_owned(),
            enabled: true,
        },
        &mut settings,
    );
    assert_eq!(outcome, InstallArtifactsBridgeOutcome::Handled);
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);

    assert_eq!(backend.apply_calls.load(Ordering::SeqCst), 1);
    assert!(wake_count.load(Ordering::SeqCst) > wake_before_apply);
    assert_eq!(
        settings.install_artifacts.phase,
        InstallArtifactsPhase::Ready
    );
    assert!(
        settings
            .install_artifacts
            .find_artifact("shortcut.desktop")
            .expect("desktop artifact")
            .state
            .is_enabled()
    );
}

#[test]
fn runtime_and_bridge_handle_per_machine_staged_batch_uac_cancel_and_partial_failure() {
    let initial = sample_per_machine_snapshot(true);
    let backend = Arc::new(MockBackend::new(
        Ok(Some(initial.clone())),
        Ok(ArtifactsApplyResult {
            protocol_version: ARTIFACTS_PROTOCOL_VERSION,
            status: ArtifactsApplyStatus::ElevationCancelled,
            results: Vec::new(),
            snapshot: None,
            message: Some("UAC prompt cancelled by user".to_owned()),
        }),
    ));
    let runtime = Arc::new(InstallArtifactsRuntime::with_backend(
        Arc::clone(&backend) as Arc<dyn InstallArtifactsBackend>,
        None,
    ));
    let bridge = InstallArtifactsSettingsBridge::new(Arc::clone(&runtime));
    let mut settings = SettingsViewState::default();

    assert!(bridge.start_probe());
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);
    assert!(settings.install_artifacts.uses_staged_batch_mode());

    // 1. PerMachine 暂存两项变更，不应立即调用 backend.apply。
    bridge.handle_event(
        &SettingsEvent::InstallArtifactSetEnabled {
            id: "shortcut.desktop".to_owned(),
            enabled: true,
        },
        &mut settings,
    );
    bridge.handle_event(
        &SettingsEvent::InstallArtifactSetEnabled {
            id: "ext.context_menu".to_owned(),
            enabled: false,
        },
        &mut settings,
    );
    assert_eq!(backend.apply_calls.load(Ordering::SeqCst), 0);
    assert_eq!(settings.install_artifacts.pending_count(), 2);

    // 2. 提交批量应用但用户取消 UAC -> 优雅保留全部草稿并切入 ElevationCancelled。
    let ops = settings.install_artifacts.pending_operations_vec();
    bridge.handle_event(
        &SettingsEvent::InstallArtifactApplyBatch { operations: ops },
        &mut settings,
    );
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);
    assert_eq!(
        settings.install_artifacts.phase,
        InstallArtifactsPhase::ElevationCancelled
    );
    assert_eq!(settings.install_artifacts.pending_count(), 2);
    assert_eq!(
        settings.install_artifacts.last_message.as_deref(),
        Some("UAC prompt cancelled by user")
    );

    // 3. 重试批量提交发生部分失败 -> 成功项清除草稿，失败项保留草稿并回写单卡错误。
    let mut partial_snap = initial;
    partial_snap.artifacts[0].state = InstallArtifactStatus::Present;
    backend.set_apply_result(Ok(ArtifactsApplyResult {
        protocol_version: ARTIFACTS_PROTOCOL_VERSION,
        status: ArtifactsApplyStatus::Partial,
        results: vec![
            ArtifactOperationResult {
                id: "shortcut.desktop".to_owned(),
                outcome: ArtifactOperationOutcome::Applied,
                new_state: InstallArtifactStatus::Present,
                error: None,
            },
            ArtifactOperationResult {
                id: "ext.context_menu".to_owned(),
                outcome: ArtifactOperationOutcome::Failed,
                new_state: InstallArtifactStatus::Present,
                error: Some("Access denied updating HKLM key".to_owned()),
            },
        ],
        snapshot: Some(partial_snap),
        message: None,
    }));

    let retry_ops = settings.install_artifacts.pending_operations_vec();
    bridge.handle_event(
        &SettingsEvent::InstallArtifactApplyBatch {
            operations: retry_ops,
        },
        &mut settings,
    );
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);

    assert!(matches!(
        settings.install_artifacts.phase,
        InstallArtifactsPhase::Failed(_)
    ));
    assert_eq!(settings.install_artifacts.pending_count(), 1);
    assert!(
        settings
            .install_artifacts
            .pending_operations
            .contains_key("ext.context_menu")
    );
    assert_eq!(
        settings
            .install_artifacts
            .artifact_errors
            .get("ext.context_menu")
            .map(String::as_str),
        Some("Access denied updating HKLM key")
    );

    // 4. 放弃草稿清空待提交集合。
    bridge.handle_event(&SettingsEvent::InstallArtifactDiscardPending, &mut settings);
    assert_eq!(settings.install_artifacts.pending_count(), 0);
}

#[test]
fn linux_per_machine_readonly_blocks_mutations_and_enter_refresh_debounces() {
    let readonly_snap = sample_per_machine_snapshot(false);
    let backend = Arc::new(MockBackend::new(
        Ok(Some(readonly_snap)),
        Ok(ArtifactsApplyResult {
            protocol_version: ARTIFACTS_PROTOCOL_VERSION,
            status: ArtifactsApplyStatus::Ok,
            results: Vec::new(),
            snapshot: None,
            message: None,
        }),
    ));
    let runtime = Arc::new(InstallArtifactsRuntime::with_backend(
        Arc::clone(&backend) as Arc<dyn InstallArtifactsBackend>,
        None,
    ));
    let bridge = InstallArtifactsSettingsBridge::new(Arc::clone(&runtime));
    let mut settings = SettingsViewState::default();

    assert!(bridge.start_probe());
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);
    assert!(settings.install_artifacts.is_read_only());

    // 只读态严禁触发任何 apply 调用。
    bridge.handle_event(
        &SettingsEvent::InstallArtifactSetEnabled {
            id: "shortcut.desktop".to_owned(),
            enabled: true,
        },
        &mut settings,
    );
    assert_eq!(backend.apply_calls.load(Ordering::SeqCst), 0);

    // 进页防抖刷新：首次切入 Installation 页触发 query，防抖窗口内不重复触发。
    let registry = SettingsRegistry::with_default_modules();
    settings.navigate_to(
        SettingsModuleId::Builtin(BuiltinSettingsModule::Installation),
        None,
    );
    let queries_before = backend.query_calls.load(Ordering::SeqCst);
    assert!(bridge.poll_view_enter_refresh(&mut settings, &registry, 2000));
    assert!(bridge.wait_idle(Duration::from_secs(5)));
    bridge.sync(&mut settings);
    assert_eq!(
        backend.query_calls.load(Ordering::SeqCst),
        queries_before + 1
    );

    // 停留在同一页不再触发刷新。
    assert!(!bridge.poll_view_enter_refresh(&mut settings, &registry, 5000));
}

#[test]
fn protocol_rejects_oversized_payloads_and_invalid_artifact_ids() {
    use unbound_installer_bridge::protocol::{MAX_PROTOCOL_OPERATIONS, MAX_PROTOCOL_PAYLOAD_BYTES};

    let oversized = " ".repeat(MAX_PROTOCOL_PAYLOAD_BYTES + 1);
    assert!(matches!(
        decode_query_response(&oversized),
        Err(ProtocolError::InvalidJson(_))
    ));
    assert!(matches!(
        decode_apply_result(&oversized),
        Err(ProtocolError::InvalidJson(_))
    ));

    for bad_id in ["", "   ", "../evil", "a/b", "a\\b", "bad\nid", "bad\0id"] {
        let query_json = format!(
            r#"{{"protocol_version":1,"artifacts":[{{"id":{}}}]}}"#,
            serde_json::to_string(bad_id).unwrap()
        );
        assert!(
            matches!(
                decode_query_response(&query_json),
                Err(ProtocolError::InvalidJson(_))
            ),
            "bad_id {bad_id:?} must be rejected in query response"
        );

        let plan = ArtifactsApplyPlan::v1(vec![InstallArtifactOperation::new(
            bad_id,
            InstallArtifactAction::Enable,
        )]);
        assert!(
            matches!(encode_apply_plan(&plan), Err(ProtocolError::InvalidJson(_))),
            "bad_id {bad_id:?} must be rejected in apply plan"
        );
    }

    let too_many_ops: Vec<_> = (0..=MAX_PROTOCOL_OPERATIONS)
        .map(|i| {
            InstallArtifactOperation::new(format!("ext.item.{i}"), InstallArtifactAction::Enable)
        })
        .collect();
    let oversized_plan = ArtifactsApplyPlan::v1(too_many_ops);
    assert!(matches!(
        encode_apply_plan(&oversized_plan),
        Err(ProtocolError::InvalidJson(_))
    ));
}

#[test]
fn default_backend_rejects_path_traversal_file_names_and_invalid_plan_ids() {
    let dir = unique_test_dir("path_traversal");
    fs::write(dir.join(".unbound-installer-receipt.json"), "{}").expect("write receipt");

    for bad_name in ["../uninstall", "/bin/sh", "sub/uninstall", "", "a\0b"] {
        let backend = DefaultInstallArtifactsBackend::for_install_dir(&dir)
            .with_maintenance_stub_name(bad_name);
        assert!(
            backend
                .query()
                .expect("traversal stub name must not fail")
                .is_none(),
            "stub name {bad_name:?} must be rejected"
        );

        let backend_receipt =
            DefaultInstallArtifactsBackend::for_install_dir(&dir).with_receipt_file_name(bad_name);
        assert!(
            backend_receipt
                .query()
                .expect("traversal receipt name must not fail")
                .is_none(),
            "receipt name {bad_name:?} must be rejected"
        );
    }

    let backend = DefaultInstallArtifactsBackend::for_install_dir(&dir);
    let bad_plan = ArtifactsApplyPlan::v1(vec![InstallArtifactOperation::new(
        "../escape",
        InstallArtifactAction::Enable,
    )]);
    assert!(matches!(
        backend.apply(&bad_plan),
        Err(InstallArtifactsError::InvalidPlan(_))
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn runtime_wait_idle_recovers_if_custom_backend_panics() {
    struct PanickingBackend;
    impl InstallArtifactsBackend for PanickingBackend {
        fn query(&self) -> Result<Option<ArtifactsQueryResponse>, InstallArtifactsError> {
            panic!("simulated backend panic");
        }
        fn apply(
            &self,
            _plan: &ArtifactsApplyPlan,
        ) -> Result<ArtifactsApplyResult, InstallArtifactsError> {
            panic!("simulated backend panic");
        }
    }

    let runtime = InstallArtifactsRuntime::with_backend(Arc::new(PanickingBackend), None);
    assert!(runtime.start_probe());
    assert!(
        runtime.wait_idle(Duration::from_secs(5)),
        "in_flight_workers must be decremented on worker panic"
    );
    assert!(!runtime.is_busy());
}
