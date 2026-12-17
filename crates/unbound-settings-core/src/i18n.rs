//! 纯数据多语种本地化文本模型（[`LocalizedText`]）。
//!
//! 零 UI / 平台依赖，供 [`crate::schema::SettingDefinition`] 的标题、说明、
//! 搜索别名与外部弹窗表面标签作为统一多语种真相源。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 内置声明式 Schema 必须完整覆盖的 5 个标准 BCP-47 语种标签。
pub const REQUIRED_BUILTIN_LOCALES: [&str; 5] = ["en-US", "zh-CN", "zh-TW", "ja-JP", "ko-KR"];

/// 规范化 BCP-47 语种标签为小写连字符形式（例如 `"zh_CN"` → `"zh-cn"`）。
#[must_use]
pub fn normalize_bcp47_tag(tag: &str) -> String {
    tag.trim().replace('_', "-").to_ascii_lowercase()
}

/// 纯数据多语种本地化文本值类型（必含英文回退，支持任意 BCP-47 标签扩展）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalizedText {
    /// 必选英文回退文本（`en-US`）。
    en: String,
    /// 按规范化 BCP-47 语种标签（小写连字符）索引的译文表。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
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

    /// 创建包含英文与简体中文的双语 [`LocalizedText`] 便捷构造器。
    #[must_use]
    pub fn bilingual(en: impl Into<String>, zh_cn: impl Into<String>) -> Self {
        Self::new(en).with_tag("zh-CN", zh_cn)
    }

    /// 创建显式覆盖框架内置 5 语种（`en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR`）的 [`LocalizedText`]。
    #[must_use]
    pub fn five_locales(
        en: impl Into<String>,
        zh_cn: impl Into<String>,
        zh_tw: impl Into<String>,
        ja_jp: impl Into<String>,
        ko_kr: impl Into<String>,
    ) -> Self {
        Self::new(en)
            .with_tag("zh-CN", zh_cn)
            .with_tag("zh-TW", zh_tw)
            .with_tag("ja-JP", ja_jp)
            .with_tag("ko-KR", ko_kr)
    }

    /// 从 BCP-47 语种标签键值对构造 [`LocalizedText`]。
    #[must_use]
    pub fn from_tag_map<I, K, V>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<String>,
    {
        let mut text = Self::default();
        for (tag, value) in entries {
            text = text.with_tag(tag, value);
        }
        text
    }

    /// 为任意 BCP-47 语种标签附加或覆盖译文。
    #[must_use]
    pub fn with_tag(mut self, tag: impl AsRef<str>, text: impl Into<String>) -> Self {
        let normalized = normalize_bcp47_tag(tag.as_ref());
        let value = text.into();
        match normalized.as_str() {
            "en" | "en-us" => self.en = value,
            "" => {}
            _ => {
                self.translations.insert(normalized, value);
            }
        }
        self
    }

    /// 返回必选英文回退文本。
    #[must_use]
    pub fn en(&self) -> &str {
        self.en.as_str()
    }

    /// 按 BCP-47 语种标签解析本地化文本：
    /// 1. 先精确匹配规范化标签；
    /// 2. 再尝试主语种前缀（例如 `"zh-hans-cn"` → `"zh-cn"`，`"ja-jp"` → `"ja"`）；
    /// 3. 缺失或为空时确定性回退至英文。
    #[must_use]
    pub fn resolve_tag(&self, tag: &str) -> &str {
        let normalized = normalize_bcp47_tag(tag);
        if normalized.is_empty() || normalized == "en" || normalized == "en-us" {
            return self.en.as_str();
        }
        if let Some(found) = self
            .translations
            .get(&normalized)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
        {
            return found;
        }
        // 常见简繁中文标签别名归一化回退。
        let alias = match normalized.as_str() {
            "zh" | "zh-hans" | "zh-hans-cn" => Some("zh-cn"),
            "zh-hk" | "zh-mo" | "zh-hant" | "zh-hant-tw" => Some("zh-tw"),
            _ => None,
        };
        if let Some(alias_key) = alias
            && let Some(found) = self
                .translations
                .get(alias_key)
                .map(String::as_str)
                .filter(|s| !s.is_empty())
        {
            return found;
        }
        // 回退至主语种前缀（例如 `"fr-ca"` -> `"fr"`）。
        if let Some((primary, _)) = normalized.split_once('-')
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

    /// 返回指定规范化 BCP-47 语种标签的显式非空译文（不回退至英文）。
    #[must_use]
    pub fn explicit_translation(&self, tag: &str) -> Option<&str> {
        let normalized = normalize_bcp47_tag(tag);
        match normalized.as_str() {
            "en" | "en-us" => (!self.en.trim().is_empty()).then_some(self.en.as_str()),
            "" => None,
            _ => self
                .translations
                .get(&normalized)
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty()),
        }
    }
}

// 收窄单语隐式转换：生产代码必须显式调用 `LocalizedText::five_locales` / `bilingual` / `new`，
// 仅在 crate 单元测试中保留 `&str` / `String` 便捷转换。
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
