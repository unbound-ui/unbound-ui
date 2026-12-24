//! lang-allow: 纯内存单元测试（含中文拼音、六套双拼与多语种检索测试用例）

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    BuiltinModuleId, ControlSpec, ExportOptions, ExportRedactionMode, ImportSecretPolicy,
    ImportStrategy, LocalizedText, MatchKind, Migration, MigrationError, MigrationPipeline,
    Namespace, PendingSoftRestartChange, PinyinMatcher, PinyinSearchConfig, REDACTION_SENTINEL,
    ResetLevel, ResetScope, SettingDefinition, SettingEffectLevel, SettingSurface,
    SettingValueType, SettingsStore, ShuangpinScheme, StoreError, SubscriptionFilter,
    ValidationError, ValueConstraint,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct DemoPluginConfig {
    auto_sync: bool,
    retry_limit: i64,
    api_secret: String,
}

// ============================================================================
// 场景 1：Schema 类型与范围校验 / 钳制 / SoftRestart / SettingSurface / i18n
// ============================================================================

#[test]
fn schema_validation_clamps_ranges_and_rejects_invalid_types() {
    let mut store = SettingsStore::new();

    // 浮点数越界自动钳制（display.ui_scale: 1.0..=3.5）
    let patch = store
        .set_value("display.ui_scale", json!(9.5))
        .expect("clamped float should succeed");
    assert_eq!(patch.changes.len(), 1);
    assert!(patch.changes[0].clamped);
    assert_eq!(patch.changes[0].current, json!(3.5));
    assert!((store.builtin().display.ui_scale - 3.5).abs() < 1e-6);

    // 整数越界自动钳制（workspace.max_recent_tabs: 5..=200）
    let patch_int = store
        .set_value("workspace.max_recent_tabs", json!(1))
        .expect("clamped int should succeed");
    assert!(patch_int.changes[0].clamped);
    assert_eq!(store.builtin().workspace.max_recent_tabs, 5);

    // 类型不匹配必须报错
    let err = store
        .set_value("display.ui_scale", json!("not_a_number"))
        .expect_err("type mismatch must fail");
    assert!(matches!(
        err,
        StoreError::Validation(ValidationError::TypeMismatch { .. })
    ));

    // 枚举白名单外的值必须报错
    let enum_err = store
        .set_value("updates.channel", json!("canary_invalid"))
        .expect_err("unknown enum value must fail");
    assert!(matches!(
        enum_err,
        StoreError::Validation(ValidationError::InvalidEnumValue { .. })
    ));

    // 非钳制范围越界必须报错
    store.register_definition(
        SettingDefinition::new(
            "custom.strict_port",
            "custom",
            SettingValueType::Int,
            json!(8080),
            LocalizedText::new("Strict Port"),
            ControlSpec::NumberInput {
                min: 1024.0,
                max: 65535.0,
                step: 1.0,
                unit: None,
            },
        )
        .with_constraint(ValueConstraint::IntRange {
            min: 1024,
            max: 65535,
            clamp: false,
        }),
    );
    let strict_err = store
        .set_value("custom.strict_port", json!(80))
        .expect_err("non-clamping out-of-range must fail");
    assert!(matches!(
        strict_err,
        StoreError::Validation(ValidationError::OutOfRange { .. })
    ));

    // 字符串非空规则
    let empty_locale = store
        .set_value("language.locale", json!("   "))
        .expect_err("blank locale must fail");
    assert!(matches!(
        empty_locale,
        StoreError::Validation(ValidationError::StringRuleViolation { .. })
    ));
}

#[test]
fn soft_restart_surface_and_localized_text_work_as_declared() {
    let mut store = SettingsStore::new();
    assert!(!store.requires_soft_restart());

    // 修改 SoftRestart 项会触发挂起软重启状态
    let patch = store
        .set_value("storage.data_root_mode", json!("portable"))
        .expect("valid data_root_mode");
    assert!(patch.requires_soft_restart);
    assert!(store.requires_soft_restart());
    assert!(
        store
            .pending_soft_restart_keys()
            .contains("storage.data_root_mode")
    );
    store.clear_pending_soft_restart();
    assert!(!store.requires_soft_restart());

    // ExternalPopup 表面与多语种文本解析
    let popup_label = LocalizedText::new("Quick Viewer")
        .with_translation("zh-CN", "快速查看器")
        .with_translation("ja-JP", "クイックビューア");
    assert_eq!(popup_label.resolve_tag("zh-CN"), "快速查看器");
    assert_eq!(popup_label.resolve_tag("zh_Hans_CN"), "快速查看器");
    assert_eq!(popup_label.resolve_tag("ja-jp"), "クイックビューア");
    assert_eq!(popup_label.resolve_tag("de-DE"), "Quick Viewer");

    let popup_def = SettingDefinition::new(
        "viewer.fit_mode",
        "viewer",
        SettingValueType::String,
        json!("contain"),
        LocalizedText::new("Fit Mode").with_translation("zh-CN", "适应模式"),
        ControlSpec::TextInput { placeholder: None },
    )
    .with_surface(SettingSurface::external_popup("viewer_popup", popup_label))
    .with_effect_level(SettingEffectLevel::HotApply);

    store.register_definition(popup_def);
    let stored = store.schema().get("viewer.fit_mode").expect("registered");
    assert!(matches!(
        stored.surface,
        SettingSurface::ExternalPopup { ref surface_id, .. } if surface_id == "viewer_popup"
    ));
}

// ============================================================================
// 场景 2：SettingsStore 15 模块 + Namespace<T> + dirty/revision + 订阅总线
// ============================================================================

#[test]
fn store_builtin_modules_namespace_revision_and_subscriptions() {
    // 校验 15 个内置模块完整且 ID 双向映射一致
    assert_eq!(BuiltinModuleId::ALL.len(), 15);
    for module in BuiltinModuleId::ALL {
        assert_eq!(BuiltinModuleId::from_id(module.id()), Some(module));
    }
    assert!(BuiltinModuleId::Mcp.is_conditional());
    assert!(BuiltinModuleId::Shortcuts.is_conditional());
    assert!(BuiltinModuleId::Diagnostics.is_conditional());
    assert!(BuiltinModuleId::SystemAndPermissions.is_conditional());
    assert!(BuiltinModuleId::Installation.is_conditional());
    assert!(!BuiltinModuleId::Workspace.is_conditional());
    assert!(!BuiltinModuleId::InputAndSearch.is_conditional());
    assert!(!BuiltinModuleId::Storage.is_conditional());

    let mut store = SettingsStore::new();
    assert_eq!(store.revision(), 0);
    assert!(!store.is_dirty());

    let all_hits = Arc::new(Mutex::new(Vec::<u64>::new()));
    let key_hits = Arc::new(Mutex::new(Vec::<String>::new()));
    let domain_hits = Arc::new(Mutex::new(Vec::<String>::new()));

    let all_hits_c = Arc::clone(&all_hits);
    let sub_all = store.on_change(SubscriptionFilter::All, move |patch| {
        all_hits_c.lock().expect("lock").push(patch.revision);
    });

    let key_hits_c = Arc::clone(&key_hits);
    let _sub_key = store.on_change(
        SubscriptionFilter::Key("display.ui_scale".to_owned()),
        move |patch| {
            key_hits_c
                .lock()
                .expect("lock")
                .extend(patch.changes.iter().map(|c| c.key.clone()));
        },
    );

    let domain_hits_c = Arc::clone(&domain_hits);
    let _sub_domain = store.on_change(
        SubscriptionFilter::Domain("demo_plugin".to_owned()),
        move |patch| {
            domain_hits_c
                .lock()
                .expect("lock")
                .extend(patch.changes.iter().map(|c| c.key.clone()));
        },
    );

    // 写入与默认值相同的无变化操作不得递增 revision 或置 dirty
    let noop = store
        .set_value("display.ui_scale", json!(1.0))
        .expect("noop write");
    assert!(noop.is_empty());
    assert_eq!(store.revision(), 0);
    assert!(!store.is_dirty());

    // 真实修改内置项
    let p1 = store
        .set_value("display.ui_scale", json!(1.5))
        .expect("update ui_scale");
    assert_eq!(p1.revision, 1);
    assert_eq!(store.revision(), 1);
    assert!(store.is_dirty());
    assert!(store.take_dirty());
    assert!(!store.is_dirty());

    // 类型化 Namespace<T> 读写
    let ns = Namespace::<DemoPluginConfig>::new("demo_plugin");
    assert_eq!(
        ns.get(&store).expect("default"),
        DemoPluginConfig::default()
    );
    let p2 = ns
        .update(&mut store, |cfg| {
            cfg.auto_sync = true;
            cfg.retry_limit = 5;
        })
        .expect("update namespace");
    assert_eq!(p2.revision, 2);
    assert_eq!(ns.get(&store).expect("read back").retry_limit, 5);

    // 取消 sub_all 订阅后再修改
    assert!(store.unsubscribe(sub_all));
    let p3 = store.update_builtin(BuiltinModuleId::Workspace, |data| {
        data.workspace.vertical_tabs = true;
    });
    assert_eq!(p3.revision, 3);
    assert!(store.builtin().workspace.vertical_tabs);

    assert_eq!(*all_hits.lock().expect("lock"), vec![1, 2]);
    assert_eq!(
        *key_hits.lock().expect("lock"),
        vec!["display.ui_scale".to_owned()]
    );
    let d_hits = domain_hits.lock().expect("lock").clone();
    assert!(d_hits.contains(&"demo_plugin.auto_sync".to_owned()));
    assert!(d_hits.contains(&"demo_plugin.retry_limit".to_owned()));
}

