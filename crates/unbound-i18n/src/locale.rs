//! lang-allow: 内置语言区域预设与语言自称展示名
//! 引擎级标准语言区域预设与全局激活语种单一原子真相源。

use std::sync::atomic::{AtomicU8, Ordering};

use crate::direction::LayoutDirection;
use crate::tag::{normalize_bcp47_tag_stack, same_script_zh_alias};

/// 「跟随系统语言」哨兵标签（用于配置存储与设置模块首选项）。
pub const AUTO_LOCALE_TAG: &str = "auto";

/// 内置标准 7 语言区域预设（默认 `EnUs`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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

#[cfg(windows)]
fn detect_windows_user_locale() -> Option<Locale> {
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }
    let mut buf = [0u16; 85];
    // SAFETY: 传入有效可写缓冲区及长度，Windows API 返回写入的含终止符字符数。
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 1 {
        return None;
    }
    let clamped_len = (len as usize).min(buf.len()).saturating_sub(1);
    let raw = String::from_utf16_lossy(&buf[..clamped_len]);
    Locale::match_supported_tag(&raw)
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

    /// 小写规范化 BCP-47 标签（用于零分配译文查找热路径）。
    #[must_use]
    pub const fn normalized_tag(self) -> &'static str {
        match self {
            Self::EnUs => "en-us",
            Self::ZhCn => "zh-cn",
            Self::ZhTw => "zh-tw",
            Self::JaJp => "ja-jp",
            Self::KoKr => "ko-kr",
            Self::DeDe => "de-de",
            Self::FrFr => "fr-fr",
        }
    }

    /// 小写主语言前缀子标签（如 `"en"`、`"zh"`、`"ja"`、`"ko"`、`"de"`、`"fr"`）。
    #[must_use]
    pub const fn primary_tag(self) -> &'static str {
        match self {
            Self::EnUs => "en",
            Self::ZhCn | Self::ZhTw => "zh",
            Self::JaJp => "ja",
            Self::KoKr => "ko",
            Self::DeDe => "de",
            Self::FrFr => "fr",
        }
    }

    /// 标准 BCP-47 语言标签（[`Self::tag`] 的显式别名）。
    #[must_use]
    pub const fn bcp47_tag(self) -> &'static str {
        self.tag()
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

    /// 语言自称显示名（[`Self::native_name`] 的显式别名）。
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        self.native_name()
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

    /// 当前内置语种是否为从右到左书写方向（当前 7 语种均为 LTR）。
    #[must_use]
    pub const fn is_rtl(self) -> bool {
        false
    }

    /// 当前内置语种对应的 [`LayoutDirection`]。
    #[must_use]
    pub const fn direction(self) -> LayoutDirection {
        LayoutDirection::Ltr
    }

    /// 尝试按回退链将单个语言标签匹配至内置 [`Locale`]；若不在内置范围内则返回 `None`。
    ///
    /// 回退顺序：精确匹配 → 同文字别名（`zh-hk`/`zh-mo`/`zh-hant*` → `ZhTw`；
    /// `zh`/`zh-hans*`/`zh-sg` → `ZhCn`）→ 主语言前缀（严格禁止 `zh-TW` 跨简繁回退 `zh-CN`）。
    #[must_use]
    fn match_supported_tag(tag: &str) -> Option<Self> {
        let stack = normalize_bcp47_tag_stack(tag)?;
        let lower = stack.as_str();

        // 1. 精确匹配内置 7 语种标签。
        match lower {
            "en-us" => return Some(Self::EnUs),
            "zh-cn" => return Some(Self::ZhCn),
            "zh-tw" => return Some(Self::ZhTw),
            "ja-jp" => return Some(Self::JaJp),
            "ko-kr" => return Some(Self::KoKr),
            "de-de" => return Some(Self::DeDe),
            "fr-fr" => return Some(Self::FrFr),
            _ => {}
        }

        // 2. 同文字中文别名（严格区分简繁，严禁跨简繁互退）。
        if let Some(alias) = same_script_zh_alias(lower) {
            return match alias {
                "zh-tw" => Some(Self::ZhTw),
                "zh-cn" => Some(Self::ZhCn),
                _ => None,
            };
        }
        if lower.starts_with("zh-tw-") {
            return Some(Self::ZhTw);
        }
        if lower.starts_with("zh-cn-") {
            return Some(Self::ZhCn);
        }

        // 3. 主语言前缀匹配（zh 已由同文字别名处理，避免未知 zh-* 误归）。
        let primary = lower.split('-').next().unwrap_or("");
        match primary {
            "en" => Some(Self::EnUs),
            "ja" => Some(Self::JaJp),
            "ko" => Some(Self::KoKr),
            "de" => Some(Self::DeDe),
            "fr" => Some(Self::FrFr),
            _ => None,
        }
    }

    /// 从任意 BCP-47 标签字符串解析内置 [`Locale`]（不区分大小写与 `_`/`-` 分隔符）。
    ///
    /// 遵循：精确匹配 → 同文字别名 → 主语言前缀 → [`Self::EnUs`]。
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
        // 惰性按优先级逐项探测环境变量，首个有效命中即短路返回，避免 Vec<String> 堆分配。
        if let Ok(raw) = std::env::var("UNBOUND_LOCALE") {
            let mut saw_valid_tag = false;
            for item in raw.split([':', ',', ';']) {
                if normalize_bcp47_tag_stack(item).is_some() {
                    saw_valid_tag = true;
                    if let Some(locale) = Self::match_supported_tag(item) {
                        return locale;
                    }
                }
            }
            if saw_valid_tag {
                return Self::EnUs;
            }
        }

        let mut saw_env_tag = false;
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(raw) = std::env::var(key)
                && normalize_bcp47_tag_stack(&raw).is_some()
            {
                saw_env_tag = true;
                if let Some(locale) = Self::match_supported_tag(&raw) {
                    return locale;
                }
            }
        }
        if let Ok(raw) = std::env::var("LANGUAGE") {
            for item in raw.split(':') {
                if normalize_bcp47_tag_stack(item).is_some() {
                    saw_env_tag = true;
                    if let Some(locale) = Self::match_supported_tag(item) {
                        return locale;
                    }
                }
            }
        }

        #[cfg(windows)]
        if !saw_env_tag {
            if let Some(locale) = detect_windows_user_locale() {
                return locale;
            }
        }
        #[cfg(not(windows))]
        let _ = saw_env_tag;

        Self::EnUs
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_roundtrip_and_bcp47_fallback() {
        assert_eq!(Locale::ALL.len(), 7);
        assert_eq!(AUTO_LOCALE_TAG, "auto");
        for (idx, locale) in Locale::ALL.into_iter().enumerate() {
            assert_eq!(locale.index(), idx);
            assert_eq!(Locale::from_index(idx), locale);
            assert_eq!(Locale::from_tag(locale.tag()), locale);
            assert_eq!(Locale::from_tag(locale.normalized_tag()), locale);
            assert_eq!(locale.bcp47_tag(), locale.tag());
            assert_eq!(locale.display_name(), locale.native_name());
            assert!(!locale.native_name().is_empty());
            assert!(!locale.short_label().is_empty());
            assert!(!locale.is_rtl());
            assert_eq!(locale.direction(), LayoutDirection::Ltr);
        }
        assert_eq!(Locale::from_index(99), Locale::EnUs);
        assert_eq!(Locale::from_tag("de"), Locale::DeDe);
        assert_eq!(Locale::from_tag("de_AT.UTF-8"), Locale::DeDe);
        assert_eq!(Locale::from_tag("fr"), Locale::FrFr);
        assert_eq!(Locale::from_tag("fr-CA"), Locale::FrFr);
        assert_eq!(Locale::from_tag("zh-HK"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("zh-MO"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("zh_Hant"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("zh"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh-SG"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh-Hans"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh-Hans-SG"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh-TW-x-custom"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("zh-CN-x-custom"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("C"), Locale::EnUs);
        assert_eq!(Locale::from_tag("POSIX"), Locale::EnUs);
        assert_eq!(Locale::from_tag("es-ES"), Locale::EnUs);
        assert_eq!(Locale::from_tag(""), Locale::EnUs);
        assert_eq!(Locale::from_tag("zh\0CN"), Locale::EnUs);
        assert_eq!(Locale::from_tag("---"), Locale::EnUs);
        assert_eq!(
            Locale::from_preferred_tags(["C", "es-ES", "zh_Hant_TW.UTF-8", "ja-JP"]),
            Locale::ZhTw
        );
        assert_eq!(
            Locale::from_preferred_tags(["pt-BR", "de-DE@euro"]),
            Locale::DeDe
        );
        assert_eq!(
            Locale::from_preferred_tags(["POSIX", "es-ES", "pt-BR"]),
            Locale::EnUs
        );
    }

    #[test]
    fn global_locale_roundtrip() {
        let prev = global_locale();
        set_global_locale(Locale::JaJp);
        assert_eq!(global_locale(), Locale::JaJp);
        set_global_locale(Locale::ZhTw);
        assert_eq!(global_locale(), Locale::ZhTw);
        set_global_locale(prev);
    }
}
