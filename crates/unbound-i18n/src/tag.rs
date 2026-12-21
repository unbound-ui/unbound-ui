//! BCP-47 语言标签规范化工具。

/// 规范化原始区域字符串为小写连字符形式，剥离 `.UTF-8`/`@euro` 等后缀，
/// 并过滤 `C` / `POSIX` 占位区域（返回空字符串）。
#[must_use]
pub fn normalize_bcp47_tag(raw: &str) -> String {
    normalize_bcp47_tag_opt(raw).unwrap_or_default()
}

/// 内部可选返回版本：空串或 `C` / `POSIX` 返回 `None`。
#[must_use]
pub(crate) fn normalize_bcp47_tag_opt(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed.split(['.', '@']).next().unwrap_or(trimmed).trim();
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

/// 返回同脚本中文别名对应的规范化目标标签。
///
/// 严格禁止跨简繁回退：
/// - `zh` / `zh-sg` / `zh-hans` / `zh-hans-*` → `Some("zh-cn")`
/// - `zh-hk` / `zh-mo` / `zh-hant` / `zh-hant-*` → `Some("zh-tw")`
#[must_use]
pub(crate) fn same_script_zh_alias(normalized: &str) -> Option<&'static str> {
    if normalized == "zh"
        || normalized == "zh-sg"
        || normalized == "zh-hans"
        || normalized.starts_with("zh-hans-")
    {
        Some("zh-cn")
    } else if normalized == "zh-hk"
        || normalized == "zh-mo"
        || normalized == "zh-hant"
        || normalized.starts_with("zh-hant-")
    {
        Some("zh-tw")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_encoding_modifiers_separators_and_filters_posix() {
        assert_eq!(normalize_bcp47_tag("zh_CN.UTF-8"), "zh-cn");
        assert_eq!(normalize_bcp47_tag("de_DE@euro"), "de-de");
        assert_eq!(normalize_bcp47_tag("  FR_ca.UTF-8@mod  "), "fr-ca");
        assert_eq!(normalize_bcp47_tag("C"), "");
        assert_eq!(normalize_bcp47_tag("c.UTF-8"), "");
        assert_eq!(normalize_bcp47_tag("POSIX"), "");
        assert_eq!(normalize_bcp47_tag("posix@foo"), "");
        assert_eq!(normalize_bcp47_tag("   "), "");
        assert_eq!(normalize_bcp47_tag("zh__Hant__TW"), "zh-hant-tw");
    }

    #[test]
    fn same_script_zh_aliases_never_cross_script() {
        assert_eq!(same_script_zh_alias("zh"), Some("zh-cn"));
        assert_eq!(same_script_zh_alias("zh-sg"), Some("zh-cn"));
        assert_eq!(same_script_zh_alias("zh-hans"), Some("zh-cn"));
        assert_eq!(same_script_zh_alias("zh-hans-sg"), Some("zh-cn"));
        assert_eq!(same_script_zh_alias("zh-hk"), Some("zh-tw"));
        assert_eq!(same_script_zh_alias("zh-mo"), Some("zh-tw"));
        assert_eq!(same_script_zh_alias("zh-hant"), Some("zh-tw"));
        assert_eq!(same_script_zh_alias("zh-hant-hk"), Some("zh-tw"));
        assert_eq!(same_script_zh_alias("zh-tw"), None);
        assert_eq!(same_script_zh_alias("zh-cn"), None);
        assert_eq!(same_script_zh_alias("en-us"), None);
    }
}
