// lang-allow: i18n 单元测试样例包含简繁中日韩多语种译文

use std::collections::BTreeMap;

use crate::locale::Locale;
use crate::tag::{normalize_bcp47_tag_stack, same_script_zh_alias};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct LocalizedText {
    en: String,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "BTreeMap::is_empty")
    )]
    translations: BTreeMap<String, String>,
}

impl LocalizedText {
    #[must_use]
    pub fn new(en: impl Into<String>) -> Self {
        Self {
            en: en.into(),
            translations: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn with_translation(mut self, tag: impl AsRef<str>, text: impl Into<String>) -> Self {
        let Some(stack) = normalize_bcp47_tag_stack(tag.as_ref()) else {
            return self;
        };
        let value = text.into();
        match stack.as_str() {
            "en" | "en-us" => self.en = value,
            _ => {
                self.translations.insert(stack.into_string(), value);
            }
        }
        self
    }

    #[must_use]
    pub fn with_tag(self, tag: impl AsRef<str>, text: impl Into<String>) -> Self {
        self.with_translation(tag, text)
    }

    #[must_use]
    pub fn from_map<I, K, V>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<String>,
    {
        let mut text = Self::default();
        for (tag, value) in entries {
            text = text.with_translation(tag, value);
        }
        text
    }

    #[must_use]
    pub fn from_tag_map<I, K, V>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<String>,
    {
        Self::from_map(entries)
    }

    #[must_use]
    pub fn en(&self) -> &str {
        self.en.as_str()
    }

    #[must_use]
    pub fn resolve(&self, locale: Locale) -> &str {
        if locale == Locale::EnUs || self.translations.is_empty() {
            return self.en.as_str();
        }
        if let Some(found) = self
            .translations
            .get(locale.normalized_tag())
            .map(String::as_str)
            .filter(|s| !s.is_empty())
        {
            return found;
        }
        if !locale.is_zh()
            && let Some(found) = self
                .translations
                .get(locale.primary_tag())
                .map(String::as_str)
                .filter(|s| !s.is_empty())
        {
            return found;
        }
        self.en.as_str()
    }

    #[must_use]
    pub fn resolve_tag(&self, tag: &str) -> &str {
        if self.translations.is_empty() {
            return self.en.as_str();
        }
        let Some(stack) = normalize_bcp47_tag_stack(tag) else {
            return self.en.as_str();
        };
        let normalized = stack.as_str();
        if normalized == "en" || normalized == "en-us" {
            return self.en.as_str();
        }
        if let Some(found) = self
            .translations
            .get(normalized)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
        {
            return found;
        }
        if let Some(alias_key) = same_script_zh_alias(normalized)
            && let Some(found) = self
                .translations
                .get(alias_key)
                .map(String::as_str)
                .filter(|s| !s.is_empty())
        {
            return found;
        }
        if let Some((primary, _)) = normalized.split_once('-')
            && primary != "zh"
            && let Some(found) = self
                .translations
                .get(primary)
                .map(String::as_str)
                .filter(|s| !s.is_empty())
        {
            return found;
        }
        self.en.as_str()
    }

    pub fn all_texts(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.en.as_str())
            .chain(self.translations.values().map(String::as_str))
            .filter(|s| !s.is_empty())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all_texts().next().is_none()
    }

    #[must_use]
    pub const fn translations(&self) -> &BTreeMap<String, String> {
        &self.translations
    }

    #[must_use]
    pub fn explicit_translation(&self, tag: &str) -> Option<&str> {
        let stack = normalize_bcp47_tag_stack(tag)?;
        match stack.as_str() {
            "en" | "en-us" => (!self.en.trim().is_empty()).then_some(self.en.as_str()),
            normalized => self
                .translations
                .get(normalized)
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty()),
        }
    }
}

#[cfg(test)]
impl From<&str> for LocalizedText {
    fn from(en: &str) -> Self {
        Self::new(en)
    }
}

#[cfg(test)]
impl From<String> for LocalizedText {
    fn from(en: String) -> Self {
        Self::new(en)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_exact_same_script_primary_and_never_crosses_zh_scripts() {
        let text = LocalizedText::new("Settings")
            .with_translation("zh-CN", "设置")
            .with_translation("zh", "通用设置")
            .with_translation("fr", "Paramètres");

        assert_eq!(text.resolve(Locale::EnUs), "Settings");
        assert_eq!(text.resolve(Locale::ZhCn), "设置");
        assert_eq!(text.resolve(Locale::FrFr), "Paramètres");
        assert_eq!(text.resolve(Locale::ZhTw), "Settings");
        assert_eq!(text.resolve_tag("zh-HK"), "Settings");
        assert_eq!(text.resolve_tag("zh-Hant-TW"), "Settings");
        assert_eq!(text.resolve_tag("zh-Hans"), "设置");
        assert_eq!(text.resolve_tag("zh-SG"), "设置");
        assert_eq!(text.resolve_tag("fr-CA"), "Paramètres");
        assert_eq!(text.resolve_tag("C"), "Settings");
        assert_eq!(text.resolve_tag("POSIX"), "Settings");
        assert_eq!(text.resolve_tag("zh\0CN"), "Settings");
        assert_eq!(text.resolve_tag("---"), "Settings");
    }

    #[test]
    fn zh_tw_alias_resolution_and_from_map() {
        let text = LocalizedText::from_map([
            ("en-US", "Save"),
            ("zh-TW", "儲存"),
            ("ja_JP.UTF-8", "保存"),
            ("C", "Ignored"),
            ("zh\0CN", "Ignored"),
        ]);
        assert_eq!(text.en(), "Save");
        assert_eq!(text.resolve_tag("zh-HK"), "儲存");
        assert_eq!(text.resolve_tag("zh-MO"), "儲存");
        assert_eq!(text.resolve_tag("zh-Hant"), "儲存");
        assert_eq!(text.resolve(Locale::ZhCn), "Save");
        assert_eq!(text.resolve(Locale::JaJp), "保存");
        assert_eq!(text.explicit_translation("zh-TW"), Some("儲存"));
        assert_eq!(text.explicit_translation("zh-CN"), None);
        assert_eq!(text.explicit_translation("C"), None);
        assert_eq!(text.all_texts().count(), 3);
        assert!(!text.is_empty());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_roundtrip_preserves_localized_text() {
        let original = LocalizedText::new("Open")
            .with_translation("zh-CN", "打开")
            .with_translation("zh-TW", "開啟");
        let json = serde_json::to_string(&original).expect("serialize");
        let decoded: LocalizedText = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, original);

        let en_only = LocalizedText::new("Only");
        let json_en = serde_json::to_string(&en_only).expect("serialize");
        assert!(!json_en.contains("translations"));
    }
}