// ============================================================================
// 场景 3：顶层 schema_version 有序迁移管线 + FutureSchemaVersion 拒写保护
// ============================================================================

#[test]
fn migration_pipeline_upgrades_sequentially_and_rejects_future_version() {
    let mut pipeline = MigrationPipeline::new(3);
    pipeline
        .register(Migration::new(
            1,
            2,
            "rename legacy_theme to appearance.theme",
            |root| {
                if let Some(legacy) = root.remove("legacy_theme") {
                    let appearance = root
                        .entry("appearance".to_owned())
                        .or_insert_with(|| json!({}));
                    if let Some(obj) = appearance.as_object_mut() {
                        obj.insert("theme".to_owned(), legacy);
                    }
                }
                Ok(())
            },
        ))
        .expect("register v1->v2");
    pipeline
        .register(Migration::new(
            2,
            3,
            "promote default max_recent_tabs",
            |root| {
                let ws = root
                    .entry("workspace".to_owned())
                    .or_insert_with(|| json!({}));
                if let Some(obj) = ws.as_object_mut() {
                    obj.entry("max_recent_tabs".to_owned())
                        .or_insert_with(|| json!(50));
                }
                Ok(())
            },
        ))
        .expect("register v2->v3");

    // 1. v1 -> v2 -> v3 顺序升级
    let v1_doc = json!({
        "schema_version": 1,
        "legacy_theme": "dark"
    });
    let outcome = SettingsStore::from_json_value_with_migrations(v1_doc, &pipeline)
        .expect("v1->v3 migration should succeed");
    assert_eq!(outcome.migration_report.initial_version, 1);
    assert_eq!(outcome.migration_report.final_version, 3);
    assert_eq!(outcome.migration_report.applied_steps.len(), 2);
    assert!(outcome.store.is_dirty());
    assert_eq!(outcome.store.schema_version(), 3);
    assert_eq!(
        outcome.store.get_value("appearance.theme"),
        Some(json!("dark"))
    );
    assert_eq!(outcome.store.builtin().workspace.max_recent_tabs, 50);

    // 2. 高版本拒写保护（磁盘版本 99 > 当前 3）
    let future_doc = json!({
        "schema_version": 99,
        "appearance": { "theme": "dark" }
    });
    let err = SettingsStore::from_json_value_with_migrations(future_doc, &pipeline)
        .expect_err("future schema version must be rejected");
    assert_eq!(
        err,
        StoreError::Migration(MigrationError::FutureSchemaVersion {
            found: 99,
            current: 3,
        })
    );

    // 3. 非法迁移注册校验（逆序 / 重复）
    let dup = pipeline.register(Migration::new(1, 2, "dup", |_| Ok(())));
    assert!(matches!(
        dup,
        Err(MigrationError::InvalidMigrationRegistration { .. })
    ));
    let invalid_dir = pipeline.register(Migration::new(3, 2, "downgrade", |_| Ok(())));
    assert!(matches!(
        invalid_dir,
        Err(MigrationError::InvalidMigrationRegistration { .. })
    ));
}

// ============================================================================
// 场景 4：未知字段扫描、首次告警信号与无损保真回写
// ============================================================================

#[test]
fn unknown_fields_trigger_first_warning_and_roundtrip_losslessly() {
    let pipeline = MigrationPipeline::default();
    let incoming = json!({
        "schema_version": 1,
        "appearance": {
            "theme": "light",
            "future_hologram_intensity": 0.85
        },
        "experimental_top_flag": {
            "enabled": true,
            "tags": ["alpha", "beta"]
        },
        "extensions": {
            "user_plugin": { "custom_key": 42 }
        },
        "mcp": {
            "custom_tiers": { "analytics": true }
        }
    });

    let mut outcome = SettingsStore::from_json_value_with_migrations(incoming, &pipeline)
        .expect("load with unknown fields");
    let store = &mut outcome.store;

    // 检测到两个未知字段，但不把动态 map（extensions / mcp.custom_tiers）误判为未知字段
    assert!(store.unknown_fields().has_unknown_fields());
    assert_eq!(store.unknown_fields().len(), 2);
    assert!(store.unknown_fields().should_warn_first_time());
    assert_eq!(
        store
            .unknown_fields()
            .get("appearance.future_hologram_intensity"),
        Some(&json!(0.85))
    );
    assert_eq!(
        store.unknown_fields().get("experimental_top_flag"),
        Some(&json!({ "enabled": true, "tags": ["alpha", "beta"] }))
    );

    // 确认首次告警后不再重复弹窗
    store.unknown_fields_mut().acknowledge_warning();
    assert!(!store.unknown_fields().should_warn_first_time());

    // 修改已知字段并重新序列化：未知字段必须无损保留
    store
        .set_value("appearance.animations_enabled", json!(false))
        .expect("modify known setting");
    let serialized = store.to_json_value().expect("serialize");
    assert_eq!(
        serialized["appearance"]["future_hologram_intensity"],
        json!(0.85)
    );
    assert_eq!(
        serialized["experimental_top_flag"]["tags"],
        json!(["alpha", "beta"])
    );
    assert_eq!(serialized["appearance"]["animations_enabled"], json!(false));
    assert_eq!(
        serialized["extensions"]["user_plugin"]["custom_key"],
        json!(42)
    );
}

// ============================================================================
// 场景 5：三档 ResetRegistry（单项 / 按域 / 全量）+ 死配置键守卫 DeadKeyGuard
// ============================================================================

