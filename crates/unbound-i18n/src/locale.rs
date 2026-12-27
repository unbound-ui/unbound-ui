use std::sync::atomic::{AtomicU8, Ordering};

use crate::direction::LayoutDirection;
use crate::tag::{normalize_bcp47_tag_stack, same_script_zh_alias};

pub const AUTO_LOCALE_TAG: &str = "auto";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
pub enum Locale {
    #[default]
    EnUs = 0,
    ZhCn = 1,
    ZhTw = 2,
    JaJp = 3,
    KoKr = 4,
    DeDe = 5,
    FrFr = 6,
}

static GLOBAL_LOCALE: AtomicU8 = AtomicU8::new(0);

#[must_use]
pub fn global_locale() -> Locale {
    Locale::from_index(GLOBAL_LOCALE.load(Ordering::Relaxed) as usize)
}

pub fn set_global_locale(locale: Locale) {
    GLOBAL_LOCALE.store(locale as u8, Ordering::Relaxed);
}

#[must_use]
pub fn resolve_system_locale() -> Locale {
    Locale::from_system()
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
    pub const ALL: [Self; 7] = [
        Self::EnUs,
        Self::ZhCn,
        Self::ZhTw,
        Self::JaJp,
        Self::KoKr,
        Self::DeDe,
        Self::FrFr,
    ];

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

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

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

    #[must_use]
    pub const fn bcp47_tag(self) -> &'static str {
        self.tag()
    }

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

    #[must_use]
    pub const fn display_name(self) -> &'static str {
        self.native_name()
    }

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

    #[must_use]
    pub const fn is_rtl(self) -> bool {
        false
    }

    #[must_use]
    pub const fn direction(self) -> LayoutDirection {
        LayoutDirection::Ltr
    }

    #[must_use]
    fn match_supported_tag(tag: &str) -> Option<Self> {
        let stack = normalize_bcp47_tag_stack(tag)?;
        let lower = stack.as_str();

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

    #[must_use]
    pub fn from_tag(tag: &str) -> Self {
        Self::match_supported_tag(tag).unwrap_or(Self::EnUs)
    }

    #[must_use]
    pub fn from_preferred_tags<'a>(tags: impl IntoIterator<Item = &'a str>) -> Self {
        for raw in tags {
            if let Some(locale) = Self::match_supported_tag(raw) {
                return locale;
            }
        }
        Self::EnUs
    }

    #[must_use]
    pub fn from_system() -> Self {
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

    #[must_use]
    pub fn resolve_tag_with_system(tag: &str, system_locale: Self) -> Self {
        let trimmed = tag.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case(AUTO_LOCALE_TAG)
            || trimmed.eq_ignore_ascii_case("system")
        {
            system_locale
        } else {
            Self::from_tag(trimmed)
        }
    }

    #[must_use]
    pub fn resolve_tag_or_system(tag: &str) -> Self {
        Self::resolve_tag_with_system(tag, Self::from_system())
    }

    #[must_use]
    pub const fn is_zh(self) -> bool {
        matches!(self, Self::ZhCn | Self::ZhTw)
    }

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
