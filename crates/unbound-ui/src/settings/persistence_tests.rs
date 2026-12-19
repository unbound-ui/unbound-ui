//! Layer 2 格式无关原子持久化（`FileSettingsPersistence`）与统一运行时协调器
//! （`SettingsController`）临时目录及内存伪后端单元测试。

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use unbound_settings_core::{
    CURRENT_SCHEMA_VERSION, Migration, MigrationPipeline, Namespace, SettingsStore,
    SubscriptionFilter,
};

use super::controller::{DebounceConfig, PersistenceEvent, SettingsController, WriteUrgency};
use super::persistence::{
    FileSettingsPersistence, InMemorySettingsPersistence, LoadStatus, PersistenceError,
    SettingsFormat, SettingsPersistenceBackend,
};
use crate::app::WakeHandle;

fn unique_temp_dir(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "unbound_ui_settings_layer2_{tag}_{}_{seq}",
        std::process::id()
    ))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SamplePluginConfig {
    enabled: bool,
    endpoint: String,
    optional_note: Option<String>,
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if pred() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    pred()
}

#[test]
fn file_persistence_json_atomic_roundtrip_and_no_temp_leftover() {
    let dir = unique_temp_dir("json_roundtrip");
    let path = dir.join("nested").join("settings.json");
    let _ = fs::remove_dir_all(&dir);

    let persistence = FileSettingsPersistence::new(&path);
    assert_eq!(persistence.format(), SettingsFormat::Json);
    assert_eq!(persistence.path(), path.as_path());

    let pipeline = MigrationPipeline::default();
    let initial = persistence
        .load(&pipeline)
        .expect("missing file should create default");
    assert_eq!(initial.status, LoadStatus::CreatedDefault);
    assert!(initial.backup_paths.is_empty());

    let mut store = initial.store;
    let _ = store
        .set_value("display.ui_scale", json!(1.5))
        .expect("set ui_scale");
    let _ = store
        .set_value("language.locale", json!("zh-CN"))
        .expect("set locale");

    let ns: Namespace<SamplePluginConfig> = Namespace::new("sample_plugin");
    let _ = ns
        .set(
            &mut store,
            &SamplePluginConfig {
                enabled: true,
                endpoint: "http://127.0.0.1:9000".to_owned(),
                optional_note: Some("hello".to_owned()),
            },
        )
        .expect("set namespace");

    let write_report = persistence.save_store(&store).expect("atomic json save");
    assert_eq!(write_report.revision, store.revision());
    assert!(write_report.bytes_written > 0);

    // 确认同目录不存在残留临时文件。
    let parent = path.parent().expect("nested parent");
    let has_leftover_tmp = fs::read_dir(parent)
        .expect("read parent")
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().contains(".tmp."));
    assert!(!has_leftover_tmp);

    let reloaded = persistence.load(&pipeline).expect("reload json");
    assert_eq!(reloaded.status, LoadStatus::Loaded);
    assert_eq!(reloaded.store.builtin().display.ui_scale, 1.5);
    assert_eq!(reloaded.store.builtin().language.locale, "zh-CN");
    assert_eq!(
        ns.get(&reloaded.store).expect("read namespace"),
        SamplePluginConfig {
            enabled: true,
            endpoint: "http://127.0.0.1:9000".to_owned(),
            optional_note: Some("hello".to_owned()),
        }
    );

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(feature = "toml")]
#[test]
fn file_persistence_toml_roundtrip_with_extensions_and_null_stripping() {
    let dir = unique_temp_dir("toml_roundtrip");
    let path = dir.join("settings.toml");
    let _ = fs::remove_dir_all(&dir);

    let persistence = FileSettingsPersistence::new(&path);
    assert_eq!(persistence.format(), SettingsFormat::Toml);

    let mut store = SettingsStore::new();
    let _ = store
        .set_value("display.ui_scale", json!(1.25))
        .expect("set ui_scale");
    let _ = store
        .set_value("language.locale", json!("ja-JP"))
        .expect("set locale");

    // 显式写入包含 None（JSON null）的扩展配置，验证 TOML 编解码自动剥离 null 且无表序错误。
    let ns: Namespace<SamplePluginConfig> = Namespace::new("toml_plugin");
    let _ = ns
        .set(
            &mut store,
            &SamplePluginConfig {
                enabled: true,
                endpoint: "http://127.0.0.1:7777".to_owned(),
                optional_note: None,
            },
        )
        .expect("set extension");

    let report = persistence.save_store(&store).expect("atomic toml save");
    assert!(report.bytes_written > 0);

    let raw_toml = fs::read_to_string(&path).expect("read toml file");
    assert!(raw_toml.contains("schema_version = 1"));

    let reloaded = persistence
        .load(&MigrationPipeline::default())
        .expect("reload toml");
    assert_eq!(reloaded.status, LoadStatus::Loaded);
    assert_eq!(reloaded.store.builtin().display.ui_scale, 1.25);
    assert_eq!(reloaded.store.builtin().language.locale, "ja-JP");
    assert_eq!(
        ns.get(&reloaded.store).expect("read extension"),
        SamplePluginConfig {
            enabled: true,
            endpoint: "http://127.0.0.1:7777".to_owned(),
            optional_note: None,
        }
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_persistence_creates_bak_before_schema_migration() {
    let dir = unique_temp_dir("migration_bak");
    let path = dir.join("settings.json");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");

    let raw_v1 = r#"{
  "schema_version": 1,
  "display": {
    "ui_scale": 1.0
  }
}"#;
    fs::write(&path, raw_v1).expect("write v1 file");

    let mut pipeline = MigrationPipeline::new(2);
    pipeline
        .register(Migration::new(1, 2, "bump ui_scale default", |root| {
            if let Some(display) = root
                .get_mut("display")
                .and_then(serde_json::Value::as_object_mut)
            {
                display.insert("ui_scale".to_owned(), json!(1.25));
            }
            Ok(())
        }))
        .expect("register migration");

    let persistence = FileSettingsPersistence::new(&path);
    let result = persistence.load(&pipeline).expect("load with migration");
    assert_eq!(
        result.status,
        LoadStatus::Migrated {
            from_version: 1,
            to_version: 2,
        }
    );
    assert!(result.store.is_dirty());
    assert_eq!(result.store.schema_version(), 2);
    assert_eq!(result.store.builtin().display.ui_scale, 1.25);

    let bak_path = persistence.migration_backup_path();
    assert!(bak_path.exists());
    assert_eq!(fs::read_to_string(&bak_path).expect("read bak"), raw_v1);
    assert!(result.backup_paths.contains(&bak_path));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_persistence_quarantines_corrupt_json_and_recovers_default() {
    let dir = unique_temp_dir("corrupt_json");
    let path = dir.join("settings.json");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");

    let broken = "{ invalid json !!!";
    fs::write(&path, broken).expect("write broken json");

    let persistence = FileSettingsPersistence::new(&path);
    let result = persistence
        .load(&MigrationPipeline::default())
        .expect("corrupt json should recover");
    let corrupt_path = persistence.corrupt_backup_path();
    assert!(matches!(
        result.status,
        LoadStatus::RecoveredFromCorrupt {
            ref corrupt_backup_path,
            ..
        } if corrupt_backup_path == &corrupt_path
    ));
    assert!(corrupt_path.exists());
    assert_eq!(
        fs::read_to_string(&corrupt_path).expect("read corrupt"),
        broken
    );
    assert!(!path.exists());
    assert_eq!(result.store.schema_version(), CURRENT_SCHEMA_VERSION);

    // 验证类型不匹配导致的反序列化失败同样隔离为 .corrupt 并回退默认。
    let bad_type = r#"{"schema_version": 1, "display": {"ui_scale": "not-a-float"}}"#;
    fs::write(&path, bad_type).expect("write bad type json");
    let result2 = persistence
        .load(&MigrationPipeline::default())
        .expect("bad type should recover");
    assert!(matches!(
        result2.status,
        LoadStatus::RecoveredFromCorrupt { .. }
    ));
    assert_eq!(
        fs::read_to_string(&corrupt_path).expect("read second corrupt"),
        bad_type
    );

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(feature = "toml")]
#[test]
fn file_persistence_quarantines_corrupt_toml_and_recovers_default() {
    let dir = unique_temp_dir("corrupt_toml");
    let path = dir.join("settings.toml");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");

    let broken_toml = "[appearance\n broken =";
    fs::write(&path, broken_toml).expect("write broken toml");

    let persistence = FileSettingsPersistence::new(&path);
    let result = persistence
        .load(&MigrationPipeline::default())
        .expect("corrupt toml should recover");
    let corrupt_path = persistence.corrupt_backup_path();
    assert!(matches!(
        result.status,
        LoadStatus::RecoveredFromCorrupt {
            ref corrupt_backup_path,
            ..
        } if corrupt_backup_path == &corrupt_path
    ));
    assert_eq!(
        fs::read_to_string(&corrupt_path).expect("read corrupt toml"),
        broken_toml
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_persistence_backs_up_unknown_fields_once_and_preserves_losslessly() {
    let dir = unique_temp_dir("unknown_fields");
    let path = dir.join("settings.json");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");

    let raw_with_unknown = r#"{
  "schema_version": 1,
  "future_root_flag": true,
  "appearance": {
    "experimental_glow": "aurora"
  }
}"#;
    fs::write(&path, raw_with_unknown).expect("write unknown fields json");

    let persistence = FileSettingsPersistence::new(&path);
    let pipeline = MigrationPipeline::default();
    let first = persistence.load(&pipeline).expect("first load");
    assert!(first.store.unknown_fields().has_unknown_fields());
    assert!(first.store.unknown_fields().should_warn_first_time());

    let unknown_bak = persistence.unknown_fields_backup_path();
    assert!(unknown_bak.exists());
    assert_eq!(
        fs::read_to_string(&unknown_bak).expect("read unknown bak"),
        raw_with_unknown
    );
    assert!(first.backup_paths.contains(&unknown_bak));

    // 修改已知字段并保存后，未知字段应无损保留；再次加载不应重复生成未知字段备份。
    let mut store = first.store;
    let _ = store
        .set_value("display.ui_scale", json!(1.5))
        .expect("set ui_scale");
    persistence.save_store(&store).expect("save with unknown");

    let second = persistence.load(&pipeline).expect("second load");
    assert!(second.backup_paths.is_empty());
    assert_eq!(second.store.builtin().display.ui_scale, 1.5);
    assert_eq!(
        second.store.unknown_fields().get("future_root_flag"),
        Some(&json!(true))
    );
    assert_eq!(
        second
            .store
            .unknown_fields()
            .get("appearance.experimental_glow"),
        Some(&json!("aurora"))
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_persistence_rejects_future_schema_version_and_protects_disk() {
    let dir = unique_temp_dir("future_version");
    let path = dir.join("settings.json");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");

    let future_raw = r#"{
  "schema_version": 99,
  "display": {
    "ui_scale": 2.0
  }
}"#;
    fs::write(&path, future_raw).expect("write future version json");

    let persistence = FileSettingsPersistence::new(&path);
    let load_err = persistence
        .load(&MigrationPipeline::default())
        .expect_err("future schema version must fail load");
    assert!(matches!(
        load_err,
        PersistenceError::FutureSchemaVersion {
            found: 99,
            current: CURRENT_SCHEMA_VERSION,
        }
    ));
    assert!(persistence.is_write_protected());

    let save_err = persistence
        .save_store(&SettingsStore::new())
        .expect_err("write protected persistence must refuse save");
    assert!(matches!(
        save_err,
        PersistenceError::FutureSchemaVersion {
            found: 99,
            current: CURRENT_SCHEMA_VERSION,
        }
    ));

    // 即使新建未曾 load 的实例直接 save，也必须检测磁盘高版本并拒绝覆盖。
    let fresh = FileSettingsPersistence::new(&path);
    let direct_save_err = fresh
        .save_store(&SettingsStore::new())
        .expect_err("fresh persistence must also refuse overwriting future version");
    assert!(matches!(
        direct_save_err,
        PersistenceError::FutureSchemaVersion {
            found: 99,
            current: CURRENT_SCHEMA_VERSION,
        }
    ));
    assert_eq!(
        fs::read_to_string(&path).expect("disk untouched"),
        future_raw
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn controller_dual_tier_debounce_coalesces_continuous_and_flushes_discrete_faster() {
    let backend = Arc::new(InMemorySettingsPersistence::new());
    let config = DebounceConfig::from_millis(25, 160);
    let mut controller = SettingsController::with_config(
        SettingsStore::new(),
        Arc::clone(&backend) as Arc<dyn SettingsPersistenceBackend>,
        config,
    );

    // 模拟滑块连续拖动：高频发送 8 次 Continuous 变更，应在长防抖窗口内合并为单次写盘。
    for step in 1..=8 {
        let scale = 1.0 + f64::from(step) * 0.05;
        let _ = controller
            .set_value("display.ui_scale", json!(scale), WriteUrgency::Continuous)
            .expect("continuous update");
        thread::sleep(Duration::from_millis(10));
    }

    // 刚结束拖动时应尚未写盘（处于 160ms 长防抖窗口内）。
    assert_eq!(backend.write_count(), 0);
    assert!(controller.has_pending_write());

    // 等待长防抖窗口到期，确认仅合并为 1 次写盘且落盘值为最终拖动值。
    assert!(wait_until(Duration::from_secs(2), || {
        backend.write_count() == 1
    }));
    assert_eq!(backend.write_count(), 1);
    let latest = backend.latest_snapshot().expect("latest snapshot");
    assert_eq!(latest.revision, controller.store().revision());

    // 再触发一次 Discrete 离散变更，应在短防抖窗口（25ms）后快速落盘。
    let discrete_start = Instant::now();
    let _ = controller
        .set_value("language.locale", json!("en-US"), WriteUrgency::Discrete)
        .expect("discrete update");
    assert!(wait_until(Duration::from_secs(2), || {
        backend.write_count() == 2
    }));
    assert!(discrete_start.elapsed() < Duration::from_secs(1));
    assert_eq!(
        controller.last_saved_revision(),
        controller.store().revision()
    );
}

#[test]
fn controller_coordinates_subscriptions_wake_handle_and_future_version_rejection() {
    let backend = Arc::new(InMemorySettingsPersistence::new());
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_counter = Arc::clone(&wake_count);
    let wake = WakeHandle::new();
    wake.set(Arc::new(move || {
        wake_counter.fetch_add(1, Ordering::SeqCst);
    }));

    let mut controller = SettingsController::with_config(
        SettingsStore::new(),
        Arc::clone(&backend) as Arc<dyn SettingsPersistenceBackend>,
        DebounceConfig::from_millis(20, 120),
    )
    .with_wake_handle(wake);

    let sub_hits = Arc::new(AtomicUsize::new(0));
    let sub_hits_clone = Arc::clone(&sub_hits);
    let sub_id = controller.on_change(
        SubscriptionFilter::Key("display.ui_scale".to_owned()),
        move |patch| {
            if patch.changes.iter().any(|c| c.key == "display.ui_scale") {
                sub_hits_clone.fetch_add(1, Ordering::SeqCst);
            }
        },
    );

    let patch = controller
        .set_value("display.ui_scale", json!(1.75), WriteUrgency::Immediate)
        .expect("set ui_scale");
    assert_eq!(patch.revision, 1);
    assert_eq!(sub_hits.load(Ordering::SeqCst), 1);

    controller.flush().expect("flush immediate write");
    assert_eq!(controller.last_saved_revision(), 1);
    assert!(wake_count.load(Ordering::SeqCst) >= 1);

    let events = controller.poll_persistence_events();
    assert!(matches!(
        events.as_slice(),
        [PersistenceEvent::Saved { revision: 1, .. }]
    ));

    // 取消订阅后不应再触发回调。
    assert!(controller.unsubscribe(sub_id));

    // 模拟高版本拒写保护，验证控制器透传 WriteRejectedFutureVersion 并再次唤醒主循环。
    let wakes_before = wake_count.load(Ordering::SeqCst);
    backend.set_future_version_guard(Some((9, 1)));
    let _ = controller
        .set_value("display.ui_scale", json!(2.0), WriteUrgency::Immediate)
        .expect("update in memory");
    assert_eq!(sub_hits.load(Ordering::SeqCst), 1);

    controller.flush().expect("flush rejected write");
    assert!(controller.is_write_protected());
    assert!(controller.last_error().is_some());
    assert!(wake_count.load(Ordering::SeqCst) > wakes_before);

    let reject_events = controller.poll_persistence_events();
    assert!(matches!(
        reject_events.as_slice(),
        [PersistenceEvent::WriteRejectedFutureVersion {
            revision: 2,
            found: 9,
            current: 1,
        }]
    ));
}

#[test]
fn controller_load_from_file_migrates_and_flushes_on_drop() {
    let dir = unique_temp_dir("controller_drop_flush");
    let path = dir.join("settings.json");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");

    let raw_v1 = r#"{
  "schema_version": 1,
  "display": {
    "ui_scale": 1.0
  }
}"#;
    fs::write(&path, raw_v1).expect("write v1");

    let mut pipeline = MigrationPipeline::new(2);
    pipeline
        .register(Migration::new(1, 2, "upgrade scale", |root| {
            if let Some(display) = root
                .get_mut("display")
                .and_then(serde_json::Value::as_object_mut)
            {
                display.insert("ui_scale".to_owned(), json!(1.5));
            }
            Ok(())
        }))
        .expect("register v1->v2");

    let persistence = FileSettingsPersistence::new(&path);
    let bak_path = persistence.migration_backup_path();
    {
        let (controller, load_result) = SettingsController::load_from_file(
            persistence,
            &pipeline,
            DebounceConfig::from_millis(500, 1000),
        )
        .expect("load_from_file");
        assert_eq!(
            load_result.status,
            LoadStatus::Migrated {
                from_version: 1,
                to_version: 2,
            }
        );
        assert!(bak_path.exists());
        assert_eq!(controller.store().schema_version(), 2);
        // 即使防抖窗口长达 500ms，Drop 时也必须自动冲刷落盘。
    }

    let persisted_raw = fs::read_to_string(&path).expect("read flushed file");
    let parsed: serde_json::Value = serde_json::from_str(&persisted_raw).expect("parse flushed");
    assert_eq!(parsed.get("schema_version"), Some(&json!(2)));
    assert_eq!(
        parsed.get("display").and_then(|d| d.get("ui_scale")),
        Some(&json!(1.5))
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn in_memory_persistence_roundtrips_and_enforces_future_version_guard() {
    let backend = InMemorySettingsPersistence::new();
    let pipeline = MigrationPipeline::default();
    let initial = backend.load(&pipeline).expect("initial load");
    assert_eq!(initial.status, LoadStatus::CreatedDefault);

    let mut store = initial.store;
    let _ = store
        .set_value("language.locale", json!("zh-TW"))
        .expect("set locale");
    let snapshot = super::persistence::SettingsSnapshot::from_store(&store).expect("snapshot");
    let report = backend.save_snapshot(&snapshot).expect("in-memory save");
    assert_eq!(report.revision, store.revision());
    assert!(report.bytes_written > 0);

    let reloaded = backend.load(&pipeline).expect("reload in-memory");
    assert_eq!(reloaded.status, LoadStatus::Loaded);
    assert_eq!(reloaded.store.builtin().language.locale, "zh-TW");

    backend.set_future_version_guard(Some((CURRENT_SCHEMA_VERSION + 1, CURRENT_SCHEMA_VERSION)));
    assert!(backend.is_write_protected());
    let err = backend
        .save_snapshot(&snapshot)
        .expect_err("future schema version must reject writes");
    assert!(matches!(
        err,
        PersistenceError::FutureSchemaVersion { .. }
    ));
}

