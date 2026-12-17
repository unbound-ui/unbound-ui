//! `unbound-ui` 门面层 `SettingsController` 软重启落盘、回调契约与启动基线回归集成测试。
//!
//! 验证：
//! 1. `SettingsController::load_from_file` 与 `SettingsController::new` 在初始加载非默认 `SoftRestart`
//!    配置后自动锚定启动基线，绝不误触发 `requires_soft_restart()`；
//! 2. 收到 `SettingsEvent::SoftRestartRequested`（含经 `decode_and_handle_action` 解码）时，
//!    `SettingsController` 先同步执行 `flush()` 将防抖队列中的脏数据落盘，再触发可选的
//!    `on_soft_restart` 回调，并继续向调用方透传该事件；
//! 3. `SettingsEvent::SoftRestartRevertRequested` 精确回退至非默认启动基线（而非出厂默认值），
//!    并将回退后的快照调度落盘。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use unbound_app::AppContext;
use unbound_math::Vec2;
use unbound_settings::ControlSpec;
use unbound_ui::settings::{
    DebounceConfig, FileSettingsPersistence, InMemorySettingsPersistence, MigrationPipeline,
    SETTINGS_SOFT_RESTART_NOW_KEY, SettingDefinition, SettingEffectLevel, SettingValueType,
    SettingsController, SettingsEvent, SettingsPersistenceBackend, SettingsStore, WriteUrgency,
};

fn unique_temp_dir(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "unbound_ui_soft_restart_facade_{tag}_{}_{seq}",
        std::process::id()
    ))
}

fn worker_threads_def() -> SettingDefinition {
    SettingDefinition::new(
        "demo.worker_threads",
        "demo",
        SettingValueType::Int,
        json!(4),
        unbound_ui::unbound_settings_core::LocalizedText::new("Worker threads"),
        ControlSpec::Slider {
            min: 1.0,
            max: 16.0,
            step: 1.0,
            unit: Some("threads".to_owned()),
        },
    )
    .with_effect_level(SettingEffectLevel::SoftRestart)
}

