//! 国际化、区域格式设置与 RTL 书写方向支持（S5.5）。
//!
//! 提供引擎级原生多语言与本地化支持：
//! - [`Locale`]：标准常用语言预设（默认 `English` `en-US` 与 `简体中文` `zh-CN` 等）。
//! - [`I18nBundle`]：零外部重型依赖的轻量级词条资源包，支持回退链、命名空间、参数插值（`{name}` / `{{name}}`）、单复数选择、数字千分位与日期本地化格式，以及 RTL 布局方向推导。
//! - 全局与上下文级绑定：支持通过 [`global_locale`] / [`set_global_locale`] 或 `AppContext::i18n` 在声明式视图与自举外壳中无缝读取当前激活语言。

use rustc_hash::FxHashMap;

#[expect(
    dead_code,
    reason = "generated i18n catalog exposes keys used across multiple modules"
)]
pub(crate) mod app_strings {
    include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));
}

pub(crate) use app_strings::AppDialogStrings;

pub use unbound_i18n::{
    AUTO_LOCALE_TAG, LayoutDirection, Locale, LocalizedText, format_number, global_locale,
    is_rtl_tag, normalize_bcp47_tag, set_global_locale,
};

/// 轻量级消息资源包与区域感知格式化器。
#[derive(Clone, Debug)]
pub struct I18nBundle {
    active: String,
    fallback: String,
    rtl_override: Option<bool>,
    tables: FxHashMap<String, FxHashMap<String, String>>,
}

impl Default for I18nBundle {
    fn default() -> Self {
        Self::new(Locale::EnUs.tag())
    }
}

impl I18nBundle {
    /// 创建初始化为 `active_locale`（同时作为回退语言）的资源包。
    #[must_use]
    pub fn new(active_locale: impl Into<String>) -> Self {
        let locale = active_locale.into();
        Self {
            active: locale.clone(),
            fallback: locale,
            rtl_override: None,
            tables: FxHashMap::default(),
        }
    }

    /// 使用内置 [`Locale`] 创建资源包（回退语言固定为 `en-US`）。
    #[must_use]
    pub fn with_locale(locale: Locale) -> Self {
        let mut bundle = Self::new(locale.tag());
        bundle.set_fallback(Locale::EnUs.tag());
        bundle
    }

    /// 为 `locale` 注册一组静态或动态 `(key, template)` 词条。
    pub fn register_locale(&mut self, locale: impl Into<String>, entries: &[(&str, &str)]) {
        let map = self.tables.entry(locale.into()).or_default();
        for &(k, v) in entries {
            map.insert(k.to_owned(), v.to_owned());
        }
    }

    /// 同时注册 `en-US` 与 `zh-CN` 双语词条表 `(key, en_text, zh_text)`。
    pub fn register_bilingual(&mut self, entries: &[(&str, &str, &str)]) {
        {
            let en_map = self
                .tables
                .entry(Locale::EnUs.tag().to_owned())
                .or_default();
            for &(k, en, _) in entries {
                en_map.insert(k.to_owned(), en.to_owned());
            }
        }
        {
            let zh_map = self
                .tables
                .entry(Locale::ZhCn.tag().to_owned())
                .or_default();
            for &(k, _, zh) in entries {
                zh_map.insert(k.to_owned(), zh.to_owned());
            }
        }
    }

    /// 在运行时切换当前激活区域，并同步更新全局 [`Locale`]。
    pub fn set_locale(&mut self, locale: impl Into<String>) {
        let tag = locale.into();
        set_global_locale(Locale::from_tag(&tag));
        self.active = tag;
    }

    /// 通过强类型 [`Locale`] 枚举切换当前激活区域。
    pub fn set_locale_enum(&mut self, locale: Locale) {
        set_global_locale(locale);
        self.active = locale.tag().to_owned();
    }

    /// 获取当前激活区域对应的 [`Locale`] 枚举。
    #[must_use]
    pub fn active_locale_enum(&self) -> Locale {
        Locale::from_tag(&self.active)
    }

    /// 设置当激活区域缺失键时使用的回退区域。
    pub fn set_fallback(&mut self, locale: impl Into<String>) {
        self.fallback = locale.into();
    }

    /// 获取当前回退区域标签。
    #[must_use]
    pub fn fallback_locale(&self) -> &str {
        &self.fallback
    }

    /// 当前激活的区域标签（例如 `"en-US"`、`"zh-CN"`）。
    #[must_use]
    pub fn locale(&self) -> &str {
        &self.active
    }

