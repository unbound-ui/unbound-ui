//! lang-allow: 内置语言区域预设与语言自称展示名
//! 引擎级标准语言区域预设与全局激活语种读写接口。
//!
//! 下沉至 `unbound-theme` 公共底层 crate，供 `unbound-widgets`、`unbound-app`、
//! `unbound-settings`、`unbound-devtools` 及下游桌面应用共享同一语种单一事实源，
//! 避免各层重复维护语言枚举或循环依赖。

use std::sync::atomic::{AtomicU8, Ordering};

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
    /// 德语（德国，`de-DE`）。
    DeDe = 5,
    /// 法语（法国，`fr-FR`）。
    FrFr = 6,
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

/// 将原始区域字符串剥离编码/修饰符并规范化为小写连字符形式，过滤 `C`/`POSIX`。
fn normalize_raw_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = match trimmed.find(['.', '@']) {
        Some(idx) => trimmed[..idx].trim(),
        None => trimmed,
    };
    if base.is_empty() || base.eq_ignore_ascii_case("c") || base.eq_ignore_ascii_case("posix") {
        return None;
    }
    let normalized = base
        .split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-");
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

/// 零重依赖读取当前进程环境与操作系统的首选语言标签列表。
fn detect_system_locale_tags() -> Vec<String> {
    if let Ok(raw) = std::env::var("UNBOUND_LOCALE") {
        let mut out = Vec::new();
        for item in raw.split([':', ',', ';']) {
            if let Some(tag) = normalize_raw_tag(item) {
                out.push(tag);
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    let mut out = Vec::new();
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(raw) = std::env::var(key)
            && let Some(tag) = normalize_raw_tag(&raw)
        {
            out.push(tag);
        }
    }
    if let Ok(raw) = std::env::var("LANGUAGE") {
        for item in raw.split(':') {
            if let Some(tag) = normalize_raw_tag(item) {
                out.push(tag);
            }
        }
    }

    #[cfg(windows)]
    if out.is_empty()
        && let Some(tag) = detect_windows_user_locale()
    {
        out.push(tag);
    }

    out
}

#[cfg(windows)]
fn detect_windows_user_locale() -> Option<String> {
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }
    let mut buf = [0u16; 85];
    // SAFETY: 传入有效可写缓冲区及长度，Windows API 返回写入的含终止符字符数。
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 1 {
        return None;
    }
    let slice = &buf[..(len as usize).saturating_sub(1)];
    let raw = String::from_utf16_lossy(slice);
    normalize_raw_tag(&raw)
}

impl Locale {
    /// 全部内置预设语言列表（顺序：`English`、`简体中文`、`繁體中文`、`日本語`、`한국어`、`Deutsch`、`Français`）。
    pub const ALL: [Self; 7] = [
        Self::EnUs,
        Self::ZhCn,
        Self::ZhTw,
        Self::JaJp,
        Self::KoKr,
        Self::DeDe,
        Self::FrFr,
    ];

    /// 按索引还原 [`Locale`]，超出范围时回退至默认 [`Self::EnUs`]。
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::ZhCn,
            2 => Self::ZhTw,
            3 => Self::JaJp,
            4 => Self::KoKr,
            5 => Self::DeDe,
            6 => Self::FrFr,
            _ => Self::EnUs,
        }
    }

    /// 预设语言在 [`Self::ALL`] 中的稳定索引。
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// 标准 BCP-47 语言标签（如 `"en-US"`、`"zh-CN"`、`"zh-TW"`、`"ja-JP"`、`"ko-KR"`、`"de-DE"`、`"fr-FR"`）。
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::JaJp => "ja-JP",
            Self::KoKr => "ko-KR",
            Self::DeDe => "de-DE",
            Self::FrFr => "fr-FR",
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
            Self::DeDe => "Deutsch",
            Self::FrFr => "Français",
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
            Self::DeDe => "DE",
            Self::FrFr => "FR",
        }
    }

    /// 尝试将单个语言标签匹配至内置支持的 [`Locale`]；若标签不在内置语种范围内则返回 `None`。
    #[must_use]
    fn match_supported_tag(tag: &str) -> Option<Self> {
        let lower = normalize_raw_tag(tag)?;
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
        } else if lower == "de" || lower.starts_with("de-") {
            Some(Self::DeDe)
        } else if lower == "fr" || lower.starts_with("fr-") {
            Some(Self::FrFr)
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
    /// `ko*` 映射至 [`Self::KoKr`]，`de*` 映射至 [`Self::DeDe`]，
    /// `fr*` 映射至 [`Self::FrFr`]，其余未知标签统一回退至 [`Self::EnUs`]。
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
        let preferred = detect_system_locale_tags();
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
            Self::ZhCn | Self::ZhTw | Self::JaJp | Self::KoKr | Self::DeDe | Self::FrFr => {
                Self::EnUs
            }
        }
    }

    /// 双语内联选择辅助方法：中文（简/繁）返回 `zh`，其余语种回退返回 `en`。
    #[must_use]
    pub const fn pick<'a>(self, en: &'a str, zh: &'a str) -> &'a str {
        match self {
            Self::ZhCn | Self::ZhTw => zh,
            Self::EnUs | Self::JaJp | Self::KoKr | Self::DeDe | Self::FrFr => en,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_roundtrip_and_bcp47_fallback() {
        for (idx, locale) in Locale::ALL.into_iter().enumerate() {
            assert_eq!(locale.index(), idx);
            assert_eq!(Locale::from_index(idx), locale);
            assert_eq!(Locale::from_tag(locale.tag()), locale);
            assert!(!locale.native_name().is_empty());
            assert!(!locale.short_label().is_empty());
        }
        assert_eq!(Locale::from_index(99), Locale::EnUs);
        assert_eq!(Locale::from_tag("de"), Locale::DeDe);
        assert_eq!(Locale::from_tag("de_AT"), Locale::DeDe);
        assert_eq!(Locale::from_tag("fr"), Locale::FrFr);
        assert_eq!(Locale::from_tag("fr-CA"), Locale::FrFr);
        assert_eq!(Locale::from_tag("es-ES"), Locale::EnUs);
        assert_eq!(Locale::from_tag(""), Locale::EnUs);
        assert_eq!(
            Locale::from_preferred_tags(["es-ES", "zh_Hant_TW.UTF-8", "ja-JP"]),
            Locale::ZhTw
        );
        assert_eq!(
            Locale::from_preferred_tags(["pt-BR", "de-DE"]),
            Locale::DeDe
        );
        assert_eq!(
            Locale::from_preferred_tags(["es-ES", "pt-BR"]),
            Locale::EnUs
        );
    }
}
