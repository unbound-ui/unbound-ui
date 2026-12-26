const STACK_TAG_CAP: usize = 64;

pub(crate) enum StackTag {
    Inline {
        buf: [u8; STACK_TAG_CAP],
        len: usize,
    },
    Heap(String),
}

impl StackTag {
    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Inline { buf, len } => {
                // SAFETY: `normalize_bcp47_tag_stack` 仅写入有效 UTF-8 字节序列（原始 `&str` 切片与 ASCII 小写/连字符）。
                std::str::from_utf8(&buf[..*len]).unwrap_or("")
            }
            Self::Heap(s) => s.as_str(),
        }
    }

    #[inline]
    pub(crate) fn into_string(self) -> String {
        match self {
            Self::Inline { buf, len } => std::str::from_utf8(&buf[..len]).unwrap_or("").to_owned(),
            Self::Heap(s) => s,
        }
    }
}

#[inline]
fn extract_valid_base(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed.split(['.', '@']).next().unwrap_or(trimmed).trim();
    if base.is_empty()
        || base.eq_ignore_ascii_case("c")
        || base.eq_ignore_ascii_case("posix")
        || base.bytes().any(|b| b.is_ascii_control())
    {
        return None;
    }
    Some(base)
}

#[must_use]
#[inline]
pub(crate) fn primary_subtag_raw(raw: &str) -> Option<&str> {
    let base = extract_valid_base(raw)?;
    base.split(['-', '_']).find(|s| !s.is_empty())
}

#[must_use]
pub(crate) fn normalize_bcp47_tag_stack(raw: &str) -> Option<StackTag> {
    let base = extract_valid_base(raw)?;
    if base.len() <= STACK_TAG_CAP {
        let mut buf = [0u8; STACK_TAG_CAP];
        let mut len = 0usize;
        let mut wrote_any = false;
        for seg in base.split(['-', '_']) {
            if seg.is_empty() {
                continue;
            }
            if wrote_any {
                buf[len] = b'-';
                len += 1;
            }
            for &b in seg.as_bytes() {
                buf[len] = b.to_ascii_lowercase();
                len += 1;
            }
            wrote_any = true;
        }
        if !wrote_any {
            None
        } else {
            Some(StackTag::Inline { buf, len })
        }
    } else {
        let mut out = String::with_capacity(base.len());
        if normalize_bcp47_tag_into(raw, &mut out) {
            Some(StackTag::Heap(out))
        } else {
            None
        }
    }
}

pub fn normalize_bcp47_tag_into(raw: &str, out: &mut String) -> bool {
    out.clear();
    let Some(base) = extract_valid_base(raw) else {
        return false;
    };
    out.reserve(base.len());
    let mut wrote_any = false;
    for seg in base.split(['-', '_']) {
        if seg.is_empty() {
            continue;
        }
        if wrote_any {
            out.push('-');
        }
        for ch in seg.chars() {
            out.push(ch.to_ascii_lowercase());
        }
        wrote_any = true;
    }
    wrote_any
}

#[must_use]
pub fn normalize_bcp47_tag(raw: &str) -> String {
    let mut out = String::new();
    let _ = normalize_bcp47_tag_into(raw, &mut out);
    out
}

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
    fn handles_malformed_utf8_control_chars_and_overlong_tags_safely() {
        assert_eq!(normalize_bcp47_tag("---___---"), "");
        assert_eq!(normalize_bcp47_tag(".UTF-8"), "");
        assert_eq!(normalize_bcp47_tag("@euro"), "");
        assert_eq!(normalize_bcp47_tag("en-US\0evil"), "");
        assert_eq!(normalize_bcp47_tag("zh\nCN"), "");
        assert_eq!(primary_subtag_raw("en-US\0evil"), None);
        assert_eq!(normalize_bcp47_tag("ZH_éü_TW"), "zh-éü-tw");
        let long_raw = format!("zh_Hant_TW_{}", "x".repeat(80));
        let long_norm = normalize_bcp47_tag(&long_raw);
        assert!(long_norm.starts_with("zh-hant-tw-xxxx"));
        assert_eq!(
            normalize_bcp47_tag_stack(&long_raw)
                .as_ref()
                .map(StackTag::as_str),
            Some(long_norm.as_str())
        );

        let mut buf = String::from("stale");
        assert!(normalize_bcp47_tag_into("JA_jp.UTF-8", &mut buf));
        assert_eq!(buf, "ja-jp");
        assert!(!normalize_bcp47_tag_into("POSIX", &mut buf));
        assert!(buf.is_empty());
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
