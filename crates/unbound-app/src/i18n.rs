//! 国际化、区域格式设置与 RTL 书写方向支持（S5.5）。
//! lang-allow: i18n 词条与区域格式数据，中文是翻译内容本身
//!
//! 提供引擎级原生多语言与本地化支持：
//! - [`Locale`]：标准常用语言预设（默认 `English` `en-US` 与 `简体中文` `zh-CN` 等）。
//! - [`I18nBundle`]：零外部重型依赖的轻量级词条资源包，支持回退链、命名空间、参数插值（`{name}` / `{{name}}`）、单复数选择、数字千分位与日期本地化格式，以及 RTL 布局方向推导。
//! - 全局与上下文级绑定：支持通过 [`global_locale`] / [`set_global_locale`] 或 `AppContext::i18n` 在声明式视图与自举外壳中无缝读取当前激活语言。

use std::sync::atomic::{AtomicU8, Ordering};

use rustc_hash::FxHashMap;

/// 「跟随系统语言」哨兵标签（用于配置存储与设置模块首选项）。
pub const AUTO_LOCALE_TAG: &str = "auto";

/// 内置标准语言区域预设（默认 `English`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Locale {
    /// 英语（美国，`en-US`）—— 默认语言。
    #[default]
    EnUs = 0,
    /// 简体中文（中国大陆，`zh-CN`）。
    ZhCn = 1,
    /// 繁体中文（台湾，`zh-TW`）。
    ZhTw = 2,
    /// 日语（日本，`ja-JP`）。
    JaJp = 3,
    /// 韩语（韩国，`ko-KR`）。
    KoKr = 4,
}

static GLOBAL_LOCALE: AtomicU8 = AtomicU8::new(0);

/// 获取全局当前激活的标准语言区域。
#[must_use]
pub fn global_locale() -> Locale {
    Locale::from_index(GLOBAL_LOCALE.load(Ordering::Relaxed) as usize)
}

/// 设置全局当前激活的标准语言区域。
pub fn set_global_locale(locale: Locale) {
    GLOBAL_LOCALE.store(locale as u8, Ordering::Relaxed);
}

impl Locale {
    /// 全部内置预设语言列表（顺序：`English`、`简体中文`、`繁體中文`、`日本語`、`한국어`）。
    pub const ALL: [Self; 5] = [Self::EnUs, Self::ZhCn, Self::ZhTw, Self::JaJp, Self::KoKr];