#[test]
fn three_tier_reset_and_dead_key_guard() {
    let mut store = SettingsStore::new();

    // 默认出厂注册表必须 100% 通过死配置键守卫
    let clean_report = store.audit_dead_keys();
    assert!(
        clean_report.is_clean(),
        "expected clean dead-key audit: {clean_report:?}"
    );

    // 注册两个自定义设置项（一个支持三档重置，一个 Excluded 永不自动重置）
    store.register_definition(SettingDefinition::new(
        "demo_plugin.auto_sync",
        "demo_plugin",
        SettingValueType::Bool,
        json!(false),
        LocalizedText::new("Auto Sync"),
        ControlSpec::Toggle,
    ));
    store.register_definition(
        SettingDefinition::new(
            "demo_plugin.onboarding_done",
            "demo_plugin",
            SettingValueType::Bool,
            json!(false),
            LocalizedText::new("Onboarding Done"),
            ControlSpec::Toggle,
        )
        .with_reset_scope(ResetScope::Excluded),
    );

    // 修改跨多个域的设置
    store
        .set_value("display.ui_scale", json!(2.0))
        .expect("set ui_scale");
    store
        .set_value("display.font_scale", json!(1.5))
        .expect("set font_scale");
    store
        .set_value("workspace.vertical_tabs", json!(true))
        .expect("set vertical_tabs");
    store
        .set_value("demo_plugin.auto_sync", json!(true))
        .expect("set auto_sync");
    store
        .set_value("demo_plugin.onboarding_done", json!(true))
        .expect("set onboarding_done");

    assert!(store.is_modified_from_default("display.ui_scale"));
    assert!(
        store
            .modified_keys()
            .contains(&"display.ui_scale".to_owned())
    );

    // 1. 单项重置：仅重置 display.ui_scale，保留 display.font_scale
    let (item_outcome, _) = store
        .reset(&ResetLevel::Item {
            key: "display.ui_scale".to_owned(),
        })
        .expect("item reset");
    assert_eq!(item_outcome.reset_keys, vec!["display.ui_scale".to_owned()]);
    assert!(!store.is_modified_from_default("display.ui_scale"));
    assert!(store.is_modified_from_default("display.font_scale"));

    // 2. 按域重置：重置 display 域剩余项，不影响 workspace 域
    let (domain_outcome, _) = store
        .reset(&ResetLevel::Domain {
            domain: "display".to_owned(),
        })
        .expect("domain reset");
    assert_eq!(
        domain_outcome.reset_keys,
        vec!["display.font_scale".to_owned()]
    );
    assert!(!store.is_modified_from_default("display.font_scale"));
    assert!(store.is_modified_from_default("workspace.vertical_tabs"));

    // 3. 全量重置：重置 workspace 与 demo_plugin.auto_sync，但跳过 ResetScope::Excluded 项
    let (all_outcome, _) = store.reset(&ResetLevel::All).expect("full reset");
    assert!(
        all_outcome
            .reset_keys
            .contains(&"workspace.vertical_tabs".to_owned())
    );
    assert!(
        all_outcome
            .reset_keys
            .contains(&"demo_plugin.auto_sync".to_owned())
    );
    assert!(
        all_outcome
            .skipped_keys
            .contains(&"demo_plugin.onboarding_done".to_owned())
    );
    assert_eq!(
        store.get_value("demo_plugin.onboarding_done"),
        Some(json!(true))
    );

    // 4. 死配置键守卫：悬空 Schema 定义与未注册孤儿活键双向拦截
    store.register_schema_only(SettingDefinition::new(
        "ghost.dangling_key",
        "ghost",
        SettingValueType::Bool,
        json!(false),
        LocalizedText::new("Ghost"),
        ControlSpec::Toggle,
    ));
    store
        .reset_registry_mut()
        .register_bound_key("orphan.unregistered_key");

    let dirty_report = store.audit_dead_keys();
    assert!(!dirty_report.is_clean());
    assert_eq!(
        dirty_report.dangling_definitions,
        vec!["ghost.dangling_key".to_owned()]
    );
    assert_eq!(
        dirty_report.unregistered_keys,
        vec!["orphan.unregistered_key".to_owned()]
    );
}

// ============================================================================
// 场景 6：敏感字段脱敏导出 / 导入
// ============================================================================

#[test]
fn sensitive_fields_are_redacted_on_export_and_preserved_on_import() {
    let mut store = SettingsStore::new();
    store.register_definition(
        SettingDefinition::new(
            "demo_plugin.api_secret",
            "demo_plugin",
            SettingValueType::String,
            json!(""),
            LocalizedText::new("Plugin API Secret"),
            ControlSpec::SecretInput { placeholder: None },
        )
        .with_sensitive(true),
    );

    store
        .set_value("network.proxy_password", json!("super-secret-proxy-pass"))
        .expect("set proxy_password");
    store
        .set_value("mcp.bearer_token", json!("tok_live_999999"))
        .expect("set bearer_token");
    store
        .set_value("demo_plugin.api_secret", json!("ext_secret_xyz"))
        .expect("set ext secret");
    store
        .set_value("display.ui_scale", json!(1.75))
        .expect("set ui_scale");

    // 1. Strip 模式导出：敏感键被彻底移除
    let stripped = store
        .export_redacted(&ExportOptions {
            redaction_mode: ExportRedactionMode::Strip,
            ..ExportOptions::default()
        })
        .expect("strip export");
    assert!(stripped.document["network"].get("proxy_password").is_none());
    assert!(stripped.document["mcp"].get("bearer_token").is_none());
    assert!(
        stripped.document["extensions"]["demo_plugin"]
            .get("api_secret")
            .is_none()
    );
    assert_eq!(stripped.redacted_keys.len(), 3);
    assert_eq!(stripped.document["display"]["ui_scale"], json!(1.75));

    // 2. MaskPlaceholder 模式导出：敏感键替换为 REDACTION_SENTINEL
    let masked = store
        .export_redacted(&ExportOptions {
            redaction_mode: ExportRedactionMode::MaskPlaceholder,
            ..ExportOptions::default()
        })
        .expect("mask export");
    assert_eq!(
        masked.document["network"]["proxy_password"],
        json!(REDACTION_SENTINEL)
    );
    assert_eq!(
        masked.document["mcp"]["bearer_token"],
        json!(REDACTION_SENTINEL)
    );
    assert_eq!(
        masked.document["extensions"]["demo_plugin"]["api_secret"],
        json!(REDACTION_SENTINEL)
    );

    // 3. 在目标机上导入脱敏快照：默认策略绝不覆盖本机已有真实凭据
    let mut target = SettingsStore::new();
    target
        .set_value("network.proxy_password", json!("local-real-password"))
        .expect("set local password");
    target
        .set_value("mcp.bearer_token", json!("local-real-token"))
        .expect("set local token");

    let (report, _patch) = target
        .import_redacted(&masked.document, &ImportStrategy::default())
        .expect("import redacted");
    assert!(
        report
            .skipped_sensitive_keys
            .contains(&"network.proxy_password".to_owned())
    );
    assert!(
        report
            .skipped_sensitive_keys
            .contains(&"mcp.bearer_token".to_owned())
    );
    assert_eq!(
        target.builtin().network.proxy_password,
        "local-real-password"
    );
    assert_eq!(target.builtin().mcp.bearer_token, "local-real-token");
    assert!((target.builtin().display.ui_scale - 1.75).abs() < 1e-6);

    // 4. OverwriteIfExplicitNonEmpty 策略：仍拒绝占位符，但接受真实新值
    let (sentinel_report, _) = target
        .import_redacted(
            &masked.document,
            &ImportStrategy {
                secret_policy: ImportSecretPolicy::OverwriteIfExplicitNonEmpty,
                filter_domains: Vec::new(),
            },
        )
        .expect("import masked with overwrite policy");
    assert!(
        sentinel_report
            .skipped_sensitive_keys
            .contains(&"mcp.bearer_token".to_owned())
    );
    assert_eq!(target.builtin().mcp.bearer_token, "local-real-token");

    let explicit_doc = json!({
        "mcp": { "bearer_token": "brand-new-token" }
    });
    target
        .import_redacted(
            &explicit_doc,
            &ImportStrategy {
                secret_policy: ImportSecretPolicy::OverwriteIfExplicitNonEmpty,
                filter_domains: Vec::new(),
            },
        )
        .expect("import explicit secret");
    assert_eq!(target.builtin().mcp.bearer_token, "brand-new-token");
}

// ============================================================================
// 场景 7：纯内存中文拼音、6 套主流双拼方案与首字母检索匹配引擎
// ============================================================================