    /// 返回当前已注册的所有区域标签列表（按字典序排序以确保确定性）。
    #[must_use]
    pub fn available_locales(&self) -> Vec<String> {
        let mut locales: Vec<String> = self.tables.keys().cloned().collect();
        locales.sort();
        locales
    }

    /// 覆盖 RTL 检测（`Some(true)` 强制 RTL，`None` 由区域自动推导）。
    pub fn set_rtl_override(&mut self, rtl: Option<bool>) {
        self.rtl_override = rtl;
    }

    /// 当前激活区域是否按从右到左布局。
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        if let Some(forced) = self.rtl_override {
            return forced;
        }
        is_rtl_tag(&self.active)
    }

    /// 当前激活的 [`LayoutDirection`]。
    #[must_use]
    pub fn direction(&self) -> LayoutDirection {
        if self.is_rtl() {
            LayoutDirection::Rtl
        } else {
            LayoutDirection::Ltr
        }
    }

    /// 检查指定 `key` 在当前激活区域或回退区域中是否已注册。
    #[must_use]
    pub fn has_key(&self, key: &str) -> bool {
        self.tables
            .get(&self.active)
            .is_some_and(|m| m.contains_key(key))
            || self
                .tables
                .get(&self.fallback)
                .is_some_and(|m| m.contains_key(key))
    }

    /// 按 `key` 探测当前激活区域或回退区域中的原始消息模板（缺失时返回 `None`，不触发缺失键守卫）。
    #[must_use]
    pub(crate) fn lookup(&self, key: &str) -> Option<&str> {
        if let Some(val) = self.tables.get(&self.active).and_then(|m| m.get(key)) {
            return Some(val.as_str());
        }
        if let Some(val) = self.tables.get(&self.fallback).and_then(|m| m.get(key)) {
            return Some(val.as_str());
        }
        None
    }

    /// 按 `key` 查找原始消息模板；若当前激活区域与回退区域均未命中，则委托
    /// [`unbound_i18n::handle_missing_key`] 按全局 [`unbound_i18n::MissingKeyPolicy`] 处理，
    /// 确保缺失键在严格模式/测试门禁下不可静默逃逸。
    #[must_use]
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        if let Some(val) = self.lookup(key) {
            return val;
        }
        unbound_i18n::handle_missing_key("I18nBundle", &self.active, key) // ui-copy-ok: diagnostic catalog name for missing-key guard
    }

    /// 查找 `key` 并使用 `args` 替换 `{name}` 或 `{{name}}`（i18next 兼容）占位符。
    #[must_use]
    pub fn format(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut out = self.t(key).to_owned();
        for &(name, value) in args {
            let double_token = format!("{{{{{name}}}}}");
            out = out.replace(&double_token, value);
            let single_token = format!("{{{name}}}");
            out = out.replace(&single_token, value);
        }
        out
    }

    /// 按数量 `count` 进行单复数格式化：
    /// 优先查找 `{key}.zero`（当 `count == 0`）、`{key}.one`（当 `count == 1`）、`{key}.other`，
    /// 若未注册子键则回退到 `key` 本身，并自动注入 `{count}` 占位符。
    #[must_use]
    pub fn format_plural(&self, key: &str, count: usize) -> String {
        let suffix = match count {
            0 => "zero",
            1 => "one",
            _ => "other",
        };
        let candidate = format!("{key}.{suffix}");
        let other_candidate = format!("{key}.other");
        let count_str = count.to_string();
        if self.has_key(&candidate) {
            self.format(&candidate, &[("count", &count_str)])
        } else if self.has_key(&other_candidate) {
            self.format(&other_candidate, &[("count", &count_str)])
        } else {
            self.format(key, &[("count", &count_str)])
        }
    }

    /// 按命名空间与键路径查找词条（例如 `t_ns("settings", "appearance.theme")` 等价于查找 `"settings:appearance.theme"` 或 `"settings.appearance.theme"`）。
    #[must_use]
    pub fn t_ns<'a>(&'a self, namespace: &str, key: &'a str) -> &'a str {
        let colon_key = format!("{namespace}:{key}");
        if let Some(val) = self
            .tables
            .get(&self.active)
            .and_then(|m| m.get(&colon_key))
        {
            return val.as_str();
        }
        let dot_key = format!("{namespace}.{key}");
        if let Some(val) = self.tables.get(&self.active).and_then(|m| m.get(&dot_key)) {
            return val.as_str();
        }
        if let Some(val) = self
            .tables
            .get(&self.fallback)
            .and_then(|m| m.get(&colon_key))
        {
            return val.as_str();
        }
        if let Some(val) = self
            .tables
            .get(&self.fallback)
            .and_then(|m| m.get(&dot_key))
        {
            return val.as_str();
        }
        self.t(key)
    }

    /// 返回指定区域已注册的所有键数量（供 `xtask audit` 校验多语言键完整性）。
    #[must_use]
    pub fn key_count(&self, locale: &str) -> usize {
        self.tables.get(locale).map_or(0, FxHashMap::len)
    }

    /// 按区域习惯的千分位与小数点分隔符格式化数字。
    #[must_use]
    pub fn format_number(&self, value: f64, decimals: usize) -> String {
        format_number(&self.active, value, decimals)
    }

    /// 按当前激活区域与统一日期时间格式器格式化日历日期。
    ///
    /// 保持旧签名兼容，内部委托至 [`crate::date_time::DateTimeFormatter`]：
    /// - 当全局区域策略为 [`crate::date_time::DateTimeRegionPolicy::FollowAppLanguage`] 时，
    ///   以当前资源包激活语种解析格式；
    /// - 当全局区域策略为 [`crate::date_time::DateTimeRegionPolicy::FollowSystem`] 时，
    ///   直接复用全局已解析格式。
    #[must_use]
    pub fn format_date(&self, year: i32, month: u8, day: u8) -> String {
        let date = crate::date_time::CalendarDate::new(year, month, day).unwrap_or(
            crate::date_time::CalendarDate {
                year,
                month: month.clamp(1, 12),
                day: day.clamp(1, 31),
            },
        );
        let global = crate::date_time::global_date_time_format();
        let resolved = match global.settings().region_policy {
            crate::date_time::DateTimeRegionPolicy::FollowAppLanguage => {
                crate::date_time::ResolvedDateTimeFormat::resolve(
                    global.settings(),
                    self.active_locale_enum(),
                    global.system_snapshot().clone(),
                )
            }
            crate::date_time::DateTimeRegionPolicy::FollowSystem => global,
        };
        resolved.formatter().format_date(date)
    }
}