    /// 按索引还原 [`Locale`]，超出范围时回退至默认 [`Self::EnUs`]。
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::ZhCn,
            2 => Self::ZhTw,
            3 => Self::JaJp,
            4 => Self::KoKr,
            _ => Self::EnUs,
        }
    }

    /// 预设语言在 [`Self::ALL`] 中的稳定索引。
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// 标准 BCP-47 语言标签（如 `"en-US"`、`"zh-CN"`、`"zh-TW"`、`"ja-JP"`、`"ko-KR"`）。
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::JaJp => "ja-JP",
            Self::KoKr => "ko-KR",
        }
    }

    /// 语言自称显示名（用于标题栏语言下拉选择器与设置项）。
    #[must_use]
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::EnUs => "English",
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::JaJp => "日本語",
            Self::KoKr => "한국어",
        }
    }

    /// 紧凑短标签（用于窄标题栏胶囊显示）。
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::EnUs => "EN",
            Self::ZhCn => "中文",
            Self::ZhTw => "繁中",
            Self::JaJp => "JA",
            Self::KoKr => "KO",
        }
    }

    /// 尝试将单个语言标签匹配至内置支持的 [`Locale`]；若标签不在内置 5 语种范围内则返回 `None`。
    #[must_use]
    fn match_supported_tag(tag: &str) -> Option<Self> {
        let normalized = unbound_platform::normalize_locale_tag(tag)?;
        let lower = normalized.to_ascii_lowercase();
        if lower.starts_with("zh-hant")
            || lower.starts_with("zh-tw")
            || lower.starts_with("zh-hk")
            || lower.starts_with("zh-mo")
        {
            Some(Self::ZhTw)
        } else if lower == "zh" || lower.starts_with("zh-") {
            Some(Self::ZhCn)
        } else if lower == "ja" || lower.starts_with("ja-") {
            Some(Self::JaJp)
        } else if lower == "ko" || lower.starts_with("ko-") {
            Some(Self::KoKr)
        } else if lower == "en" || lower.starts_with("en-") {
            Some(Self::EnUs)
        } else {
            None
        }
    }

    /// 从任意 BCP-47 标签字符串解析内置 [`Locale`]（不区分大小写与 `_`/`-` 分隔符）。
    ///
    /// 支持 `zh-TW` / `zh-HK` / `zh-MO` / `zh-Hant` 映射至 [`Self::ZhTw`]，
    /// 其余 `zh*` 映射至 [`Self::ZhCn`]，`ja*` 映射至 [`Self::JaJp`]，
    /// `ko*` 映射至 [`Self::KoKr`]，其余未知标签统一回退至 [`Self::EnUs`]。
    #[must_use]
    pub fn from_tag(tag: &str) -> Self {
        Self::match_supported_tag(tag).unwrap_or(Self::EnUs)
    }

    /// 按偏好顺序遍历语言标签列表，返回首个命中内置支持语种的 [`Locale`]；
    /// 若列表中无匹配内置语种或列表为空，则回退至 [`Self::EnUs`]。
    #[must_use]
    pub fn from_preferred_tags<'a>(tags: impl IntoIterator<Item = &'a str>) -> Self {
        for raw in tags {
            if let Some(locale) = Self::match_supported_tag(raw) {
                return locale;
            }
        }
        Self::EnUs
    }

    /// 探测当前操作系统首选语言并映射至最匹配的内置 [`Locale`]；
    /// 无法探测或系统语言不在内置语种范围内时回退至 [`Self::EnUs`]。
    #[must_use]
    pub fn from_system() -> Self {
        let preferred = unbound_platform::system_preferred_locales();
        Self::from_preferred_tags(preferred.iter().map(String::as_str))
    }

    /// 解析配置语言标签：当 `tag` 忽略大小写等于 `"auto"`、`"system"` 或为空串时
    /// 走 [`Self::from_system`] 系统探测，其余情况按 [`Self::from_tag`] 解析。
    #[must_use]
    pub fn resolve_tag_or_system(tag: &str) -> Self {
        let trimmed = tag.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case(AUTO_LOCALE_TAG)
            || trimmed.eq_ignore_ascii_case("system")
        {
            Self::from_system()
        } else {
            Self::from_tag(trimmed)
        }
    }

    /// 是否为中文（简体中文或繁体中文）。
    #[must_use]
    pub const fn is_zh(self) -> bool {
        matches!(self, Self::ZhCn | Self::ZhTw)
    }

    /// 在英文与简体中文之间快速切换（其他语言切回英文）。
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::EnUs => Self::ZhCn,
            Self::ZhCn | Self::ZhTw | Self::JaJp | Self::KoKr => Self::EnUs,
        }
    }

    /// 双语内联选择辅助方法：中文（简/繁）返回 `zh`，其余语种回退返回 `en`。
    #[must_use]
    pub const fn pick<'a>(self, en: &'a str, zh: &'a str) -> &'a str {
        match self {
            Self::ZhCn | Self::ZhTw => zh,
            Self::EnUs | Self::JaJp | Self::KoKr => en,
        }
    }
}