#[test]
fn pinyin_matcher_supports_english_chinese_quanpin_initials_and_all_six_shuangpin_schemes() {
    let default_matcher = PinyinMatcher::default();

    // 英文与中文原文匹配
    assert_eq!(
        default_matcher
            .match_text("Appearance", "appear")
            .map(|r| r.kind),
        Some(MatchKind::DirectPrefix)
    );
    assert_eq!(
        default_matcher
            .match_text("外观与主题", "主题")
            .map(|r| r.kind),
        Some(MatchKind::DirectSubstring)
    );

    // 全拼匹配（连续与空格分隔）
    assert_eq!(
        default_matcher
            .match_text("外观与主题", "waiguan")
            .map(|r| r.kind),
        Some(MatchKind::Quanpin)
    );
    assert_eq!(
        default_matcher
            .match_text("快捷键", "kuai jie jian")
            .map(|r| r.kind),
        Some(MatchKind::Quanpin)
    );

    // 拼音首字母匹配
    assert_eq!(
        default_matcher.match_text("外观", "wg").map(|r| r.kind),
        Some(MatchKind::Initials)
    );
    assert_eq!(
        default_matcher.match_text("快捷键", "kjj").map(|r| r.kind),
        Some(MatchKind::Initials)
    );
    assert_eq!(
        default_matcher
            .match_text("网络与代理", "wlydl")
            .map(|r| r.kind),
        Some(MatchKind::Initials)
    );

    // 逐一验证全部 6 套主流双拼方案（关闭全拼与首字母，确保严格由双拼引擎命中）
    let scheme_cases: [(ShuangpinScheme, &str, &str); 6] = [
        // 微软双拼：sh->u, uang->d, p->p, in->n => "udpn"
        (ShuangpinScheme::Microsoft, "双拼", "udpn"),
        // 小鹤双拼：sh->u, uang->l, p->p, in->b => "ulpb"
        (ShuangpinScheme::Xiaohe, "双拼", "ulpb"),
        // 自然码：w->w, ai->l, g->g, uan->r => "wlgr"；零声母 an->an, zhuang->vd => "anvd"
        (ShuangpinScheme::Ziranma, "安装", "anvd"),
        // 搜狗双拼：零声母 an->oj, zh->v, uang->d => "ojvd"
        (ShuangpinScheme::Sogou, "安装", "ojvd"),
        // 智能 ABC：sh->v, uang->t, p->p, in->c => "vtpc"
        (ShuangpinScheme::SmartAbc, "双拼", "vtpc"),
        // 紫光双拼：sh->i, uang->g, p->p, in->y => "igpy"
        (ShuangpinScheme::Ziguang, "双拼", "igpy"),
    ];

    assert_eq!(ShuangpinScheme::ALL.len(), 6);
    for (scheme, candidate, shuangpin_query) in scheme_cases {
        assert_eq!(ShuangpinScheme::from_id(scheme.id()), Some(scheme));
        let matcher = PinyinMatcher::new(PinyinSearchConfig {
            enable_quanpin: false,
            enable_shuangpin: true,
            shuangpin_scheme: scheme,
            enable_initials: false,
        });
        let hit = matcher.match_text(candidate, shuangpin_query);
        assert_eq!(
            hit.map(|r| r.kind),
            Some(MatchKind::Shuangpin),
            "scheme {scheme:?} failed to match '{candidate}' with '{shuangpin_query}'"
        );
    }

    // 开关关闭时不得误命中
    let disabled_matcher = PinyinMatcher::new(PinyinSearchConfig {
        enable_quanpin: false,
        enable_shuangpin: false,
        shuangpin_scheme: ShuangpinScheme::Microsoft,
        enable_initials: false,
    });
    assert!(disabled_matcher.match_text("外观", "waiguan").is_none());
    assert!(disabled_matcher.match_text("外观", "wg").is_none());
    assert!(disabled_matcher.match_text("外观", "wlgr").is_none());
    // 原文中文/英文仍正常命中
    assert!(disabled_matcher.match_text("外观", "外").is_some());
}

#[test]
fn export_result_contains_valid_json_value_and_zero_disk_io_roundtrip() {
    let mut store = SettingsStore::new();
    store
        .set_value("input_and_search.search_shuangpin_enabled", json!(true))
        .expect("enable shuangpin");
    store
        .set_value("input_and_search.search_shuangpin_scheme", json!("xiaohe"))
        .expect("select xiaohe");

    let json_text = store.to_json_string_pretty().expect("pretty json");
    let parsed: Value = serde_json::from_str(&json_text).expect("valid json");
    let reloaded =
        SettingsStore::from_json_value_with_migrations(parsed, &MigrationPipeline::default())
            .expect("reload from json");
    assert!(
        reloaded
            .store
            .builtin()
            .input_and_search
            .search_shuangpin_enabled
    );
    assert_eq!(
        reloaded
            .store
            .builtin()
            .input_and_search
            .search_shuangpin_scheme,
        ShuangpinScheme::Xiaohe
    );
}

#[test]
fn soft_restart_baseline_capture_auto_dismiss_mark_clean_and_exact_revert() {
    let mut store = SettingsStore::new();
    assert!(!store.requires_soft_restart());
    assert!(store.pending_soft_restart_changes().is_empty());

    // 注册扩展 SoftRestart 设置项（出厂默认 false）。
    store.register_definition(
        SettingDefinition::new(
            "engine.hw_decode",
            "engine",
            SettingValueType::Bool,
            json!(false),
            LocalizedText::new("Hardware Decode"),
            ControlSpec::Toggle,
        )
        .with_effect_level(SettingEffectLevel::SoftRestart),
    );

    // 模拟启动水合为非出厂默认值，然后锚定进程启动基线并清除脏标记。
    store
        .set_value("storage.data_root_mode", json!("portable"))
        .expect("hydrate data_root_mode");
    store
        .set_value("engine.hw_decode", json!(true))
        .expect("hydrate hw_decode");
    store.capture_soft_restart_baseline();
    store.mark_clean();

    assert!(!store.is_dirty());
    assert!(!store.requires_soft_restart());
    assert!(store.pending_soft_restart_changes().is_empty());

    // 运行期修改两个 SoftRestart 设置项。
    let p1 = store
        .set_value("storage.data_root_mode", json!("custom"))
        .expect("change data_root_mode");
    assert!(p1.requires_soft_restart);
    let p2 = store
        .set_value("engine.hw_decode", json!(false))
        .expect("change hw_decode");
    assert!(p2.requires_soft_restart);
    assert!(store.is_dirty());
    assert!(store.requires_soft_restart());

    assert_eq!(
        store.pending_soft_restart_changes(),
        vec![
            PendingSoftRestartChange {
                key: "engine.hw_decode".to_owned(),
                baseline_value: json!(true),
                current_value: json!(false),
            },
            PendingSoftRestartChange {
                key: "storage.data_root_mode".to_owned(),
                baseline_value: json!("portable"),
                current_value: json!("custom"),
            },
        ]
    );

    // mark_clean 严格仅清除 dirty，绝不清除待软重启项。
    store.mark_clean();
    assert!(!store.is_dirty());
    assert!(store.requires_soft_restart());
    assert_eq!(store.pending_soft_restart_changes().len(), 2);

    // A -> B -> A 改回启动基线值时自动消退，不再挂起软重启。
    let back_ext = store
        .set_value("engine.hw_decode", json!(true))
        .expect("revert hw_decode manually");
    assert!(!back_ext.requires_soft_restart);
    assert!(
        !store
            .pending_soft_restart_keys()
            .contains("engine.hw_decode")
    );
    assert_eq!(store.pending_soft_restart_changes().len(), 1);

    let back_builtin = store
        .set_value("storage.data_root_mode", json!("portable"))
        .expect("revert data_root_mode manually");
    assert!(!back_builtin.requires_soft_restart);
    assert!(!store.requires_soft_restart());
    assert!(store.pending_soft_restart_changes().is_empty());

    // 再次修改为出厂默认值（"standard" / false），验证 revert_pending_soft_restart 精确恢复至非默认基线值。
    store
        .set_value("storage.data_root_mode", json!("standard"))
        .expect("set data_root_mode to factory default");
    store
        .set_value("engine.hw_decode", json!(false))
        .expect("set hw_decode to factory default");
    store.mark_clean();
    assert!(store.requires_soft_restart());

    let revert_patch = store.revert_pending_soft_restart();
    assert_eq!(revert_patch.changes.len(), 2);
    assert!(!revert_patch.requires_soft_restart);
    assert!(store.is_dirty());
    assert!(!store.requires_soft_restart());
    assert!(store.pending_soft_restart_changes().is_empty());
    assert_eq!(
        store.get_value("storage.data_root_mode"),
        Some(json!("portable"))
    );
    assert_eq!(store.get_value("engine.hw_decode"), Some(json!(true)));
}

/// 断言单个 [`LocalizedText`] 完整覆盖 7 个内置必需语种（非空且非英文语种不照搬英文默认值）。
fn assert_seven_locales_complete(context: &str, text: &LocalizedText) {
    let en = text
        .explicit_translation("en-US")
        .unwrap_or_else(|| panic!("{context}: missing non-empty en-US text"));
    for locale in crate::Locale::ALL {
        let tag = locale.tag();
        if tag == "en-US" {
            continue;
        }
        let translated = text.explicit_translation(tag).unwrap_or_else(|| {
            panic!("{context}: missing explicit non-empty translation for {tag}")
        });
        assert_ne!(
            translated.trim(),
            en.trim(),
            "{context}: {tag} translation must not fall back verbatim to English ({en:?})"
        );
    }
}

