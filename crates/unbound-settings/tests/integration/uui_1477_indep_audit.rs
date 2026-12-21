//! lang-allow: 独立测试审计：SettingsSearchIndex 6 套双拼全局切换、多词 AND 与边界测试样本
//! Spec #1477 独立测试子 Agent 增补审计套件（覆盖 `SettingsSearchIndex` 公开契约与异常边界）。

use std::sync::{Mutex, MutexGuard};

use unbound_app::i18n::Locale;
use unbound_settings::{
    BuiltinSettingsModule, LocalizedText, SettingsItemMeta, SettingsModuleId, SettingsRegistry,
    SettingsSearchIndex,
};
use unbound_text::pinyin::{
    PinyinConfig, ShuangpinScheme, global_pinyin_config, global_pinyin_epoch,
    set_global_pinyin_config, set_global_shuangpin_scheme,
};

static SETTINGS_GLOBAL_PINYIN_LOCK: Mutex<()> = Mutex::new(());

struct GlobalPinyinGuard {
    previous: PinyinConfig,
    _lock: MutexGuard<'static, ()>,
}

impl GlobalPinyinGuard {
    fn lock() -> Self {
        let lock = SETTINGS_GLOBAL_PINYIN_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = global_pinyin_config();
        set_global_pinyin_config(PinyinConfig::new());
        Self {
            previous,
            _lock: lock,
        }
    }
}

impl Drop for GlobalPinyinGuard {
    fn drop(&mut self) {
        set_global_pinyin_config(self.previous);
    }
}

fn registry_with_security_item() -> SettingsRegistry {
    let mut registry = SettingsRegistry::with_default_modules();
    registry.register_extra_items(
        BuiltinSettingsModule::Appearance,
        vec![SettingsItemMeta {
            item_id: "appearance.security_policy".to_owned(),
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            subpage_id: None,
            title: LocalizedText::new("Security policy").with_translation("zh-CN", "安全策略"),
            description: LocalizedText::new("Configure security policy presets")
                .with_translation("zh-CN", "配置安全策略预设"),
            keywords: vec!["security".to_owned(), "策略".to_owned()],
        }],
    );
    registry
}

#[test]
fn settings_search_global_all_six_shuangpin_schemes_switch_immediately() {
    let _guard = GlobalPinyinGuard::lock();
    let registry = registry_with_security_item();

    // 逐一通过全局切换函数遍历全部 6 套双拼方案，验证 SettingsSearchIndex::search 立即生效。
    let cases = [
        (ShuangpinScheme::Xiaohe, "bnmmcdvi", "anqrcelt", "bbmfcpui"),
        (ShuangpinScheme::Natural, "bcmmclvi", "anqrcelt", "ojqrcelv"),
        (
            ShuangpinScheme::Microsoft,
            "bcmmclvi",
            "ojqrcelv",
            "anqrcelt",
        ),
        (ShuangpinScheme::Sogou, "bcmmclvi", "ojqrcelv", "bbmfcpui"),
        (ShuangpinScheme::Ziguang, "bbmfcpui", "orqlcelt", "bnmmcdvi"),
        (
            ShuangpinScheme::SmartAbc,
            "bzmwclai",
            "ojqpcelt",
            "bbmfcpui",
        ),
    ];

    let mut prev_epoch = global_pinyin_epoch();
    for (scheme, surface_code, policy_code, stale_code) in cases {
        set_global_shuangpin_scheme(scheme);
        let cur_epoch = global_pinyin_epoch();
        assert!(cur_epoch >= prev_epoch);
        prev_epoch = cur_epoch;

        let surface_hits = SettingsSearchIndex::search(&registry, surface_code, Locale::ZhCn, 10);
        assert_eq!(
            surface_hits.first().map(|h| h.item_id.as_str()),
            Some("appearance.surface_style"),
            "scheme {scheme:?} should match appearance.surface_style via {surface_code}"
        );

        let policy_hits = SettingsSearchIndex::search(&registry, policy_code, Locale::ZhCn, 10);
        assert_eq!(
            policy_hits.first().map(|h| h.item_id.as_str()),
            Some("appearance.security_policy"),
            "scheme {scheme:?} should match appearance.security_policy via {policy_code}"
        );

        let stale_hits = SettingsSearchIndex::search(&registry, stale_code, Locale::ZhCn, 10);
        assert!(
            stale_hits.is_empty(),
            "scheme {scheme:?} must reject incompatible code {stale_code}, got: {stale_hits:?}"
        );
    }
}

#[test]
fn settings_search_multi_term_and_positive_negative_and_truncation() {
    let _guard = GlobalPinyinGuard::lock();
    let registry = registry_with_security_item();

    // 多词 AND 正向：跨语种（英文模块 + 中文首字母）与双拼组合。
    let cross_and = SettingsSearchIndex::search(&registry, "appearance bmcz", Locale::EnUs, 10);
    assert_eq!(
        cross_and.first().map(|h| h.item_id.as_str()),
        Some("appearance.surface_style")
    );

    let shuangpin_and =
        SettingsSearchIndex::search(&registry, "waiguan anqrcelt", Locale::ZhCn, 10);
    assert_eq!(
        shuangpin_and.first().map(|h| h.item_id.as_str()),
        Some("appearance.security_policy")
    );

    // 多词 AND 负向：任一词未命中即淘汰，不得返回部分命中项。
    assert!(
        SettingsSearchIndex::search(&registry, "zhuti nonexistent_term_xyz", Locale::ZhCn, 10)
            .is_empty()
    );
    assert!(
        SettingsSearchIndex::search(&registry, "appearance zzz_missing", Locale::EnUs, 10)
            .is_empty()
    );

    // 结果截断边界：max_results == 1 仅保留最高分首项；max_results == 0 返回空集。
    let top_one = SettingsSearchIndex::search(&registry, "appearance", Locale::EnUs, 1);
    assert_eq!(top_one.len(), 1);
    assert!(SettingsSearchIndex::search(&registry, "appearance", Locale::EnUs, 0).is_empty());
}

#[test]
fn settings_search_special_symbols_and_whitespace_boundaries() {
    let _guard = GlobalPinyinGuard::lock();
    let registry = registry_with_security_item();

    // 纯空白与空串必须返回空列表。
    for ws in ["", " ", "   ", "\t\n\r "] {
        assert!(SettingsSearchIndex::search(&registry, ws, Locale::ZhCn, 10).is_empty());
        assert!(SettingsSearchIndex::search(&registry, ws, Locale::EnUs, 10).is_empty());
    }

    // 特殊符号与正则元字符不得触发 panic，且无字面匹配时返回空集。
    for sym in ["!@#$%^&*()[]{}|;:'\"<>?/", "---", "___", "...", "\\+?*"] {
        assert!(
            SettingsSearchIndex::search(&registry, sym, Locale::ZhCn, 10).is_empty(),
            "symbol query `{sym}` should return empty without panic"
        );
    }
}