/// 当前激活区域的布局阅读方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LayoutDirection {
    /// 从左到右（例如 `en-US`、`zh-CN`）。
    #[default]
    Ltr,
    /// 从右到左（例如 `ar-SA`、`he-IL`）。
    Rtl,
}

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
        let lower = self.active.to_ascii_lowercase();
        let lang = lower.split(['-', '_']).next().unwrap_or("");
        matches!(lang, "ar" | "he" | "fa" | "ur" | "iw")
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

    /// 按 `key` 查找原始消息模板，依次回退至 `fallback` 与 `key` 本身。
    #[must_use]
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        if let Some(val) = self.tables.get(&self.active).and_then(|m| m.get(key)) {
            return val.as_str();
        }
        if let Some(val) = self.tables.get(&self.fallback).and_then(|m| m.get(key)) {
            return val.as_str();
        }
        key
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
        let neg = value.is_sign_negative() && value != 0.0;
        let abs = value.abs();
        let raw = format!("{abs:.decimals$}");
        let (int_part, frac_part) = match raw.split_once('.') {
            Some((i, f)) => (i, Some(f)),
            None => (raw.as_str(), None),
        };
        let lower = self.active.to_ascii_lowercase();
        let (thousands_sep, decimal_sep) = if lower.starts_with("de") || lower.starts_with("fr") {
            ('.', ',')
        } else {
            (',', '.')
        };
        let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 3 + 8);
        if neg {
            grouped.push('-');
        }
        for (idx, ch) in int_part.chars().rev().enumerate() {
            if idx > 0 && idx % 3 == 0 {
                grouped.push(thousands_sep);
            }
            grouped.push(ch);
        }
        let rev_start = usize::from(neg);
        let digits_rev: String = grouped[rev_start..].chars().rev().collect();
        grouped.replace_range(rev_start.., &digits_rev);
        if let Some(frac) = frac_part {
            if !frac.is_empty() {
                grouped.push(decimal_sep);
                grouped.push_str(frac);
            }
        }
        grouped
    }

    /// 按当前激活区域格式化日历日期。
    #[must_use]
    pub fn format_date(&self, year: i32, month: u8, day: u8) -> String {
        let lower = self.active.to_ascii_lowercase();
        if lower.starts_with("zh") || lower.starts_with("ja") {
            format!("{year:04}年{month:02}月{day:02}日")
        } else if lower.starts_with("en-us") || lower == "en" {
            format!("{month:02}/{day:02}/{year:04}")
        } else {
            format!("{day:02}/{month:02}/{year:04}")
        }
    }
}