#[test]
fn builtin_schema_seven_locales_completeness_gate() {
    let reg = crate::default_builtin_schema();
    assert_eq!(
        reg.len(),
        39,
        "default_builtin_schema() expected 39 SettingDefinitions"
    );

    let mut select_option_count = 0usize;
    for def in reg.iter() {
        assert_seven_locales_complete(&format!("{}.title", def.id), &def.title);
        assert_seven_locales_complete(&format!("{}.description", def.id), &def.description);

        if let ControlSpec::Select { options } = &def.control_spec {
            assert!(
                !options.is_empty(),
                "{}: Select ControlSpec must define at least one option",
                def.id
            );
            for opt in options {
                select_option_count += 1;
                assert_seven_locales_complete(
                    &format!("{}.option[{}].label", def.id, opt.value),
                    &opt.label,
                );
            }
        }
    }

    assert_eq!(
        select_option_count, 25,
        "default_builtin_schema() expected 25 SelectOptions across all Select definitions"
    );

    // 显式抽检 MCP 四项在 zh-CN 下均返回本地化译文而非英文默认值。
    for (id, expected_zh) in [
        ("mcp.enabled", "启用 MCP 服务"),
        ("mcp.port", "MCP 监听端口"),
        ("mcp.bearer_token", "MCP 访问令牌"),
        ("mcp.ui_control_enabled", "允许界面操控"),
    ] {
        let def = reg
            .get(id)
            .unwrap_or_else(|| panic!("missing builtin {id}"));
        assert_eq!(def.title.resolve_tag("zh-CN"), expected_zh);
    }

    // 显式抽检德语与法语译文。
    let theme = reg
        .get("appearance.theme")
        .expect("missing appearance.theme");
    assert_eq!(theme.title.resolve(crate::Locale::DeDe), "Designmodus");
    assert_eq!(theme.title.resolve(crate::Locale::FrFr), "Mode de thème");
}

#[test]
fn localized_text_seven_locales_covers_all_builtin_locales() {
    let text = LocalizedText::new("Save")
        .with_translation("zh-CN", "保存")
        .with_translation("zh-TW", "儲存")
        .with_translation("ja-JP", "保存する")
        .with_translation("ko-KR", "저장")
        .with_translation("de-DE", "Speichern")
        .with_translation("fr-FR", "Enregistrer");
    for locale in crate::Locale::ALL {
        assert!(
            text.explicit_translation(locale.tag()).is_some(),
            "missing required locale {}",
            locale.tag()
        );
    }
    assert_eq!(text.resolve(crate::Locale::EnUs), "Save");
    assert_eq!(text.resolve(crate::Locale::ZhCn), "保存");
    assert_eq!(text.resolve(crate::Locale::ZhTw), "儲存");
    assert_eq!(text.resolve(crate::Locale::JaJp), "保存する");
    assert_eq!(text.resolve(crate::Locale::KoKr), "저장");
    assert_eq!(text.resolve(crate::Locale::DeDe), "Speichern");
    assert_eq!(text.resolve(crate::Locale::FrFr), "Enregistrer");
}

#[test]
fn select_option_serde_is_backward_compatible_and_roundtrips_disabled_reason() {
    // 旧版 JSON 缺省 disabled / disabled_reason 字段时应向后兼容反序列化。
    let legacy_json = r#"{"value":"auto","label":{"en":"Auto"}}"#;
    let legacy: crate::SelectOption =
        serde_json::from_str(legacy_json).expect("legacy SelectOption JSON must deserialize");
    assert_eq!(legacy.value, "auto");
    assert_eq!(legacy.label.resolve_tag("en-US"), "Auto");
    assert!(!legacy.disabled);
    assert_eq!(legacy.disabled_reason, None);

    // disabled_reason 为 None 时序列化省略该键。
    let serialized_enabled =
        serde_json::to_value(&legacy).expect("SelectOption must serialize to JSON");
    assert_eq!(
        serialized_enabled.get("disabled"),
        Some(&Value::Bool(false))
    );
    assert!(serialized_enabled.get("disabled_reason").is_none());

    // 带 disabled_reason 的选项完整往返序列化并保留多语种文案。
    let reason = LocalizedText::new("Requires hardware support")
        .with_translation("zh-CN", "Requires hardware support (zh-CN)")
        .with_translation("zh-TW", "Requires hardware support (zh-TW)")
        .with_translation("ja-JP", "Requires hardware support (ja-JP)")
        .with_translation("ko-KR", "Requires hardware support (ko-KR)")
        .with_translation("de-DE", "Requires hardware support (de-DE)")
        .with_translation("fr-FR", "Requires hardware support (fr-FR)");
    let disabled_opt = crate::SelectOption::new("immediate", LocalizedText::new("Immediate"))
        .with_disabled_reason(reason);
    let roundtrip_json =
        serde_json::to_string(&disabled_opt).expect("disabled SelectOption must serialize");
    let roundtrip: crate::SelectOption =
        serde_json::from_str(&roundtrip_json).expect("disabled SelectOption must deserialize");
    assert_eq!(roundtrip, disabled_opt);
    assert!(roundtrip.disabled);
    assert_eq!(
        roundtrip
            .disabled_reason
            .as_ref()
            .map(|t| t.resolve_tag("en-US")),
        Some("Requires hardware support")
    );
    assert_eq!(
        roundtrip
            .disabled_reason
            .as_ref()
            .map(|t| t.resolve_tag("zh-CN")),
        Some("Requires hardware support (zh-CN)")
    );
}

