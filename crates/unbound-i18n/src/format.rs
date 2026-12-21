//! 纯规则区域数字格式化。

use crate::tag::normalize_bcp47_tag;

/// 按 BCP-47 语言标签习惯的千分位与小数点分隔符格式化数字。
#[must_use]
pub fn format_number(locale_tag: &str, value: f64, decimals: usize) -> String {
    let neg = value.is_sign_negative() && value != 0.0;
    let abs = value.abs();
    let raw = format!("{abs:.decimals$}");
    let (int_part, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw.as_str(), None),
    };
    let normalized = normalize_bcp47_tag(locale_tag);
    let primary = normalized.split('-').next().unwrap_or("");
    let (thousands_sep, decimal_sep) = if primary == "de" || primary == "fr" {
        ('.', ',')
    } else {
        (',', '.')
    };
    let mut int_rev = String::with_capacity(int_part.len() + int_part.len() / 3);
    for (idx, ch) in int_part.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            int_rev.push(thousands_sep);
        }
        int_rev.push(ch);
    }
    let mut out = String::with_capacity(int_rev.len() + usize::from(neg) + decimals + 1);
    if neg {
        out.push('-');
    }
    for ch in int_rev.chars().rev() {
        out.push(ch);
    }
    if let Some(frac) = frac_part {
        if !frac.is_empty() {
            out.push(decimal_sep);
            out.push_str(frac);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers_per_locale_rules() {
        assert_eq!(format_number("en-US", 1_234_567.89, 2), "1,234,567.89");
        assert_eq!(format_number("zh-CN", 1_234_567.89, 2), "1,234,567.89");
        assert_eq!(format_number("de-DE", 1_234_567.89, 2), "1.234.567,89");
        assert_eq!(
            format_number("fr_FR.UTF-8", 1_234_567.89, 2),
            "1.234.567,89"
        );
        assert_eq!(format_number("en-US", -42_000.5, 1), "-42,000.5");
        assert_eq!(format_number("en-US", -0.0, 2), "0.00");
        assert_eq!(format_number("en-US", 999.0, 0), "999");
        assert_eq!(format_number("en-US", 1_000.0, 0), "1,000");
    }
}