#[test]
fn initial_load_anchors_non_default_soft_restart_baseline_without_banner() {
    let dir = unique_temp_dir("boot_baseline");
    let path = dir.join("settings.json");
    let _ = fs::remove_dir_all(&dir);

    // 预先落盘一份包含非默认 SoftRestart 项（storage.data_root_mode = "portable"）的配置文件。
    let persistence = FileSettingsPersistence::new(&path);
    let mut seed_store = SettingsStore::new();
    let _ = seed_store
        .set_value("storage.data_root_mode", json!("portable"))
        .expect("set portable data_root_mode");
    assert!(seed_store.requires_soft_restart());
    let _ = persistence
        .save_store(&seed_store)
        .expect("save seed settings file");

    // 1. 通过 load_from_file 启动加载后，必须自动锚定启动基线且不触发虚假重启横幅。
    let (controller, _load_result) = SettingsController::load_from_file(
        FileSettingsPersistence::new(&path),
        &MigrationPipeline::default(),
        DebounceConfig::from_millis(500, 1000),
    )
    .expect("load_from_file");
    assert_eq!(
        controller.store().get_value("storage.data_root_mode"),
        Some(json!("portable"))
    );
    assert!(
        !controller.store().requires_soft_restart(),
        "initial load_from_file must anchor boot baseline without triggering soft-restart banner"
    );
    assert!(controller.store().pending_soft_restart_changes().is_empty());

    // 2. 通过 SettingsController::new 构造同样应自动锚定非默认启动基线。
    let mut mem_store = SettingsStore::new();
    mem_store.register_definition(worker_threads_def());
    let _ = mem_store
        .set_value("demo.worker_threads", json!(8))
        .expect("seed non-default worker_threads");
    let mem_controller =
        SettingsController::new(mem_store, Arc::new(InMemorySettingsPersistence::new()));
    assert_eq!(
        mem_controller.store().get_value("demo.worker_threads"),
        Some(json!(8))
    );
    assert!(
        !mem_controller.store().requires_soft_restart(),
        "SettingsController::new must anchor boot baseline"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn soft_restart_requested_flushes_debounced_writes_before_handler_and_preserves_passthrough() {
    let backend = Arc::new(InMemorySettingsPersistence::new());
    #[derive(Clone, Debug)]
    struct CallbackSnapshot {
        writes: usize,
        persisted_mode: Option<serde_json::Value>,
    }

    let observed_in_callback: Arc<Mutex<Option<CallbackSnapshot>>> = Arc::new(Mutex::new(None));
    let call_count = Arc::new(AtomicUsize::new(0));

    let backend_for_cb = Arc::clone(&backend);
    let observed_for_cb = Arc::clone(&observed_in_callback);
    let count_for_cb = Arc::clone(&call_count);

    // 设定超长防抖窗口，确保在未调用 flush() 前变更停留在防抖队列中尚未写入后端。
    let mut controller = SettingsController::with_config(
        SettingsStore::new(),
        Arc::clone(&backend) as Arc<dyn SettingsPersistenceBackend>,
        DebounceConfig::from_millis(5_000, 10_000),
    )
    .with_soft_restart_handler(move || {
        count_for_cb.fetch_add(1, Ordering::SeqCst);
        let writes = backend_for_cb.write_count();
        let persisted_mode = backend_for_cb.latest_snapshot().and_then(|snap| {
            snap.document
                .get("storage")
                .and_then(|s| s.get("data_root_mode"))
                .cloned()
        });
        if let Ok(mut slot) = observed_for_cb.lock() {
            *slot = Some(CallbackSnapshot {
                writes,
                persisted_mode,
            });
        }
    });

    // 修改 SoftRestart 项并以 Continuous 长防抖入队。
    controller.handle_settings_event(
        &SettingsEvent::DeclarativeValueChanged {
            key: "storage.data_root_mode".to_owned(),
            value: json!("portable"),
        },
        WriteUrgency::Continuous,
    );
    assert!(controller.store().requires_soft_restart());
    assert!(controller.has_pending_write());
    assert_eq!(
        backend.write_count(),
        0,
        "debounced write should still be pending before SoftRestartRequested"
    );

    // 模拟点击 Restart now：经 decode_and_handle_action 解码与分发。
    let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    let decoded =
        controller.decode_and_handle_action(SETTINGS_SOFT_RESTART_NOW_KEY, &mut ctx, true, None);
    assert_eq!(
        decoded,
        Some(SettingsEvent::SoftRestartRequested),
        "SoftRestartRequested must still be passed through to caller"
    );
    assert_eq!(call_count.load(Ordering::SeqCst), 1);
    assert!(
        !controller.has_pending_write(),
        "flush() must drain pending writes during SoftRestartRequested"
    );

    let snapshot_seen = observed_in_callback
        .lock()
        .expect("lock observed")
        .clone()
        .expect("on_soft_restart callback must have executed");
    assert!(
        snapshot_seen.writes >= 1,
        "persistence backend must already have flushed writes before callback ran"
    );
    assert_eq!(
        snapshot_seen.persisted_mode,
        Some(json!("portable")),
        "flushed snapshot visible inside callback must contain the latest SoftRestart value"
    );

    // 解绑回调后再次触发不应再递增调用次数。
    controller.set_soft_restart_handler(None);
    controller.handle_settings_event(&SettingsEvent::SoftRestartRequested, WriteUrgency::Discrete);
    assert_eq!(call_count.load(Ordering::SeqCst), 1);
}

#[test]
fn soft_restart_revert_restores_non_default_boot_baseline_and_persists() {
    let backend = Arc::new(InMemorySettingsPersistence::new());

    let mut store = SettingsStore::new();
    store.register_definition(worker_threads_def());
    let _ = store
        .set_value("demo.worker_threads", json!(8))
        .expect("seed worker_threads=8");
    let _ = store
        .set_value("storage.data_root_mode", json!("portable"))
        .expect("seed data_root_mode=portable");

    let mut controller = SettingsController::with_config(
        store,
        Arc::clone(&backend) as Arc<dyn SettingsPersistenceBackend>,
        DebounceConfig::from_millis(20, 40),
    );
    assert!(!controller.store().requires_soft_restart());

    // 运行期修改两个 SoftRestart 项至新值。
    controller.handle_settings_event(
        &SettingsEvent::DeclarativeValueChanged {
            key: "demo.worker_threads".to_owned(),
            value: json!(12),
        },
        WriteUrgency::Discrete,
    );
    controller.handle_settings_event(
        &SettingsEvent::DeclarativeValueChanged {
            key: "storage.data_root_mode".to_owned(),
            value: json!("custom"),
        },
        WriteUrgency::Discrete,
    );
    assert!(controller.store().requires_soft_restart());
    assert_eq!(controller.store().pending_soft_restart_changes().len(), 2);

    // 触发 SoftRestartRevertRequested：必须精确回退到启动基线（8 / "portable"），而非出厂默认值（4 / "standard"）。
    controller.handle_settings_event(
        &SettingsEvent::SoftRestartRevertRequested,
        WriteUrgency::Discrete,
    );
    assert!(!controller.store().requires_soft_restart());
    assert!(controller.store().pending_soft_restart_changes().is_empty());
    assert_eq!(
        controller.store().get_value("demo.worker_threads"),
        Some(json!(8))
    );
    assert_eq!(
        controller.store().get_value("storage.data_root_mode"),
        Some(json!("portable"))
    );

    // 冲刷并校验落盘快照与基线完全一致。
    controller.flush().expect("flush reverted values");
    let latest = backend
        .latest_snapshot()
        .expect("reverted snapshot persisted");
    assert_eq!(
        latest
            .document
            .get("storage")
            .and_then(|s| s.get("data_root_mode")),
        Some(&json!("portable"))
    );
    assert_eq!(
        latest
            .document
            .get("extensions")
            .and_then(|e| e.get("demo"))
            .and_then(|d| d.get("worker_threads")),
        Some(&json!(8))
    );
}