#[test]
fn updates_section_auto_download_defaults_deserializes_and_resets_to_false() {
    // 1. 默认值安全关闭，与 auto_check / apply_on_exit 保持正交。
    let defaults = crate::UpdatesSection::default();
    assert!(defaults.auto_check);
    assert!(!defaults.auto_download);
    assert!(defaults.apply_on_exit);

    // 2. 旧版配置缺失 auto_download 字段时无感反序列化为 false，且旧 beta 渠道迁移为 Preview。
    let legacy_section: crate::UpdatesSection =
        serde_json::from_str(r#"{"channel":"beta","auto_check":false,"apply_on_exit":false}"#)
            .expect("legacy UpdatesSection JSON must deserialize");
    assert_eq!(legacy_section.channel, crate::UpdateChannel::Preview);
    assert!(!legacy_section.auto_check);
    assert!(!legacy_section.auto_download);
    assert!(!legacy_section.apply_on_exit);

    // 3. 完整 SettingsStore 旧快照缺失 auto_download 字段时反序列化为 false，且域/模块重置归零。
    let incoming = json!({
        "schema_version": 1,
        "updates": {
            "channel": "nightly",
            "auto_check": false,
            "apply_on_exit": true
        }
    });
    let pipeline = MigrationPipeline::new(1);
    let mut outcome = SettingsStore::from_json_value_with_migrations(incoming, &pipeline)
        .expect("legacy SettingsStore JSON must load");
    let store = &mut outcome.store;
    assert!(!store.unknown_fields().has_unknown_fields());
    assert_eq!(
        store.builtin().updates.channel,
        crate::UpdateChannel::Preview
    );
    assert!(!store.builtin().updates.auto_check);
    assert!(!store.builtin().updates.auto_download);
    assert!(store.builtin().updates.apply_on_exit);

    store
        .set_value("updates.auto_download", json!(true))
        .expect("updates.auto_download toggle should update");
    assert!(store.builtin().updates.auto_download);
    assert!(!store.builtin().updates.auto_check);

    let _ = store
        .reset(&ResetLevel::Domain {
            domain: "updates".to_owned(),
        })
        .expect("domain reset for updates must succeed");
    assert!(!store.builtin().updates.auto_download);
    assert_eq!(
        store.builtin().updates.channel,
        crate::UpdateChannel::Stable
    );

    let _ = store.update_builtin(BuiltinModuleId::Updates, |b| {
        b.updates.auto_download = true;
        b.reset_module(BuiltinModuleId::Updates);
    });
    assert!(!store.builtin().updates.auto_download);
    assert!(store.builtin().updates.auto_check);
    assert!(store.builtin().updates.apply_on_exit);
}

#[test]
fn update_channel_deserializes_legacy_aliases_to_preview() {
    use crate::model::{UpdateChannel, UpdatesSection};

    let stable: UpdatesSection = serde_json::from_value(json!({ "channel": "stable" })).unwrap();
    assert_eq!(stable.channel, UpdateChannel::Stable);

    for legacy in ["preview", "beta", "nightly", "prerelease"] {
        let parsed: UpdatesSection = serde_json::from_value(json!({ "channel": legacy })).unwrap();
        assert_eq!(
            parsed.channel,
            UpdateChannel::Preview,
            "legacy channel {legacy} must migrate seamlessly to Preview"
        );
    }
}

#[test]
fn unified_network_and_update_enums_serde_aliases_custom_and_hash() {
    use std::collections::HashSet;

    use crate::model::{NetworkProfileMode, ProxyMode, ProxyProtocol, UpdateChannel};

    // 1. NetworkProfileMode：snake_case 主格式 + PascalCase/旧变体 alias + Hash。
    assert_eq!(
        serde_json::to_value(NetworkProfileMode::Shared).unwrap(),
        json!("shared")
    );
    assert_eq!(
        serde_json::to_value(NetworkProfileMode::Independent).unwrap(),
        json!("independent")
    );
    for raw in ["shared", "Shared"] {
        let parsed: NetworkProfileMode = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, NetworkProfileMode::Shared);
    }
    for raw in ["independent", "Independent", "app_override", "AppOverride"] {
        let parsed: NetworkProfileMode = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, NetworkProfileMode::Independent);
    }
    let mut profile_set = HashSet::new();
    profile_set.insert(NetworkProfileMode::Shared);
    profile_set.insert(NetworkProfileMode::Independent);
    assert_eq!(profile_set.len(), 2);

    // 2. ProxyMode：snake_case 主格式 + PascalCase/Auto alias + Hash。
    assert_eq!(
        serde_json::to_value(ProxyMode::System).unwrap(),
        json!("system")
    );
    assert_eq!(
        serde_json::to_value(ProxyMode::Direct).unwrap(),
        json!("direct")
    );
    assert_eq!(
        serde_json::to_value(ProxyMode::Manual).unwrap(),
        json!("manual")
    );
    for raw in ["system", "System", "auto", "Auto"] {
        let parsed: ProxyMode = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, ProxyMode::System);
    }
    for raw in ["direct", "Direct"] {
        let parsed: ProxyMode = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, ProxyMode::Direct);
    }
    for raw in ["manual", "Manual"] {
        let parsed: ProxyMode = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, ProxyMode::Manual);
    }
    let mut proxy_mode_set = HashSet::new();
    proxy_mode_set.insert(ProxyMode::System);
    proxy_mode_set.insert(ProxyMode::Direct);
    proxy_mode_set.insert(ProxyMode::Manual);
    assert_eq!(proxy_mode_set.len(), 3);

    // 3. ProxyProtocol：snake_case 主格式 + PascalCase alias + Hash。
    assert_eq!(
        serde_json::to_value(ProxyProtocol::Http).unwrap(),
        json!("http")
    );
    assert_eq!(
        serde_json::to_value(ProxyProtocol::Https).unwrap(),
        json!("https")
    );
    assert_eq!(
        serde_json::to_value(ProxyProtocol::Socks5).unwrap(),
        json!("socks5")
    );
    for raw in ["http", "Http"] {
        let parsed: ProxyProtocol = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, ProxyProtocol::Http);
    }
    for raw in ["https", "Https"] {
        let parsed: ProxyProtocol = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, ProxyProtocol::Https);
    }
    for raw in ["socks5", "Socks5"] {
        let parsed: ProxyProtocol = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, ProxyProtocol::Socks5);
    }
    let mut proto_set = HashSet::new();
    proto_set.insert(ProxyProtocol::Http);
    proto_set.insert(ProxyProtocol::Https);
    proto_set.insert(ProxyProtocol::Socks5);
    assert_eq!(proto_set.len(), 3);

    // 4. UpdateChannel：snake_case + PascalCase alias + Custom(String) 往返 + Hash。
    assert_eq!(
        serde_json::to_value(UpdateChannel::Stable).unwrap(),
        json!("stable")
    );
    assert_eq!(
        serde_json::to_value(UpdateChannel::Preview).unwrap(),
        json!("preview")
    );
    for raw in ["stable", "Stable"] {
        let parsed: UpdateChannel = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, UpdateChannel::Stable);
    }
    for raw in [
        "preview",
        "Preview",
        "beta",
        "Beta",
        "nightly",
        "Nightly",
        "prerelease",
    ] {
        let parsed: UpdateChannel = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(parsed, UpdateChannel::Preview);
    }
    let custom = UpdateChannel::Custom("canary".to_owned());
    assert_eq!(custom.as_str(), "canary");
    let serialized_custom = serde_json::to_value(&custom).unwrap();
    assert_eq!(serialized_custom, json!({ "custom": "canary" }));
    let roundtrip_custom: UpdateChannel = serde_json::from_value(serialized_custom).unwrap();
    assert_eq!(roundtrip_custom, custom);
    let legacy_custom: UpdateChannel =
        serde_json::from_value(json!({ "Custom": "canary" })).unwrap();
    assert_eq!(legacy_custom, custom);
    let mut channel_set = HashSet::new();
    channel_set.insert(UpdateChannel::Stable);
    channel_set.insert(UpdateChannel::Preview);
    channel_set.insert(custom);
    assert_eq!(channel_set.len(), 3);
}

// ============================================================================
// 场景：防误拖拽设置模型、默认值单调性、钳制、单向迁移、重置与检索（#2448）
// ============================================================================

#[test]
fn drag_guard_defaults_and_presets_are_strictly_monotonic() {
    use crate::{DragGuardPresetSetting, DragGuardSettings};

    let relaxed = DragGuardSettings::from_preset(DragGuardPresetSetting::Relaxed);
    let standard = DragGuardSettings::default();
    let strict = DragGuardSettings::from_preset(DragGuardPresetSetting::Strict);

    assert!(relaxed.enabled);
    assert!(standard.enabled);
    assert!(strict.enabled);
    assert_eq!(standard.preset, DragGuardPresetSetting::Standard);

    // 严格对齐 Spec #2446 三档精确参数
    assert_eq!(relaxed.min_intent_ms, 140);
    assert_eq!(relaxed.mutating_dwell_ms, 80);
    assert_eq!(relaxed.mutating_chain_dwell_ms, 50);

    assert_eq!(standard.min_intent_ms, 280);
    assert_eq!(standard.mutating_dwell_ms, 220);
    assert_eq!(standard.mutating_chain_dwell_ms, 140);

    assert_eq!(strict.min_intent_ms, 360);
    assert_eq!(strict.mutating_dwell_ms, 300);
    assert_eq!(strict.mutating_chain_dwell_ms, 180);

    // 严格单调递增 Relaxed < Standard < Strict
    assert!(relaxed.drag_start_dp < standard.drag_start_dp);
    assert!(standard.drag_start_dp < strict.drag_start_dp);
    assert!(relaxed.min_intent_ms < standard.min_intent_ms);
    assert!(standard.min_intent_ms < strict.min_intent_ms);
    assert!(relaxed.mutating_dwell_ms < standard.mutating_dwell_ms);
    assert!(standard.mutating_dwell_ms < strict.mutating_dwell_ms);
    assert!(relaxed.mutating_chain_dwell_ms < standard.mutating_chain_dwell_ms);
    assert!(standard.mutating_chain_dwell_ms < strict.mutating_chain_dwell_ms);
    assert!(relaxed.destructive_hold_ms < standard.destructive_hold_ms);
    assert!(standard.destructive_hold_ms < strict.destructive_hold_ms);
    assert!(relaxed.origin_cancel_radius_dp < standard.origin_cancel_radius_dp);
    assert!(standard.origin_cancel_radius_dp < strict.origin_cancel_radius_dp);
}