/// 返回指定语言区域的 [`unbound_widgets::PathPickerLabels`] 本地化文案集合。
#[must_use]
pub fn path_picker_labels(locale: Locale) -> unbound_widgets::PathPickerLabels {
    match locale {
        Locale::EnUs => unbound_widgets::PathPickerLabels::default(),
        Locale::ZhCn => unbound_widgets::PathPickerLabels {
            placeholder_directory: "选择文件夹...".to_owned(),
            placeholder_file: "选择文件...".to_owned(),
            placeholder_save_file: "另存为...".to_owned(),
            browse_label: "浏览...".to_owned(),
            browse_tooltip: "浏览...".to_owned(),
            error_empty: "路径不能为空".to_owned(),
            error_control_character: "路径包含控制字符".to_owned(),
            error_invalid_character: "路径包含非法字符“{ch}”".to_owned(),
            error_trailing_dot_or_space: "路径分段不能以空格或点号结尾".to_owned(),
            error_reserved_device_name: "路径包含保留设备名“{name}”".to_owned(),
        },
        Locale::ZhTw => unbound_widgets::PathPickerLabels {
            placeholder_directory: "選擇資料夾...".to_owned(),
            placeholder_file: "選擇檔案...".to_owned(),
            placeholder_save_file: "另存新檔...".to_owned(),
            browse_label: "瀏覽...".to_owned(),
            browse_tooltip: "瀏覽...".to_owned(),
            error_empty: "路徑不能為空".to_owned(),
            error_control_character: "路徑包含控制字元".to_owned(),
            error_invalid_character: "路徑包含無效字元「{ch}」".to_owned(),
            error_trailing_dot_or_space: "路徑區段不能以空白或句點結尾".to_owned(),
            error_reserved_device_name: "路徑包含保留裝置名稱「{name}」".to_owned(),
        },
        Locale::JaJp => unbound_widgets::PathPickerLabels {
            placeholder_directory: "フォルダーを選択...".to_owned(),
            placeholder_file: "ファイルを選択...".to_owned(),
            placeholder_save_file: "名前を付けて保存...".to_owned(),
            browse_label: "参照...".to_owned(),
            browse_tooltip: "参照...".to_owned(),
            error_empty: "パスを入力してください".to_owned(),
            error_control_character: "パスに制御文字が含まれています".to_owned(),
            error_invalid_character: "パスに無効な文字「{ch}」が含まれています".to_owned(),
            error_trailing_dot_or_space: "パスセグメントの末尾に空白またはピリオドは使用できません"
                .to_owned(),
            error_reserved_device_name: "パスに予約済みデバイス名「{name}」が含まれています"
                .to_owned(),
        },
        Locale::KoKr => unbound_widgets::PathPickerLabels {
            placeholder_directory: "폴더 선택...".to_owned(),
            placeholder_file: "파일 선택...".to_owned(),
            placeholder_save_file: "다른 이름으로 저장...".to_owned(),
            browse_label: "찾아보기...".to_owned(),
            browse_tooltip: "찾아보기...".to_owned(),
            error_empty: "경로는 비워 둘 수 없습니다".to_owned(),
            error_control_character: "경로에 제어 문자가 포함되어 있습니다".to_owned(),
            error_invalid_character: "경로에 잘못된 문자 '{ch}'이(가) 포함되어 있습니다".to_owned(),
            error_trailing_dot_or_space: "경로 세그먼트는 공백이나 마침표로 끝날 수 없습니다"
                .to_owned(),
            error_reserved_device_name: "경로에 예약된 장치 이름 '{name}'이(가) 포함되어 있습니다"
                .to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i18n_switches_locales_interpolates_formats_and_flips_rtl() {
        let mut bundle = I18nBundle::new("en-US");
        bundle.register_locale("en-US", &[("greeting", "Hello, {name}!"), ("save", "Save")]);
        bundle.register_locale("zh-CN", &[("greeting", "你好，{name}！")]);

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
            "你好，Alice！"
        );
        assert_eq!(bundle.t("save"), "Save"); // 回退到 en-US
        assert_eq!(bundle.format_date(2026, 11, 13), "2026年11月13日");

        bundle.set_locale("ar-SA");
        assert!(bundle.is_rtl());
        assert_eq!(bundle.direction(), LayoutDirection::Rtl);
        assert_eq!(bundle.format_date(2026, 11, 13), "13/11/2026");
    }

    #[test]
    fn bilingual_registration_and_pluralization_work_cleanly() {
        let mut bundle = I18nBundle::with_locale(Locale::EnUs);
        bundle.register_bilingual(&[
            ("items.zero", "No items selected", "未选中任何项"),
            ("items.one", "1 item selected", "已选中 1 项"),
            ("items.other", "{count} items selected", "已选中 {count} 项"),
            ("nav:home", "Home", "首页"),
        ]);

        assert_eq!(bundle.format_plural("items", 0), "No items selected");
        assert_eq!(bundle.format_plural("items", 1), "1 item selected");
        assert_eq!(bundle.format_plural("items", 5), "5 items selected");
        assert_eq!(bundle.t_ns("nav", "home"), "Home");

        bundle.set_locale_enum(Locale::ZhCn);
        assert_eq!(bundle.active_locale_enum(), Locale::ZhCn);
        assert_eq!(bundle.format_plural("items", 0), "未选中任何项");
        assert_eq!(bundle.format_plural("items", 5), "已选中 5 项");
        assert_eq!(bundle.t_ns("nav", "home"), "首页");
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
        assert_eq!(Locale::from_tag("fr-FR"), Locale::EnUs);
        assert_eq!(Locale::from_tag(""), Locale::EnUs);

        // 稳定标签与名称
        assert_eq!(Locale::ZhTw.tag(), "zh-TW");
        assert_eq!(Locale::ZhTw.native_name(), "繁體中文");
        assert_eq!(Locale::ZhTw.short_label(), "繁中");
        assert_eq!(Locale::JaJp.tag(), "ja-JP");
        assert_eq!(Locale::JaJp.native_name(), "日本語");
        assert_eq!(Locale::JaJp.short_label(), "JA");
        assert_eq!(Locale::KoKr.tag(), "ko-KR");
        assert_eq!(Locale::KoKr.native_name(), "한국어");
        assert_eq!(Locale::KoKr.short_label(), "KO");

        // 全局语言切换支持全部 5 语种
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
            Locale::from_preferred_tags(["fr-FR", "zh-CN", "en-US"]),
            Locale::ZhCn
        );
        assert_eq!(
            Locale::from_preferred_tags(["de-DE", "zh_Hant_TW.UTF-8", "ja-JP"]),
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
            Locale::from_preferred_tags(["de-DE", "en-GB", "zh-CN"]),
            Locale::EnUs
        );
        assert_eq!(
            Locale::from_preferred_tags(["fr-FR", "de-DE"]),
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
        let _guard = EnvGuard::set("fr-FR:zh_CN.UTF-8");

        assert_eq!(AUTO_LOCALE_TAG, "auto");
        assert_eq!(Locale::from_system(), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system(AUTO_LOCALE_TAG), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("AUTO"), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("system"), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("  System  "), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system(""), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("   "), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("ja-JP"), Locale::JaJp);
        assert_eq!(Locale::resolve_tag_or_system("en-US"), Locale::EnUs);
    }
}
