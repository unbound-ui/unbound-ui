//! lang-allow: i18n 单元测试样例包含简繁中日韩多语种译文
//! 纯数据多语种本地化文本值类型（[`LocalizedText`]）。
//!
//! 零 UI / 平台依赖，作为全仓唯一 `LocalizedText` 真相源。
//! 生产环境严禁实现 `From<&str>` / `From<String>`，避免单语字符串隐式泄漏为多语种展示文案。

use std::collections::BTreeMap;

use crate::locale::Locale;
use crate::tag::{normalize_bcp47_tag_stack, same_script_zh_alias};

/// 纯数据多语种本地化文本值类型（必含英文回退，支持任意 BCP-47 标签扩展）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct LocalizedText {
    /// 必选英文回退文本（`en-US`）。
    en: String,
    /// 按规范化 BCP-47 语种标签（小写连字符）索引的译文表。
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "BTreeMap::is_empty")
    )]
    translations: BTreeMap<String, String>,
}

impl LocalizedText {
    /// 创建仅含英文回退文本的 [`LocalizedText`]。
    #[must_use]
    pub fn new(en: impl Into<String>) -> Self {
        Self {
            en: en.into(),
            translations: BTreeMap::new(),
        }
    }

    /// 为任意 BCP-47 语种标签附加或覆盖译文。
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

    /// [`Self::with_translation`] 的别名，方便既有调用迁移。
    #[must_use]
    pub fn with_tag(self, tag: impl AsRef<str>, text: impl Into<String>) -> Self {
        self.with_translation(tag, text)
    }

    /// 从 BCP-47 语种标签键值对构造 [`LocalizedText`]。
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

    /// [`Self::from_map`] 的别名，方便既有调用迁移。
    #[must_use]
    pub fn from_tag_map<I, K, V>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<String>,
    {
        Self::from_map(entries)
    }

    /// 返回必选英文回退文本。
    #[must_use]
    pub fn en(&self) -> &str {
        self.en.as_str()
    }

    /// 按内置 [`Locale`] 解析本地化文本（高频渲染热路径，零堆分配）。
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
        // 非中文语种允许回退至主语言前缀（例如 `fr-fr` → `fr`）；中文严格禁止跨简繁回退。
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

    /// 按 BCP-47 语种标签解析本地化文本（常规标签零堆分配）。
    ///
    /// 回退顺序严格遵循：
    /// 1. 精确匹配规范化标签；
    /// 2. 同文字中文别名（`zh-hk`/`zh-mo`/`zh-hant*` → `zh-tw`；`zh`/`zh-sg`/`zh-hans*` → `zh-cn`）；
    /// 3. 主语种前缀（例如 `fr-ca` → `fr`；严格禁止 `zh-TW` 跨简繁回退 `zh`/`zh-CN`）；
    /// 4. 缺失或为空时确定性回退至英文。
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
        // 回退至主语种前缀；中文严格禁止跨简繁回退（例如 `zh-tw` 不得回退 `zh` 或 `zh-cn`）。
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

    /// 按确定性顺序迭代全部非空已注册语种文本（英文优先，其后按标签字典序）。
    pub fn all_texts(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.en.as_str())
            .chain(self.translations.values().map(String::as_str))
            .filter(|s| !s.is_empty())
    }

    /// 判断是否所有语种文本均为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all_texts().next().is_none()
    }

    /// 返回只读译文映射表（不含英文主槽位）。
    #[must_use]
    pub const fn translations(&self) -> &BTreeMap<String, String> {
        &self.translations
    }

    /// 返回指定规范化 BCP-47 语种标签的显式非空译文（不回退至英文，常规标签零堆分配）。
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

// 生产环境严禁实现 `From<&str>` / `From<String>`，仅在单元测试中保留便捷构造。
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
        // 核心红线：zh-TW 缺失时严禁回退 zh-CN 或 zh，必须直退英文。
        assert_eq!(text.resolve(Locale::ZhTw), "Settings");
        assert_eq!(text.resolve_tag("zh-HK"), "Settings");
        assert_eq!(text.resolve_tag("zh-Hant-TW"), "Settings");
        // 同脚本别名正常命中。
        assert_eq!(text.resolve_tag("zh-Hans"), "设置");
        assert_eq!(text.resolve_tag("zh-SG"), "设置");
        // 非中文主语种前缀回退。
        assert_eq!(text.resolve_tag("fr-CA"), "Paramètres");
        // C/POSIX 与畸形标签过滤后直退英文。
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