#[test]
fn drag_guard_serde_defaults_clamping_and_lossless_toggle() {
    use crate::{
        DragGuardPresetSetting, DragGuardSettings, MIN_DRAG_GUARD_DESTRUCTIVE_HOLD_MS,
        MIN_DRAG_GUARD_INTENT_MS, MIN_DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP, MIN_DRAG_GUARD_START_DP,
        MIN_DRAG_GUARD_TARGET_DWELL_MS,
    };

    // 空 JSON 自动补齐 Standard 默认值且 enabled == true
    let empty: DragGuardSettings = serde_json::from_value(json!({})).expect("empty json");
    assert_eq!(empty, DragGuardSettings::default());

    // 仅指定 preset 时按目标档位补齐默认高级参数
    let only_strict: DragGuardSettings =
        serde_json::from_value(json!({ "preset": "strict" })).expect("strict preset json");
    assert!(only_strict.enabled);
    assert_eq!(only_strict.min_intent_ms, 360);
    assert_eq!(only_strict.mutating_dwell_ms, 300);

    // 低于安全下限的非法零延迟值在反序列化期自动钳制
    let clamped: DragGuardSettings = serde_json::from_value(json!({
        "enabled": true,
        "drag_start_dp": 0.0,
        "min_intent_ms": 0,
        "mutating_dwell_ms": 10,
        "mutating_chain_dwell_ms": 999,
        "destructive_hold_ms": 0,
        "origin_cancel_radius_dp": -5.0
    }))
    .expect("clamped json");
    assert!((clamped.drag_start_dp - MIN_DRAG_GUARD_START_DP).abs() < 1e-6);
    assert_eq!(clamped.min_intent_ms, MIN_DRAG_GUARD_INTENT_MS);
    assert_eq!(clamped.mutating_dwell_ms, MIN_DRAG_GUARD_TARGET_DWELL_MS);
    assert_eq!(
        clamped.mutating_chain_dwell_ms, clamped.mutating_dwell_ms,
        "chain dwell must not exceed first dwell"
    );
    assert_eq!(
        clamped.destructive_hold_ms,
        MIN_DRAG_GUARD_DESTRUCTIVE_HOLD_MS
    );
    assert!(
        (clamped.origin_cancel_radius_dp - MIN_DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP).abs() < 1e-6
    );

    // 关闭开关无损保留预设与自定义微调值
    let custom = DragGuardSettings::from_preset(DragGuardPresetSetting::Strict).with_enabled(false);
    assert!(!custom.enabled);
    assert_eq!(custom.preset, DragGuardPresetSetting::Strict);
    assert_eq!(custom.min_intent_ms, 360);
    let roundtripped: DragGuardSettings =
        serde_json::from_value(serde_json::to_value(&custom).expect("serialize"))
            .expect("deserialize");
    assert_eq!(roundtripped, custom);
    assert!(roundtripped.with_enabled(true).enabled);

    // apply_preset 保留 enabled 状态
    let mut toggled = DragGuardSettings::default().with_enabled(false);
    toggled.apply_preset(DragGuardPresetSetting::Relaxed);
    assert!(!toggled.enabled);
    assert_eq!(toggled.preset, DragGuardPresetSetting::Relaxed);
    assert_eq!(toggled.min_intent_ms, 140);
}

#[test]
fn legacy_mouse_drag_threshold_migrates_one_way_with_floor_clamping() {
    use crate::MIN_DRAG_GUARD_START_DP;

    // 旧 JSON 缺省 drag_guard 但带高于下限的 mouse_drag_threshold_px -> 单向迁移
    let legacy_high = json!({
        "schema_version": 1,
        "input_and_search": {
            "mouse_drag_threshold_px": 12
        }
    });
    let outcome_high =
        SettingsStore::from_json_value_with_migrations(legacy_high, &MigrationPipeline::default())
            .expect("load legacy high");
    assert!(outcome_high.store.is_dirty());
    assert!(
        (outcome_high
            .store
            .builtin()
            .input_and_search
            .drag_guard
            .drag_start_dp
            - 12.0)
            .abs()
            < 1e-6
    );
    assert_eq!(
        outcome_high
            .store
            .builtin()
            .input_and_search
            .drag_guard
            .min_intent_ms,
        280
    );

    // 旧 JSON 低于安全下限 -> 自动钳制到 >= 5.0dp
    let legacy_low = json!({
        "schema_version": 1,
        "input_and_search": {
            "mouse_drag_threshold_px": 2
        }
    });
    let outcome_low =
        SettingsStore::from_json_value_with_migrations(legacy_low, &MigrationPipeline::default())
            .expect("load legacy low");
    assert!(outcome_low.store.is_dirty());
    assert!(
        (outcome_low
            .store
            .builtin()
            .input_and_search
            .drag_guard
            .drag_start_dp
            - MIN_DRAG_GUARD_START_DP)
            .abs()
            < 1e-6
    );

    // 新 JSON 已存在 drag_guard -> 单向保护，绝不被旧字段覆盖
    let modern = json!({
        "schema_version": 1,
        "input_and_search": {
            "mouse_drag_threshold_px": 24,
            "drag_guard": {
                "enabled": true,
                "preset": "strict",
                "drag_start_dp": 10.0
            }
        }
    });
    let outcome_modern =
        SettingsStore::from_json_value_with_migrations(modern, &MigrationPipeline::default())
            .expect("load modern");
    assert!(!outcome_modern.store.is_dirty());
    assert!(
        (outcome_modern
            .store
            .builtin()
            .input_and_search
            .drag_guard
            .drag_start_dp
            - 10.0)
            .abs()
            < 1e-6
    );
    assert!(outcome_modern.store.unknown_fields().is_empty());
}

#[test]
fn drag_guard_schema_reset_and_search_index_hit() {
    let mut store = SettingsStore::new();
    assert!(store.audit_dead_keys().is_clean());

    // 通过 Schema 写入越界值会被自动钳制
    let patch = store
        .set_value("input_and_search.drag_guard.min_intent_ms", json!(10))
        .expect("clamp min_intent_ms");
    assert!(patch.changes[0].clamped);
    assert_eq!(
        store.builtin().input_and_search.drag_guard.min_intent_ms,
        120
    );

    store
        .set_value("input_and_search.drag_guard.enabled", json!(false))
        .expect("disable drag guard");
    assert!(!store.builtin().input_and_search.drag_guard.enabled);

    // 单项重置恢复默认值
    let (item_outcome, _) = store
        .reset(&ResetLevel::Item {
            key: "input_and_search.drag_guard.min_intent_ms".to_owned(),
        })
        .expect("reset single item");
    assert_eq!(
        item_outcome.reset_keys,
        vec!["input_and_search.drag_guard.min_intent_ms".to_owned()]
    );
    assert_eq!(
        store.builtin().input_and_search.drag_guard.min_intent_ms,
        280
    );
    assert!(!store.builtin().input_and_search.drag_guard.enabled);

    // 按域重置恢复剩余项
    let (domain_outcome, _) = store
        .reset(&ResetLevel::Domain {
            domain: "input_and_search".to_owned(),
        })
        .expect("reset input_and_search domain");
    assert!(
        domain_outcome
            .reset_keys
            .contains(&"input_and_search.drag_guard.enabled".to_owned())
    );
    assert!(store.builtin().input_and_search.drag_guard.enabled);

    // 搜索索引可命中中英文与拼音别名
    let matcher = PinyinMatcher::new(PinyinSearchConfig::default());
    let enabled_def = store
        .schema()
        .get("input_and_search.drag_guard.enabled")
        .expect("enabled schema definition");
    let zh_title = enabled_def.title.resolve_tag("zh-CN");
    assert!(matcher.match_text(zh_title, "防误拖拽").is_some());
    assert!(matcher.match_text(zh_title, "tz").is_some());
    assert!(enabled_def.search_aliases.iter().any(|a| {
        matcher
            .match_text(a.resolve_tag("en-US"), "drag guard")
            .is_some()
    }));
}

#[test]
fn backdrop_preference_serde_roundtrip_and_mica_alt_alias() {
    use crate::BackdropPreference;

    let cases = [
        (BackdropPreference::None, "\"none\""),
        (BackdropPreference::Mica, "\"mica\""),
        (BackdropPreference::Tabbed, "\"tabbed\""),
        (BackdropPreference::Acrylic, "\"acrylic\""),
        (BackdropPreference::System, "\"system\""),
        (BackdropPreference::Transparent, "\"transparent\""),
    ];

    for (variant, expected_json) in cases {
        let serialized = serde_json::to_string(&variant).expect("serialize BackdropPreference");
        assert_eq!(serialized, expected_json);
        let decoded: BackdropPreference =
            serde_json::from_str(&serialized).expect("deserialize BackdropPreference");
        assert_eq!(decoded, variant);
    }

    // 历史持久化配置中的 "mica_alt" 必须无损反序列化为 Tabbed。
    let legacy: BackdropPreference =
        serde_json::from_str("\"mica_alt\"").expect("deserialize legacy mica_alt alias");
    assert_eq!(legacy, BackdropPreference::Tabbed);
    assert_eq!(
        serde_json::to_string(&legacy).expect("re-serialize legacy alias"),
        "\"tabbed\""
    );
}