/// 返回指定语言区域的 [`unbound_widgets::PathPickerLabels`] 本地化文案集合。
#[must_use]
pub fn path_picker_labels(locale: Locale) -> unbound_widgets::PathPickerLabels {
    unbound_widgets::PathPickerLabels::for_locale(locale)
}

/// 返回指定语言区域的 [`unbound_widgets::DragHudLabels`] 本地化文案集合。
#[must_use]
pub fn drag_hud_labels(locale: Locale) -> unbound_widgets::DragHudLabels {
    unbound_widgets::DragHudLabels::for_locale(locale)
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::{Locale, global_locale, set_global_locale};

    static GLOBAL_LOCALE_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// 串行化修改全局区域设置的 RAII 守卫，离开作用域自动恢复原值。
    pub(crate) struct GlobalLocaleGuard {
        _lock: MutexGuard<'static, ()>,
        previous: Locale,
    }

    impl GlobalLocaleGuard {
        pub(crate) fn acquire() -> Self {
            let lock = GLOBAL_LOCALE_TEST_LOCK
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let previous = global_locale();
            Self {
                _lock: lock,
                previous,
            }
        }

        pub(crate) fn with_locale(locale: Locale) -> Self {
            let guard = Self::acquire();
            set_global_locale(locale);
            guard
        }
    }

    impl Drop for GlobalLocaleGuard {
        fn drop(&mut self) {
            set_global_locale(self.previous);
        }
    }

    static MISSING_KEY_POLICY_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// 串行化修改全局 [`unbound_i18n::MissingKeyPolicy`] 的测试锁，防止并行测试竞态。
    pub(crate) struct MissingKeyPolicyGuardLock {
        _lock: MutexGuard<'static, ()>,
    }

    impl MissingKeyPolicyGuardLock {
        pub(crate) fn acquire() -> Self {
            let lock = MISSING_KEY_POLICY_TEST_LOCK
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Self { _lock: lock }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i18n_switches_locales_interpolates_formats_and_flips_rtl() {
        let _guard = crate::date_time::test_support::GlobalDateTimeFormatGuard::acquire();
        crate::date_time::set_global_date_time_format(
            crate::date_time::ResolvedDateTimeFormat::from_locale(Locale::EnUs),
        );

        let mut bundle = I18nBundle::new("en-US");
        bundle.register_locale("en-US", &[("greeting", "Hello, {name}!"), ("save", "Save")]);
        bundle.register_locale("zh-CN", &[("greeting", "你好，{name}！")]); // lang-ok: zh-CN i18n test assertion

        assert_eq!(bundle.direction(), LayoutDirection::Ltr);
        assert_eq!(
            bundle.format("greeting", &[("name", "Alice")]),
            "Hello, Alice!"
        );
        assert_eq!(bundle.format_number(1234567.89, 2), "1,234,567.89");
        assert_eq!(bundle.format_date(2026, 11, 13), "11/13/2026");

        bundle.set_locale("zh-CN");
        assert_eq!(
            bundle.format("greeting", &[("name", "Alice")]),
            "你好，Alice！" // lang-ok: zh-CN i18n test assertion
        );
        assert_eq!(bundle.t("save"), "Save"); // 回退到 en-US
        assert_eq!(bundle.format_date(2026, 11, 13), "2026/11/13");

        bundle.set_locale("fr-FR");
        assert_eq!(bundle.format_date(2026, 11, 13), "13/11/2026");

        bundle.set_locale("ar-SA");
        assert!(bundle.is_rtl());
        assert_eq!(bundle.direction(), LayoutDirection::Rtl);
    }

    #[test]
    fn i18n_format_date_delegates_to_unified_formatter_and_tracks_preferences() {
        let _guard = crate::date_time::test_support::GlobalDateTimeFormatGuard::acquire();

        let mut bundle = I18nBundle::with_locale(Locale::ZhCn);
        let iso_settings = crate::date_time::DateTimeFormatSettings {
            region_policy: crate::date_time::DateTimeRegionPolicy::FollowAppLanguage,
            date_format: crate::date_time::DateFormatPreference::Iso8601,
            ..crate::date_time::DateTimeFormatSettings::default()
        };
        crate::date_time::set_global_date_time_format(
            crate::date_time::ResolvedDateTimeFormat::resolve(
                iso_settings,
                Locale::ZhCn,
                crate::date_time::SystemDateTimeFormat::from_locale(Locale::EnUs),
            ),
        );
        assert_eq!(bundle.format_date(2026, 11, 13), "2026-11-13");

        // FollowSystem 策略下直接沿用系统区域快照（德语点分日.月.年）。
        let sys_de = crate::date_time::SystemDateTimeFormat::from_locale(Locale::DeDe);
        crate::date_time::set_global_date_time_format(
            crate::date_time::ResolvedDateTimeFormat::resolve(
                crate::date_time::DateTimeFormatSettings::default(),
                Locale::ZhCn,
                sys_de,
            ),
        );
        assert_eq!(bundle.format_date(2026, 11, 13), "13.11.2026");

        // FollowAppLanguage + LocalizedLong 应按资源包激活语种输出长日期。
        let long_settings = crate::date_time::DateTimeFormatSettings {
            region_policy: crate::date_time::DateTimeRegionPolicy::FollowAppLanguage,
            date_format: crate::date_time::DateFormatPreference::LocalizedLong,
            ..crate::date_time::DateTimeFormatSettings::default()
        };
        crate::date_time::set_global_date_time_format(
            crate::date_time::ResolvedDateTimeFormat::resolve(
                long_settings,
                Locale::EnUs,
                crate::date_time::SystemDateTimeFormat::from_locale(Locale::EnUs),
            ),
        );
        bundle.set_locale_enum(Locale::ZhCn);
        assert_eq!(bundle.format_date(2026, 11, 13), "2026年11月13日 星期五"); // lang-ok: zh-CN i18n test assertion

        // FollowAppLanguage + LocalizedMedium 不含星期名。
        let medium_settings = crate::date_time::DateTimeFormatSettings {
            region_policy: crate::date_time::DateTimeRegionPolicy::FollowAppLanguage,
            date_format: crate::date_time::DateFormatPreference::LocalizedMedium,
            ..crate::date_time::DateTimeFormatSettings::default()
        };
        crate::date_time::set_global_date_time_format(
            crate::date_time::ResolvedDateTimeFormat::resolve(
                medium_settings,
                Locale::ZhCn,
                crate::date_time::SystemDateTimeFormat::from_locale(Locale::EnUs),
            ),
        );
        assert_eq!(bundle.format_date(2026, 11, 13), "2026年11月13日"); // lang-ok: zh-CN i18n test assertion
    }

    #[test]
    fn bilingual_registration_and_pluralization_work_cleanly() {
        let _locale_guard = test_support::GlobalLocaleGuard::acquire();
        let mut bundle = I18nBundle::with_locale(Locale::EnUs);
        bundle.register_bilingual(&[
            ("items.zero", "No items selected", "未选中任何项"), // lang-ok: zh-CN i18n test assertion
            ("items.one", "1 item selected", "已选中 1 项"), // lang-ok: zh-CN i18n test assertion
            ("items.other", "{count} items selected", "已选中 {count} 项"), // lang-ok: zh-CN i18n test assertion
            ("nav:home", "Home", "首页"), // lang-ok: zh-CN i18n test assertion
        ]);

        assert_eq!(bundle.format_plural("items", 0), "No items selected");
        assert_eq!(bundle.format_plural("items", 1), "1 item selected");
        assert_eq!(bundle.format_plural("items", 5), "5 items selected");
        assert_eq!(bundle.t_ns("nav", "home"), "Home");

        bundle.set_locale_enum(Locale::ZhCn);
        assert_eq!(bundle.active_locale_enum(), Locale::ZhCn);
        assert_eq!(bundle.format_plural("items", 0), "未选中任何项"); // lang-ok: zh-CN i18n test assertion
        assert_eq!(bundle.format_plural("items", 5), "已选中 5 项"); // lang-ok: zh-CN i18n test assertion
        assert_eq!(bundle.t_ns("nav", "home"), "首页"); // lang-ok: zh-CN i18n test assertion
    }

    #[test]
    fn five_locales_index_tag_labels_and_fallback_are_complete() {
        assert_eq!(
            Locale::ALL,
            [
                Locale::EnUs,
                Locale::ZhCn,
                Locale::ZhTw,
                Locale::JaJp,
                Locale::KoKr,
                Locale::DeDe,
                Locale::FrFr,
            ]
        );
        for (expected_idx, locale) in Locale::ALL.into_iter().enumerate() {
            assert_eq!(locale.index(), expected_idx);
            assert_eq!(Locale::from_index(expected_idx), locale);
            assert_eq!(Locale::from_tag(locale.tag()), locale);
            assert!(!locale.native_name().is_empty());
            assert!(!locale.short_label().is_empty());
            let labels = path_picker_labels(locale);
            assert!(!labels.browse_label.is_empty());
            assert!(!labels.error_empty.is_empty());
        }
        assert_eq!(Locale::from_index(99), Locale::EnUs);

        // BCP-47 变体解析与回退
        assert_eq!(Locale::from_tag("en"), Locale::EnUs);
        assert_eq!(Locale::from_tag("EN_us"), Locale::EnUs);
        assert_eq!(Locale::from_tag("zh"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh-Hans"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh_CN"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh-TW"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("zh_HK"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("zh-Hant-TW"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("ja"), Locale::JaJp);
        assert_eq!(Locale::from_tag("JA_jp"), Locale::JaJp);
        assert_eq!(Locale::from_tag("ko"), Locale::KoKr);
        assert_eq!(Locale::from_tag("ko-KR"), Locale::KoKr);
        assert_eq!(Locale::from_tag("de"), Locale::DeDe);
        assert_eq!(Locale::from_tag("de-DE"), Locale::DeDe);
        assert_eq!(Locale::from_tag("fr"), Locale::FrFr);
        assert_eq!(Locale::from_tag("fr-FR"), Locale::FrFr);
        assert_eq!(Locale::from_tag("es-ES"), Locale::EnUs);
        assert_eq!(Locale::from_tag(""), Locale::EnUs);

        // 稳定标签与名称
        assert_eq!(Locale::ZhTw.tag(), "zh-TW");
        assert_eq!(Locale::ZhTw.native_name(), "繁體中文"); // lang-ok: zh-CN i18n test assertion
        assert_eq!(Locale::ZhTw.short_label(), "繁中"); // lang-ok: zh-CN i18n test assertion
        assert_eq!(Locale::JaJp.tag(), "ja-JP");
        assert_eq!(Locale::JaJp.native_name(), "日本語"); // lang-ok: zh-CN i18n test assertion
        assert_eq!(Locale::JaJp.short_label(), "JA");
        assert_eq!(Locale::KoKr.tag(), "ko-KR");
        assert_eq!(Locale::KoKr.native_name(), "한국어"); // lang-ok: ko-KR locale test assertion
        assert_eq!(Locale::KoKr.short_label(), "KO");

        // 全局语言切换支持全部 5 语种
        let _locale_guard = test_support::GlobalLocaleGuard::acquire();
        let mut bundle = I18nBundle::with_locale(Locale::EnUs);
        for locale in Locale::ALL {
            bundle.set_locale_enum(locale);
            assert_eq!(bundle.active_locale_enum(), locale);
            assert_eq!(bundle.locale(), locale.tag());
        }
        bundle.set_locale_enum(Locale::EnUs);
    }

    #[test]
    fn from_preferred_tags_picks_first_supported_locale_and_falls_back_to_en_us() {
        assert_eq!(
            Locale::from_preferred_tags(["es-ES", "zh-CN", "en-US"]),
            Locale::ZhCn
        );
        assert_eq!(
            Locale::from_preferred_tags(["pt-BR", "zh_Hant_TW.UTF-8", "ja-JP"]),
            Locale::ZhTw
        );
        assert_eq!(
            Locale::from_preferred_tags(["es-ES", "ja_JP.UTF-8", "zh-CN"]),
            Locale::JaJp
        );
        assert_eq!(
            Locale::from_preferred_tags(["pt-BR", "ko-KR"]),
            Locale::KoKr
        );
        assert_eq!(
            Locale::from_preferred_tags(["it-IT", "en-GB", "zh-CN"]),
            Locale::EnUs
        );
        assert_eq!(
            Locale::from_preferred_tags(["es-ES", "pt-BR"]),
            Locale::EnUs
        );
        assert_eq!(
            Locale::from_preferred_tags(std::iter::empty::<&str>()),
            Locale::EnUs
        );
    }

    #[test]
    fn from_system_and_resolve_tag_or_system_honor_unbound_locale_override() {
        use std::sync::Mutex;

        static ENV_LOCK: Mutex<()> = Mutex::new(());
        struct EnvGuard(Option<String>);
        impl EnvGuard {
            fn set(val: &str) -> Self {
                let prev = std::env::var("UNBOUND_LOCALE").ok();
                // SAFETY: 测试内通过互斥锁串行化环境变量写入，并在 Drop 时恢复原值。
                unsafe {
                    std::env::set_var("UNBOUND_LOCALE", val);
                }
                Self(prev)
            }
        }
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                match &self.0 {
                    Some(prev) => {
                        // SAFETY: 还原测试前环境变量状态。
                        unsafe {
                            std::env::set_var("UNBOUND_LOCALE", prev);
                        }
                    }
                    None => {
                        // SAFETY: 清理测试写入的环境变量。
                        unsafe {
                            std::env::remove_var("UNBOUND_LOCALE");
                        }
                    }
                }
            }
        }

        let _lock = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _guard = EnvGuard::set("sv-SE:zh_CN.UTF-8");

        assert_eq!(AUTO_LOCALE_TAG, "auto");
        assert_eq!(Locale::from_system(), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("fr-FR"), Locale::FrFr);
        assert_eq!(Locale::resolve_tag_or_system(AUTO_LOCALE_TAG), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("AUTO"), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("system"), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("  System  "), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system(""), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("   "), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("ja-JP"), Locale::JaJp);
        assert_eq!(Locale::resolve_tag_or_system("en-US"), Locale::EnUs);
    }

    #[test]
    fn builtin_widget_i18n_auto_injects_and_respects_caller_override() {
        let default_pp = unbound_widgets::PathPickerDesc::directory("C:/App");
        assert!(!default_pp.has_custom_labels());
        let custom_pp = unbound_widgets::PathPickerDesc::directory("C:/App").with_labels(
            unbound_widgets::PathPickerLabels {
                browse_label: "Pick...".to_owned(),
                ..unbound_widgets::PathPickerLabels::default()
            },
        );
        assert!(custom_pp.has_custom_labels());
        assert_eq!(custom_pp.effective_browse_label(), "Pick...");

        assert_eq!(
            unbound_widgets::PathPickerLabels::for_locale(Locale::DeDe).browse_label,
            "Durchsuchen..."
        );
        assert_eq!(
            unbound_widgets::PathPickerLabels::for_locale(Locale::FrFr).browse_label,
            "Parcourir..."
        );
        assert_eq!(
            unbound_widgets::BuiltinWidgetLabels::for_locale(Locale::ZhCn).cancel,
            "取消" // lang-ok: zh-CN i18n test assertion
        );
        assert_eq!(
            unbound_widgets::WindowCaptionLabels::for_locale(Locale::ZhCn).close,
            "关闭窗口" // lang-ok: zh-CN i18n test assertion
        );

        let tb = unbound_widgets::TitleBarDesc::new("Demo");
        assert!(!tb.has_custom_caption_labels());
        let tb_custom = tb.caption_labels(unbound_widgets::WindowCaptionLabels::new().close("X"));
        assert!(tb_custom.has_custom_caption_labels());

        let cb = unbound_widgets::CopyButtonDesc::new(unbound_math::Rect::ZERO);
        assert!(!cb.has_custom_labels());
        let cb_loc = cb.with_locale(Locale::JaJp);
        assert!(cb_loc.has_custom_labels());
        assert_eq!(cb_loc.label, "コピー"); // lang-ok: ja-JP locale test assertion

        let sf = unbound_widgets::SchemaFormDesc::new(unbound_math::Rect::ZERO, Vec::new());
        assert!(!sf.has_custom_inheritance_labels());
        let sf_loc = sf.with_locale(Locale::ZhCn);
        assert!(sf_loc.has_custom_inheritance_labels());
        assert_eq!(sf_loc.inheritance_labels.overridden, "已覆写"); // lang-ok: zh-CN i18n test assertion

        let pf = unbound_widgets::PerfStatusBarItemDesc::new(
            unbound_widgets::PerformanceSnapshot::default(),
        );
        assert!(!pf.has_custom_labels());
        let pf_loc = pf.with_locale(Locale::DeDe);
        assert!(pf_loc.has_custom_labels());
        assert_eq!(pf_loc.labels.title, "Leistungsmonitor");

        let ad = unbound_widgets::AlertDialogDesc::new(unbound_math::Rect::ZERO, "T");
        assert!(!ad.has_custom_actions());
        let ad_loc = ad.with_locale(Locale::FrFr);
        assert!(ad_loc.has_custom_actions());
        assert_eq!(ad_loc.cancel_label, "Annuler");
        assert_eq!(ad_loc.confirm_label, "Confirmer");

        let pc = unbound_widgets::PopconfirmDesc::new(unbound_math::Rect::ZERO, "T");
        assert!(!pc.has_custom_actions());
        let pc_loc = pc.with_locale(Locale::KoKr);
        assert!(pc_loc.has_custom_actions());
        assert_eq!(pc_loc.cancel_label, "취소"); // lang-ok: ko-KR locale test assertion
    }

    #[test]
    fn drag_hud_labels_cover_all_locales_non_empty_and_preserve_placeholders() {
        for locale in Locale::ALL {
            let l = drag_hud_labels(locale);
            for field in [
                &l.drop_blocked,
                &l.external_drop_blocked,
                &l.blocked_by_process,
                &l.import_blocked,
                &l.effect_drag,
                &l.effect_copy,
                &l.effect_move,
                &l.effect_link,
                &l.single_item,
                &l.multiple_items,
                &l.to_target,
                &l.to_process,
                &l.hold_to_confirm,
                &l.ready_to_drop,
                &l.import_named,
                &l.import_single_file,
                &l.import_multiple_files,
                &l.elevated_generic_primary,
                &l.elevated_generic_secondary,
                &l.default_tab_intent,
                &l.blocked_tab_intent,
                &l.copy_badge,
                &l.hint_unpinned,
                &l.hint_singleton_copy_blocked,
                &l.hint_alt_nest,
                &l.hint_ctrl_copy,
                &l.hint_level_step,
                &l.hint_esc_cancel,
                &l.import_folder_named,
                &l.import_single_folder,
                &l.import_multiple_folders,
                &l.import_file_named,
                &l.import_mixed_entries,
                &l.import_named_more,
                &l.import_text_preview,
                &l.import_text_generic,
                &l.import_url_preview,
                &l.import_url_generic,
                &l.import_image_sized,
                &l.import_image_generic,
                &l.import_unknown_items,
            ] {
                assert!(
                    !field.trim().is_empty(),
                    "drag_hud_labels({locale:?}) must not contain empty fields"
                );
            }
            assert!(l.blocked_by_process.contains("{process}"));
            assert!(l.multiple_items.contains("{count}"));
            assert!(l.to_target.contains("{target}"));
            assert!(l.to_process.contains("{process}"));
            assert!(l.import_named.contains("{name}"));
            assert!(l.import_multiple_files.contains("{count}"));
            assert!(l.blocked_tab_intent.contains("{intent}"));
            assert!(l.import_folder_named.contains("{name}"));
            assert!(l.import_multiple_folders.contains("{count}"));
            assert!(l.import_file_named.contains("{name}"));
            assert!(l.import_mixed_entries.contains("{folders}"));
            assert!(l.import_mixed_entries.contains("{files}"));
            assert!(l.import_named_more.contains("{name}"));
            assert!(l.import_named_more.contains("{rest}"));
            assert!(l.import_text_preview.contains("{preview}"));
            assert!(l.import_url_preview.contains("{url}"));
            assert!(l.import_image_sized.contains("{width}"));
            assert!(l.import_image_sized.contains("{height}"));
            assert!(l.import_unknown_items.contains("{count}"));
        }
    }

    #[test]
    fn path_picker_labels_cover_all_locales_drop_guidance_and_rejections() {
        for locale in Locale::ALL {
            let l = path_picker_labels(locale);
            for field in [
                &l.placeholder_directory,
                &l.placeholder_file,
                &l.placeholder_save_file,
                &l.browse_label,
                &l.browse_tooltip,
                &l.error_empty,
                &l.error_control_character,
                &l.error_invalid_character,
                &l.error_trailing_dot_or_space,
                &l.error_reserved_device_name,
                &l.drop_standby_directory,
                &l.drop_standby_file,
                &l.drop_standby_save_file,
                &l.drop_release_directory,
                &l.drop_release_file,
                &l.drop_release_save_file,
                &l.drop_reject_multiple_directory,
                &l.drop_reject_multiple_file,
                &l.drop_reject_requires_directory,
                &l.drop_reject_requires_file,
                &l.drop_reject_unsupported_extension,
                &l.drop_reject_non_local,
            ] {
                assert!(
                    !field.trim().is_empty(),
                    "path_picker_labels({locale:?}) must not contain empty fields"
                );
            }
            assert!(
                l.drop_reject_unsupported_extension.contains("{extensions}"),
                "path_picker_labels({locale:?}) must keep {{extensions}} placeholder"
            );
            let formatted = l.format_drop_rejection(
                unbound_widgets::PathPickerMode::File,
                &unbound_widgets::PathPickerDropRejection::UnsupportedExtension(vec![
                    "png".to_owned(),
                    "jpg".to_owned(),
                ]),
            );
            assert!(formatted.contains(".png, .jpg"));
        }
    }

    #[test]
    fn i18n_bundle_missing_key_honors_policy_and_records_count() {
        let _policy_lock = test_support::MissingKeyPolicyGuardLock::acquire();

        let mut bundle = I18nBundle::with_locale(Locale::ZhCn);
        bundle.register_locale("en-US", &[("greeting", "Hello, {name}!")]);

        // Hit via fallback under StrictMissingKeyGuard::enter() must not panic or increment count.
        let before = unbound_i18n::missing_key_count();
        {
            let _strict = unbound_i18n::StrictMissingKeyGuard::enter();
            assert_eq!(bundle.t("greeting"), "Hello, {name}!");
            assert_eq!(bundle.format("greeting", &[("name", "Bob")]), "Hello, Bob!");
            assert_eq!(bundle.lookup("missing.probe"), None);
        }
        assert_eq!(unbound_i18n::missing_key_count(), before);

        // FallbackToKey returns key and increments missing_key_count.
        {
            let _guard = unbound_i18n::StrictMissingKeyGuard::with_policy(
                unbound_i18n::MissingKeyPolicy::FallbackToKey,
            );
            assert_eq!(bundle.t("toast.missing.key"), "toast.missing.key");
        }
        assert!(unbound_i18n::missing_key_count() > before);

        // FallbackToPlaceholder returns MISSING_KEY_PLACEHOLDER and increments count.
        let before_placeholder = unbound_i18n::missing_key_count();
        {
            let _guard = unbound_i18n::StrictMissingKeyGuard::with_policy(
                unbound_i18n::MissingKeyPolicy::FallbackToPlaceholder,
            );
            assert_eq!(
                bundle.t("toast.missing.key"),
                unbound_i18n::MISSING_KEY_PLACEHOLDER
            );
            assert_eq!(
                bundle.t_ns("nav", "missing.item"),
                unbound_i18n::MISSING_KEY_PLACEHOLDER
            );
        }
        assert!(unbound_i18n::missing_key_count() >= before_placeholder + 2);
    }

    #[test]
    #[should_panic(expected = "toast.missing.strict_key")]
    fn i18n_bundle_t_panics_on_missing_key_under_strict_guard() {
        let _policy_lock = test_support::MissingKeyPolicyGuardLock::acquire();
        let _strict = unbound_i18n::StrictMissingKeyGuard::enter();
        let bundle = I18nBundle::with_locale(Locale::EnUs);
        let _ = bundle.t("toast.missing.strict_key");
    }
}