#[test]
fn page_background_mode_store_schema_and_serde_roundtrip() {
    use crate::{PageBackgroundMode, SettingEffectLevel};

    assert_eq!(
        PageBackgroundMode::default(),
        PageBackgroundMode::FollowWindow
    );
    assert_eq!(PageBackgroundMode::FollowWindow.as_str(), "follow_window");
    assert_eq!(PageBackgroundMode::Solid.as_str(), "solid");
    assert_eq!(
        PageBackgroundMode::parse_or_default("  SOLID  "),
        PageBackgroundMode::Solid
    );
    assert_eq!(
        PageBackgroundMode::parse_or_default("follow_window"),
        PageBackgroundMode::FollowWindow
    );
    assert_eq!(
        PageBackgroundMode::parse_or_default("unknown"),
        PageBackgroundMode::FollowWindow
    );

    let mut store = SettingsStore::new();
    assert_eq!(
        store.builtin().appearance.page_background_mode,
        PageBackgroundMode::FollowWindow
    );
    assert_eq!(
        store.get_value("appearance.page_background_mode"),
        Some(json!("follow_window"))
    );

    let def = store
        .schema()
        .get("appearance.page_background_mode")
        .expect("appearance.page_background_mode schema");
    assert_eq!(def.effect_level, SettingEffectLevel::HotApply);
    assert_eq!(def.reset_scope, ResetScope::ItemAndDomainAndAll);
    assert_eq!(def.default_value, json!("follow_window"));

    store
        .set_value("appearance.page_background_mode", json!("solid"))
        .expect("set page_background_mode to solid");
    assert_eq!(
        store.builtin().appearance.page_background_mode,
        PageBackgroundMode::Solid
    );
    assert_eq!(
        store.get_value("appearance.page_background_mode"),
        Some(json!("solid"))
    );

    assert!(
        store
            .set_value("appearance.page_background_mode", json!("glass"))
            .is_err()
    );

    // 序列化与反序列化回环（含缺省字段向后兼容）
    let exported = store.to_json_value().expect("export store");
    let roundtrip = SettingsStore::from_json_value_with_migrations(
        exported.clone(),
        &MigrationPipeline::default(),
    )
    .expect("roundtrip store");
    assert_eq!(
        roundtrip.store.builtin().appearance.page_background_mode,
        PageBackgroundMode::Solid
    );
    let mut legacy = exported;
    let removed = legacy
        .get_mut("appearance")
        .and_then(Value::as_object_mut)
        .and_then(|obj| obj.remove("page_background_mode"));
    assert!(
        removed.is_some(),
        "appearance.page_background_mode must exist in exported json"
    );
    let migrated =
        SettingsStore::from_json_value_with_migrations(legacy, &MigrationPipeline::default())
            .expect("legacy store without field");
    assert_eq!(
        migrated.store.builtin().appearance.page_background_mode,
        PageBackgroundMode::FollowWindow
    );

    // 单项重置回退默认值
    let (item_outcome, _) = store
        .reset(&ResetLevel::Item {
            key: "appearance.page_background_mode".to_owned(),
        })
        .expect("reset page_background_mode");
    assert_eq!(
        item_outcome.reset_keys,
        vec!["appearance.page_background_mode".to_owned()]
    );
    assert_eq!(
        store.builtin().appearance.page_background_mode,
        PageBackgroundMode::FollowWindow
    );
}

#[test]
fn validation_rejects_inverted_and_non_finite_constraint_bounds_without_panicking() {
    let inverted_int = SettingDefinition::new(
        "test.inverted_int",
        "test",
        SettingValueType::Int,
        json!(10),
        LocalizedText::new("Inverted Int"),
        ControlSpec::NumberInput {
            min: 20.0,
            max: 10.0,
            step: 1.0,
            unit: None,
        },
    )
    .with_constraint(ValueConstraint::IntRange {
        min: 20,
        max: 10,
        clamp: true,
    });
    assert!(matches!(
        inverted_int.validate(&json!(15)),
        Err(ValidationError::OutOfRange { .. })
    ));

    let nan_float = SettingDefinition::new(
        "test.nan_float",
        "test",
        SettingValueType::Float,
        json!(1.0),
        LocalizedText::new("NaN Float"),
        ControlSpec::Slider {
            min: 0.0,
            max: 1.0,
            step: 0.1,
            unit: None,
        },
    )
    .with_constraint(ValueConstraint::FloatRange {
        min: f64::NAN,
        max: 1.0,
        clamp: true,
    });
    assert!(matches!(
        nan_float.validate(&json!(0.5)),
        Err(ValidationError::OutOfRange { .. })
    ));

    let inf_float = SettingDefinition::new(
        "test.inf_float",
        "test",
        SettingValueType::Float,
        json!(1.0),
        LocalizedText::new("Inf Float"),
        ControlSpec::Slider {
            min: 0.0,
            max: 1.0,
            step: 0.1,
            unit: None,
        },
    )
    .with_constraint(ValueConstraint::FloatRange {
        min: 0.0,
        max: f64::INFINITY,
        clamp: true,
    });
    assert!(matches!(
        inf_float.validate(&json!(0.5)),
        Err(ValidationError::OutOfRange { .. })
    ));

    let inverted_float = SettingDefinition::new(
        "test.inverted_float",
        "test",
        SettingValueType::Float,
        json!(1.0),
        LocalizedText::new("Inverted Float"),
        ControlSpec::Slider {
            min: 2.0,
            max: 1.0,
            step: 0.1,
            unit: None,
        },
    )
    .with_constraint(ValueConstraint::FloatRange {
        min: 2.0,
        max: 1.0,
        clamp: true,
    });
    assert!(matches!(
        inverted_float.validate(&json!(1.5)),
        Err(ValidationError::OutOfRange { .. })
    ));
}

#[test]
fn json_values_equivalent_preserves_64bit_integer_precision_and_float_tolerance() {
    let a = json!(9_007_199_254_740_992_i64);
    let b = json!(9_007_199_254_740_993_i64);
    assert!(!crate::json_values_equivalent(&a, &b));
    assert!(crate::json_values_equivalent(
        &a,
        &json!(9_007_199_254_740_992_i64)
    ));
    assert!(!crate::json_values_equivalent(
        &json!(-1_i64),
        &json!(u64::MAX)
    ));
    assert!(crate::json_values_equivalent(&json!(1), &json!(1.0)));
    assert!(crate::json_values_equivalent(
        &json!(1.000_000_1),
        &json!(1.0)
    ));
    assert!(!crate::json_values_equivalent(&json!(1.01), &json!(1.0)));
}

#[test]
fn malformed_dotted_paths_and_schema_domain_reindexing_are_safe() {
    let mut store = SettingsStore::new();
    for bad_key in [
        "",
        ".",
        "display.",
        ".ui_scale",
        "display..ui_scale",
        "plugin..flag",
    ] {
        assert_eq!(store.get_value(bad_key), None);
        assert!(matches!(
            store.set_value(bad_key, json!(1)),
            Err(StoreError::UnknownKey(_))
        ));
    }

    // 验证同键改域重注册时二级域索引同步更新，不残留旧域条目。
    let mut reg = crate::SettingSchemaRegistry::new();
    reg.register(SettingDefinition::new(
        "custom.flag",
        "domain_a",
        SettingValueType::Bool,
        json!(false),
        LocalizedText::new("Flag"),
        ControlSpec::Toggle,
    ));
    assert_eq!(reg.by_domain("domain_a").count(), 1);
    assert_eq!(reg.by_domain("domain_b").count(), 0);

    reg.register(SettingDefinition::new(
        "custom.flag",
        "domain_b",
        SettingValueType::Bool,
        json!(true),
        LocalizedText::new("Flag"),
        ControlSpec::Toggle,
    ));
    assert_eq!(reg.by_domain("domain_a").count(), 0);
    assert_eq!(reg.by_domain("domain_b").count(), 1);
}

#[test]
fn pinyin_matcher_handles_polyphone_stress_and_utf8_case_insensitive_queries() {
    let matcher = PinyinMatcher::new(PinyinSearchConfig {
        enable_quanpin: true,
        enable_shuangpin: true,
        shuangpin_scheme: ShuangpinScheme::Microsoft,
        enable_initials: true,
    });
    // 连续多音字高压输入应受回溯步数上限保护，快速返回而不卡顿。
    let poly_stress = "调行重".repeat(25);
    assert!(matcher.match_text(&poly_stress, "zzzzzzzzzz").is_none());
    // 含多字节中文与 ASCII 混合的大小写不敏感子串命中。
    let res = matcher
        .match_text("外观主题 FluentUI 设置", "fluentui")
        .expect("mixed utf8 substring match");
    assert_eq!(res.kind, MatchKind::DirectSubstring);
}
